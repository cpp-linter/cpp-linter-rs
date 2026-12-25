#![allow(clippy::unwrap_used)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    str::FromStr,
    sync::{Arc, Mutex},
};

use clang_tools_manager::RequestedVersion;
use git_bot_feedback::FileFilter;

use super::{
    FixedLine, OtherFileFix, Pending, Replacement, TidyFixes, apply_other_file_fixes, merge_fixes,
    merge_note,
};
use crate::{
    clang_tools::{
        ClangTool, Logs, analyze_files,
        clang_tidy::{SkippedFix, TidyAdvice, TidyNotification, tally_tidy_advice},
    },
    cli::{ClangParams, LinesChangedOnly},
    common_fs::FileObj,
};

const HEADER: &str = "#pragma once\nvoid set(int *p);\n";
const SOURCE: &str = "#include \"fix.h\"\nvoid set(int *p) {\n  int x = *p;\n  (void)x;\n}\n";

/// The offset of `int *p` in [`HEADER`].
const HEADER_FIX_OFFSET: usize = 22;

fn get_tidy_exe() -> PathBuf {
    ClangTool::ClangTidy
        .get_exe_path(
            &RequestedVersion::from_str(
                env::var("CLANG_VERSION").unwrap_or("".to_string()).as_str(),
            )
            .unwrap(),
        )
        .unwrap()
}

/// Write [`HEADER`] and [`SOURCE`] into a new temporary workspace.
fn workspace() -> tempfile::TempDir {
    let tmp = tempfile::TempDir::with_prefix("cpp-linter-unit-tests_").unwrap();
    fs::write(tmp.path().join("fix.h"), HEADER).unwrap();
    fs::write(tmp.path().join("fix.cpp"), SOURCE).unwrap();
    tmp
}

fn as_files(files: Vec<FileObj>) -> Vec<Arc<Mutex<FileObj>>> {
    files.into_iter().map(|f| Arc::new(Mutex::new(f))).collect()
}

/// A fix that adds `const` to the declaration in the header.
fn header_fix(workspace: &Path) -> OtherFileFix {
    OtherFileFix {
        path: workspace.join("fix.h"),
        diagnostic: "readability-non-const-parameter".to_string(),
        id: 0,
        replacement: Replacement {
            offset: HEADER_FIX_OFFSET,
            length: 0,
            text: "const ".to_string(),
        },
        note: Some(source_note()),
    }
}

/// The note about the diagnostic (in [`SOURCE`]) that suggests [`header_fix()`].
fn source_note() -> TidyNotification {
    TidyNotification {
        filename: "fix.cpp".to_string(),
        line: 2,
        cols: 10,
        severity: "warning".to_string(),
        rationale: "pointer parameter 'p' can be pointer to const".to_string(),
        diagnostic: "readability-non-const-parameter".to_string(),
        suggestion: vec![],
        fixed_lines: vec![],
        skipped_fixes: vec![],
    }
}

/// The notes (about other files) in the header's tidy advice.
fn header_notes(file: &Arc<Mutex<FileObj>>) -> Vec<TidyNotification> {
    let file = file.lock().unwrap();
    file.tidy_advice
        .as_ref()
        .map(|advice| advice.notes.clone())
        .unwrap_or_default()
}

fn header_fixes(workspace: &Path) -> TidyFixes {
    TidyFixes {
        fixed: vec![],
        own: vec![],
        others: vec![header_fix(workspace)],
    }
}

fn patched(file: &Arc<Mutex<FileObj>>) -> Option<String> {
    let file = file.lock().unwrap();
    file.patched_path
        .as_ref()
        .map(|p| fs::read_to_string(p).unwrap())
}

fn messages(logs: &[(log::Level, String)]) -> Vec<&str> {
    logs.iter().map(|(_, msg)| msg.as_str()).collect()
}

/// Analyze the `files`, and return the logs about each of them.
async fn analyze(files: &[Arc<Mutex<FileObj>>], clang_params: Arc<ClangParams>) -> Vec<Logs> {
    let mut logs = vec![Logs::new(); files.len()];
    analyze_files(files, clang_params, |index, _, file_logs| {
        logs[index].extend(file_logs);
    })
    .await
    .unwrap();
    logs
}

/// clang-tidy suggests a fix for the header while analyzing the source.
/// The header is also analyzed, so the fix is applied to the header's cached copy.
#[tokio::test]
async fn fix_analyzed_header() {
    let tmp = workspace();
    let clang_params = Arc::new(ClangParams {
        tidy_checks: "-*,readability-non-const-parameter".to_string(),
        clang_tidy_command: Some(get_tidy_exe()),
        repo_root: tmp.path().to_path_buf(),
        gen_patch: true,
        ..Default::default()
    });
    let files = as_files(vec![
        FileObj::new(PathBuf::from("fix.cpp")),
        FileObj::new(PathBuf::from("fix.h")),
    ]);
    let logs = analyze(&files, clang_params).await;

    // worktree is untouched
    assert_eq!(
        fs::read_to_string(tmp.path().join("fix.h")).unwrap(),
        HEADER
    );
    assert_eq!(
        fs::read_to_string(tmp.path().join("fix.cpp")).unwrap(),
        SOURCE
    );

    // both cached copies are fixed
    let fixed = |content: &str| content.replace("set(int *p)", "set(const int *p)");
    assert_eq!(patched(&files[0]).unwrap(), fixed(SOURCE));
    assert_eq!(patched(&files[1]).unwrap(), fixed(HEADER));

    // the fix for the header is logged in the source's group
    assert!(
        messages(&logs[0]).iter().any(|msg| {
            *msg == "Applying the fix for readability-non-const-parameter (reported in fix.cpp) to fix.h"
        }),
        "{logs:#?}"
    );

    // the header's advice explains the fix, without counting it as the header's diagnostic
    let notes = header_notes(&files[1]);
    let note = notes
        .iter()
        .find(|n| n.diagnostic == "readability-non-const-parameter")
        .unwrap();
    assert_eq!(note.filename, "fix.cpp");
    assert_eq!(note.fixed_lines, vec![2]);
    let help = files[1]
        .lock()
        .unwrap()
        .tidy_advice
        .as_ref()
        .unwrap()
        .get_suggestion_help(2, 2);
    assert!(
        help.starts_with("<img alt=\"⚠\"") && help.contains("> **Warning**: "),
        "{help}"
    );
    assert!(help.contains(&note.rationale), "{help}");
    assert_eq!(tally_tidy_advice(&files).unwrap(), 1);
}

/// clang-tidy suggests a fix for the header while analyzing the source,
/// but the header is not analyzed. No half of the fix is applied, because a definition
/// that no longer matches the declaration would break the code.
#[tokio::test]
async fn fix_not_analyzed_header() {
    let tmp = workspace();
    let clang_params = Arc::new(ClangParams {
        tidy_checks: "-*,readability-non-const-parameter".to_string(),
        clang_tidy_command: Some(get_tidy_exe()),
        repo_root: tmp.path().to_path_buf(),
        gen_patch: true,
        ..Default::default()
    });
    let files = as_files(vec![FileObj::new(PathBuf::from("fix.cpp"))]);
    let logs = analyze(&files, clang_params).await;
    assert_eq!(patched(&files[0]).unwrap(), SOURCE);
    assert!(
        messages(&logs[0]).iter().any(|msg| {
            msg.starts_with("Not applying the fix for readability-non-const-parameter")
                && msg.ends_with(
                    "because it also changes fix.h, and that file is not one of the analyzed files",
                )
        }),
        "{logs:#?}"
    );
    let file = files[0].lock().unwrap();
    let notes = &file.tidy_advice.as_ref().unwrap().notes;
    assert_eq!(notes.len(), 1, "{notes:#?}");
    // the diagnostic is still reported, with the reason why it was not fixed
    assert!(notes[0].fixed_lines.is_empty(), "{notes:#?}");
    assert_eq!(
        notes[0].skipped_fixes,
        vec![SkippedFix {
            file: "fix.h".to_string(),
            reason: "that file is not one of the analyzed files".to_string(),
        }]
    );
}

#[test]
fn not_analyzed() {
    let tmp = workspace();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        ..Default::default()
    };
    let mut source = FileObj::new(PathBuf::from("fix.cpp"));
    source.tidy_advice = Some(TidyAdvice {
        notes: vec![source_note()],
        ..Default::default()
    });
    let files = as_files(vec![source]);
    let mut without_note = header_fix(tmp.path());
    without_note.note = None;
    without_note.id = 2;
    let mut again = header_fix(tmp.path());
    again.id = 1;
    let fixes = TidyFixes {
        fixed: vec![],
        own: vec![],
        // the same fix of two diagnostics, and a fix whose diagnostic has no note
        others: vec![header_fix(tmp.path()), again, without_note],
    };
    let mut logs = vec![vec![]];
    apply_other_file_fixes(&files, &[(0, fixes)], &clang_params, &mut logs).unwrap();
    assert!(patched(&files[0]).is_none());
    let messages = messages(&logs[0]);
    assert_eq!(messages.len(), 3);
    assert!(messages[0].starts_with("Not applying the fix for readability-non-const-parameter"));
    assert!(messages[0].ends_with(
        "because it also changes fix.h, and that file is not one of the analyzed files"
    ));
    // the skipped fix is recorded once on the diagnostic's note
    let file = files[0].lock().unwrap();
    let note = &file.tidy_advice.as_ref().unwrap().notes[0];
    assert_eq!(
        note.skipped_fixes,
        vec![SkippedFix {
            file: "fix.h".to_string(),
            reason: "that file is not one of the analyzed files".to_string(),
        }]
    );
    assert_eq!(
        note.skipped_fixes[0].describe(),
        "This fix was not applied because it also changes `fix.h`, \
        and that file is not one of the analyzed files."
    );
}

#[test]
fn ignored_by_tidy() {
    let tmp = workspace();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        tidy_filter: Some(FileFilter::new(&["fix.h"], &["cpp", "h"], None)),
        ..Default::default()
    };
    let files = as_files(vec![
        FileObj::new(PathBuf::from("fix.cpp")),
        FileObj::new(PathBuf::from("fix.h")),
    ]);
    let mut logs = vec![vec![], vec![]];
    apply_other_file_fixes(
        &files,
        &[(0, header_fixes(tmp.path()))],
        &clang_params,
        &mut logs,
    )
    .unwrap();
    assert!(patched(&files[1]).is_none());
    let messages = messages(&logs[0]);
    assert_eq!(messages.len(), 1);
    assert!(
        messages[0].ends_with(
            "because it also changes fix.h, and that file is ignored by `--ignore-tidy`"
        )
    );
    assert!(logs[1].is_empty());
}

#[test]
#[allow(clippy::single_range_in_vec_init)]
fn outside_changed_lines() {
    let tmp = workspace();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        lines_changed_only: LinesChangedOnly::On,
        ..Default::default()
    };
    let files = as_files(vec![
        FileObj::from(PathBuf::from("fix.cpp"), vec![2], vec![2..=2]),
        // only the first line of the header was changed
        FileObj::from(PathBuf::from("fix.h"), vec![1], vec![1..=1]),
    ]);
    let mut logs = vec![vec![], vec![]];
    apply_other_file_fixes(
        &files,
        &[(0, header_fixes(tmp.path()))],
        &clang_params,
        &mut logs,
    )
    .unwrap();
    assert!(patched(&files[1]).is_none());
    let messages = messages(&logs[0]);
    assert_eq!(messages.len(), 1);
    assert!(messages[0].ends_with(
        "because it also changes fix.h, \
            and the change there clashes with the `--lines-changed-only` constraint"
    ));
}

#[test]
fn out_of_bounds() {
    let tmp = workspace();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        ..Default::default()
    };
    let files = as_files(vec![
        FileObj::new(PathBuf::from("fix.cpp")),
        FileObj::new(PathBuf::from("fix.h")),
    ]);
    let mut fix = header_fix(tmp.path());
    fix.replacement.offset = HEADER.len();
    fix.replacement.length = 1;
    let fixes = TidyFixes {
        fixed: vec![],
        own: vec![],
        others: vec![fix],
    };
    let mut logs = vec![vec![], vec![]];
    apply_other_file_fixes(&files, &[(0, fixes)], &clang_params, &mut logs).unwrap();
    assert!(patched(&files[1]).is_none());
    let messages = messages(&logs[0]);
    assert_eq!(messages.len(), 1);
    assert!(messages[0].ends_with(&format!(
        "because it also changes fix.h, \
        and the change there seems malformed and is out of the file's bounds \
        (bytes {} to {} of a {} byte file)",
        HEADER.len(),
        HEADER.len() + 1,
        HEADER.len(),
    )));
}

/// The same fix for the header is suggested by two analyzed sources,
/// and the header has a fix of its own.
#[test]
fn merge_with_own_fixes() {
    let tmp = workspace();
    fs::write(tmp.path().join("other.cpp"), SOURCE).unwrap();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        gen_patch: true,
        ..Default::default()
    };
    let files = as_files(vec![
        FileObj::new(PathBuf::from("fix.cpp")),
        FileObj::new(PathBuf::from("fix.h")),
        FileObj::new(PathBuf::from("other.cpp")),
    ]);
    let own = TidyFixes {
        fixed: vec![],
        own: vec![(
            0,
            Replacement {
                offset: 0,
                length: 0,
                text: "// fixed\n".to_string(),
            },
        )],
        others: vec![],
    };
    let tidy_fixes = [
        (0, header_fixes(tmp.path())),
        (1, own),
        (2, header_fixes(tmp.path())),
    ];
    let mut logs = vec![vec![], vec![], vec![]];
    apply_other_file_fixes(&files, &tidy_fixes, &clang_params, &mut logs).unwrap();
    assert_eq!(
        patched(&files[1]).unwrap(),
        "// fixed\n#pragma once\nvoid set(const int *p);\n"
    );
    for (source, name) in [(0, "fix.cpp"), (2, "other.cpp")] {
        let messages = messages(&logs[source]);
        assert_eq!(messages.len(), 1);
        assert!(messages[0].contains(&format!("(reported in {name}) to ")));
        assert!(messages[0].starts_with("Applying the fix"));
    }
    // duplicate fixes do not cause warnings
    assert!(logs[1].is_empty(), "{:#?}", logs[1]);
    // the same note is recorded once, with the fixed line in the header
    let notes = header_notes(&files[1]);
    assert_eq!(notes.len(), 1, "{notes:#?}");
    assert_eq!(notes[0].fixed_lines, vec![2]);
}

/// An accepted fix records its note, but writes no patch when `gen_patch` is false.
#[test]
fn accepted_fix_without_patch() {
    let tmp = workspace();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        gen_patch: false,
        ..Default::default()
    };
    let files = as_files(vec![
        FileObj::new(PathBuf::from("fix.cpp")),
        FileObj::new(PathBuf::from("fix.h")),
    ]);
    let tidy_fixes = [(0, header_fixes(tmp.path()))];
    let mut logs = vec![vec![], vec![]];
    apply_other_file_fixes(&files, &tidy_fixes, &clang_params, &mut logs).unwrap();
    assert!(patched(&files[1]).is_none());
    assert!(messages(&logs[0])[0].starts_with("Applying the fix"));
    assert_eq!(header_notes(&files[1]).len(), 1);
}

/// A fix that removes a whole changed line (including its line break)
/// does not reach into the next line.
#[test]
#[allow(clippy::single_range_in_vec_init)]
fn remove_changed_line() {
    let tmp = workspace();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        lines_changed_only: LinesChangedOnly::On,
        gen_patch: true,
        ..Default::default()
    };
    let files = as_files(vec![
        FileObj::from(PathBuf::from("fix.cpp"), vec![2], vec![2..=2]),
        // only the first line of the header was changed
        FileObj::from(PathBuf::from("fix.h"), vec![1], vec![1..=1]),
    ]);
    let mut fix = header_fix(tmp.path());
    fix.replacement = Replacement {
        offset: 0,
        length: "#pragma once\n".len(),
        text: String::new(),
    };
    let fixes = TidyFixes {
        fixed: vec![],
        own: vec![],
        others: vec![fix],
    };
    let mut logs = vec![vec![], vec![]];
    apply_other_file_fixes(&files, &[(0, fixes)], &clang_params, &mut logs).unwrap();
    assert_eq!(patched(&files[1]).unwrap(), "void set(int *p);\n");
    assert_eq!(header_notes(&files[1])[0].fixed_lines, vec![1]);
}

/// A note about the analyzed file itself is only merged into the file's own note,
/// so it is never counted twice.
#[test]
fn merge_note_about_same_file() {
    let mut note = source_note();
    note.fixed_lines = vec![3];
    let mut notes = vec![];
    merge_note(&mut notes, note.clone(), "fix.cpp");
    assert!(notes.is_empty());

    let own = TidyNotification {
        fixed_lines: vec![2],
        ..source_note()
    };
    let mut notes = vec![own];
    merge_note(&mut notes, note.clone(), "fix.cpp");
    merge_note(&mut notes, note, "fix.cpp");
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].fixed_lines, vec![2, 3]);
}

#[test]
fn no_other_fixes() {
    let clang_params = ClangParams {
        // an unknown directory is never read
        repo_root: PathBuf::from("does-not-exist"),
        ..Default::default()
    };
    let files = as_files(vec![FileObj::new(PathBuf::from("fix.cpp"))]);
    let mut logs = vec![vec![]];
    apply_other_file_fixes(
        &files,
        &[(0, TidyFixes::default())],
        &clang_params,
        &mut logs,
    )
    .unwrap();
    assert!(logs[0].is_empty());
    assert!(patched(&files[0]).is_none());
}

/// An analyzed file that was removed after it was analyzed cannot be fixed.
#[test]
fn analyzed_file_missing() {
    let tmp = workspace();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        gen_patch: true,
        ..Default::default()
    };
    let files = as_files(vec![
        FileObj::new(PathBuf::from("fix.cpp")),
        FileObj::new(PathBuf::from("fix.h")),
    ]);
    // keep the header's path known to `AnalyzedFiles`, but make it unreadable
    let fix = header_fix(tmp.path());
    fs::remove_file(tmp.path().join("fix.h")).unwrap();
    fs::create_dir(tmp.path().join("fix.h")).unwrap();
    let fixes = TidyFixes {
        fixed: vec![],
        own: vec![],
        others: vec![fix],
    };
    let mut logs = vec![vec![], vec![]];
    let err = apply_other_file_fixes(&files, &[(0, fixes)], &clang_params, &mut logs).unwrap_err();
    assert!(
        matches!(err, crate::error::ClangCaptureError::ReadFileFailed { ref file_name, .. } if file_name == "fix.h"),
        "{err:?}"
    );
}

/// A fix whose diagnostic has no matching note is applied without a note.
#[test]
fn pending_fix_without_note() {
    let tmp = workspace();
    let mut fix = header_fix(tmp.path());
    fix.note = None;
    let mut pending = Pending::default();
    assert!(pending.check(&[], &fix).is_ok());
    pending.add(0, &fix, 2);
    assert_eq!(pending.others, vec![(0, fix.replacement)]);
    assert!(pending.notes.is_empty());

    // fixes for the same diagnostic on different lines share a note
    let fix = header_fix(tmp.path());
    pending.add(0, &fix, 2);
    pending.add(0, &fix, 3);
    assert_eq!(pending.notes.len(), 1);
    assert_eq!(pending.notes[0].fixed_lines, vec![2, 3]);
}

/// A fix that replaces `int` in the header's declaration.
fn replace_int(workspace: &Path, text: &str) -> OtherFileFix {
    OtherFileFix {
        replacement: Replacement {
            offset: HEADER_FIX_OFFSET,
            length: 3,
            text: text.to_string(),
        },
        ..header_fix(workspace)
    }
}

/// Of two different fixes for the same text in another file, only the first is applied.
#[test]
fn overlapping_fixes() {
    let tmp = workspace();
    fs::write(tmp.path().join("other.cpp"), SOURCE).unwrap();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        gen_patch: true,
        ..Default::default()
    };
    let files = as_files(vec![
        FileObj::new(PathBuf::from("fix.cpp")),
        FileObj::new(PathBuf::from("fix.h")),
        FileObj::new(PathBuf::from("other.cpp")),
    ]);
    let fixes_of = |text: &str| TidyFixes {
        fixed: vec![],
        own: vec![],
        others: vec![replace_int(tmp.path(), text)],
    };
    let tidy_fixes = [(0, fixes_of("long")), (2, fixes_of("char"))];
    let mut logs = vec![vec![], vec![], vec![]];
    apply_other_file_fixes(&files, &tidy_fixes, &clang_params, &mut logs).unwrap();
    assert_eq!(
        patched(&files[1]).unwrap(),
        "#pragma once\nvoid set(long *p);\n"
    );
    assert!(messages(&logs[0])[0].starts_with("Applying the fix"));
    let messages = messages(&logs[2]);
    assert_eq!(messages.len(), 1);
    assert!(messages[0].ends_with(
        "because it also changes fix.h, and the change there overlaps another fix for that file"
    ));
    // the overlapping fix does not touch the patch, so it gets no fixed line
    let notes = header_notes(&files[1]);
    assert_eq!(notes.len(), 1, "{notes:#?}");
    assert_eq!(notes[0].fixed_lines, vec![2]);
    // the patch is not changed behind the scenes either
    assert!(logs[1].is_empty(), "{:#?}", logs[1]);
}

/// A fix from another file that overlaps the file's own fix is not applied.
#[test]
fn overlaps_own_fix() {
    let tmp = workspace();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        gen_patch: true,
        ..Default::default()
    };
    let files = as_files(vec![
        FileObj::new(PathBuf::from("fix.cpp")),
        FileObj::new(PathBuf::from("fix.h")),
    ]);
    let own = TidyFixes {
        fixed: vec![],
        own: vec![(0, replace_int(tmp.path(), "long").replacement)],
        others: vec![],
    };
    let mut fix = header_fix(tmp.path());
    // insert inside the replaced `int`
    fix.replacement.offset += 1;
    let others = TidyFixes {
        fixed: vec![],
        own: vec![],
        others: vec![fix],
    };
    let mut logs = vec![vec![], vec![]];
    apply_other_file_fixes(&files, &[(0, others), (1, own)], &clang_params, &mut logs).unwrap();
    // the header's cached copy (with its own fix, written when the header was analyzed)
    // is not patched again
    assert!(patched(&files[1]).is_none());
    let messages = messages(&logs[0]);
    assert_eq!(messages.len(), 1);
    assert!(messages[0].ends_with(
        "because it also changes fix.h, and the change there overlaps another fix for that file"
    ));
    assert!(header_notes(&files[1]).is_empty());
}

/// A fix that changes the analyzed source and another file is applied as a whole,
/// or not at all.
#[test]
fn whole_fix_or_nothing() {
    let tmp = workspace();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        gen_patch: true,
        ..Default::default()
    };
    let mut source = FileObj::new(PathBuf::from("fix.cpp"));
    let mut note = source_note();
    note.fixed_lines = vec![2];
    let mut other_note = source_note();
    other_note.line = 3;
    other_note.diagnostic = "modernize-use-auto".to_string();
    other_note.fixed_lines = vec![3];
    // a diagnostic whose fix is made by the fix for the header (on line 2),
    // and by the other fix (on line 3)
    let mut borrowed = source_note();
    borrowed.diagnostic = "misc-const-correctness".to_string();
    borrowed.fixed_lines = vec![2, 3];
    let fixed = vec![
        FixedLine::new(0, &note, 2),
        FixedLine::new(1, &other_note, 3),
        FixedLine::new(0, &borrowed, 2),
        FixedLine::new(1, &borrowed, 3),
    ];
    source.tidy_advice = Some(TidyAdvice {
        notes: vec![note, other_note, borrowed],
        ..Default::default()
    });
    // the header is not analyzed
    let files = as_files(vec![source]);
    let offset = SOURCE.find("int *p").unwrap();
    let fixes = TidyFixes {
        fixed,
        own: vec![
            // the other half of the fix for the header
            (
                0,
                Replacement {
                    offset,
                    length: 0,
                    text: "const ".to_string(),
                },
            ),
            // a fix of another diagnostic
            (
                1,
                Replacement {
                    offset: SOURCE.find("int x").unwrap(),
                    length: 3,
                    text: "auto".to_string(),
                },
            ),
        ],
        others: vec![header_fix(tmp.path())],
    };
    let mut logs = vec![vec![]];
    apply_other_file_fixes(&files, &[(0, fixes)], &clang_params, &mut logs).unwrap();
    // the source's half of the fix is not applied, but the other fix is
    assert_eq!(
        patched(&files[0]).unwrap(),
        SOURCE.replace("int x", "auto x")
    );
    let file = files[0].lock().unwrap();
    let notes = &file.tidy_advice.as_ref().unwrap().notes;
    assert!(notes[0].fixed_lines.is_empty(), "{notes:#?}");
    assert_eq!(notes[0].skipped_fixes.len(), 1);
    assert_eq!(notes[1].fixed_lines, vec![3]);
    assert!(notes[1].skipped_fixes.is_empty());
    assert_eq!(notes[2].fixed_lines, vec![3]);
}

/// A file's own fix that is not applied (because it is part of a fix that also changes
/// a file that is not analyzed) does not keep another file's fix for that file.
#[test]
fn dropped_own_fix_does_not_block() {
    let tmp = workspace();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        gen_patch: true,
        ..Default::default()
    };
    let files = as_files(vec![
        FileObj::new(PathBuf::from("fix.cpp")),
        FileObj::new(PathBuf::from("fix.h")),
    ]);
    // the header's own fix replaces `int`, and also changes a file that is not analyzed
    let mut elsewhere = replace_int(tmp.path(), "long");
    elsewhere.path = tmp.path().join("other.h");
    let header = TidyFixes {
        own: vec![(0, replace_int(tmp.path(), "long").replacement)],
        others: vec![elsewhere],
        ..Default::default()
    };
    // the source's fix for the header inserts inside the replaced `int`
    let mut fix = header_fix(tmp.path());
    fix.replacement.offset += 1;
    fix.replacement.text = "/**/".to_string();
    let source = TidyFixes {
        others: vec![fix],
        ..Default::default()
    };
    let mut logs = vec![vec![], vec![]];
    apply_other_file_fixes(
        &files,
        &[(0, source), (1, header)],
        &clang_params,
        &mut logs,
    )
    .unwrap();
    assert_eq!(
        patched(&files[1]).unwrap(),
        "#pragma once\nvoid set(i/**/nt *p);\n"
    );
    assert!(
        messages(&logs[0])[0].starts_with("Applying the fix"),
        "{logs:#?}"
    );
    assert!(
        messages(&logs[1])[0].starts_with("Not applying the fix"),
        "{logs:#?}"
    );
}

/// A fix that two analyzed files suggest (eg. for a header both include) is applied once,
/// but a text that one analyzed file inserts twice (from two diagnostics) is inserted twice.
#[test]
fn merge_fixes_from_several_files() {
    let insert = |text: &str| Replacement {
        offset: 3,
        length: 0,
        text: text.to_string(),
    };
    let own = insert("}");
    let others = [
        (0, insert("}")),
        (0, insert("}")),
        (2, insert("}")),
        (2, insert(";")),
        (3, insert(";")),
    ];
    assert_eq!(
        merge_fixes(&[&own], &others),
        vec![insert("}"), insert("}"), insert(";")]
    );
}

#[test]
fn overlapping_replacements() {
    let fix = |offset, length, text: &str| Replacement {
        offset,
        length,
        text: text.to_string(),
    };
    let a = fix(4, 3, "x");
    for (b, expected) in [
        (fix(4, 3, "x"), false),
        (fix(4, 3, "y"), true),
        (fix(6, 2, ""), true),
        (fix(2, 3, ""), true),
        (fix(7, 1, ""), false),
        (fix(1, 3, ""), false),
    ] {
        assert_eq!(super::overlaps(&a, &b), expected, "{b:?}");
        assert_eq!(super::overlaps(&b, &a), expected, "{b:?}");
    }
}

/// A line stays fixed if another file's accepted fix changes it, even though the
/// analyzed file's own fix for it is not applied.
#[test]
fn accepted_fix_keeps_fixed_line() {
    let tmp = workspace();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        gen_patch: true,
        ..Default::default()
    };
    // a diagnostic about the header, found by analyzing the header and the source
    let header_note = TidyNotification {
        filename: "fix.h".to_string(),
        fixed_lines: vec![2],
        ..source_note()
    };
    let mut header = FileObj::new(PathBuf::from("fix.h"));
    header.tidy_advice = Some(TidyAdvice {
        notes: vec![header_note.clone()],
        ..Default::default()
    });
    let files = as_files(vec![FileObj::new(PathBuf::from("fix.cpp")), header]);
    // the header's own fix also changes a file that is not analyzed
    let mut elsewhere = header_fix(tmp.path());
    elsewhere.path = tmp.path().join("other.h");
    let header_fixes = TidyFixes {
        own: vec![(0, header_fix(tmp.path()).replacement)],
        others: vec![elsewhere],
        fixed: vec![FixedLine::new(0, &header_note, 2)],
    };
    // the source's fix for the header is accepted
    let mut fix = header_fix(tmp.path());
    fix.note = Some(TidyNotification {
        fixed_lines: vec![],
        ..header_note
    });
    let source_fixes = TidyFixes {
        others: vec![fix],
        ..Default::default()
    };
    let mut logs = vec![vec![], vec![]];
    apply_other_file_fixes(
        &files,
        &[(0, source_fixes), (1, header_fixes)],
        &clang_params,
        &mut logs,
    )
    .unwrap();
    assert_eq!(
        patched(&files[1]).unwrap(),
        "#pragma once\nvoid set(const int *p);\n"
    );
    assert_eq!(header_notes(&files[1])[0].fixed_lines, vec![2]);
}

/// Parts of one fix that overlap each other in another file are not applied.
#[test]
fn overlapping_parts_of_one_fix() {
    let tmp = workspace();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        gen_patch: true,
        ..Default::default()
    };
    let mut source = FileObj::new(PathBuf::from("fix.cpp"));
    source.tidy_advice = Some(TidyAdvice {
        notes: vec![source_note()],
        ..Default::default()
    });
    let files = as_files(vec![source, FileObj::new(PathBuf::from("fix.h"))]);
    // the fix replaces `int` in the header, and inserts inside it
    let mut inside = header_fix(tmp.path());
    inside.replacement.offset += 1;
    let fixes = TidyFixes {
        others: vec![replace_int(tmp.path(), "long"), inside],
        ..Default::default()
    };
    let mut logs = vec![vec![], vec![]];
    apply_other_file_fixes(&files, &[(0, fixes)], &clang_params, &mut logs).unwrap();
    assert_eq!(patched(&files[1]), None);
    assert!(
        messages(&logs[0])[0].ends_with("overlaps another fix for that file"),
        "{logs:#?}"
    );
    let file = files[0].lock().unwrap();
    let notes = &file.tidy_advice.as_ref().unwrap().notes;
    assert_eq!(notes[0].skipped_fixes.len(), 1);
}

/// A fix that overlaps another fix is applied if that other fix is not applied after all
/// (because its part for another file overlaps a fix there).
#[test]
fn overlap_with_dropped_fix() {
    let tmp = workspace();
    fs::write(tmp.path().join("other.cpp"), SOURCE).unwrap();
    let clang_params = ClangParams {
        repo_root: tmp.path().to_path_buf(),
        gen_patch: true,
        ..Default::default()
    };
    let files = as_files(vec![
        FileObj::new(PathBuf::from("fix.cpp")),
        FileObj::new(PathBuf::from("fix.h")),
        FileObj::new(PathBuf::from("other.cpp")),
    ]);
    let int_x = Replacement {
        offset: SOURCE.find("int x").unwrap(),
        length: 3,
        text: "auto".to_string(),
    };
    // this fix's part for the header overlaps the header's own fix, so it is not applied
    let source = TidyFixes {
        own: vec![(0, int_x.clone())],
        others: vec![replace_int(tmp.path(), "long")],
        ..Default::default()
    };
    let header = TidyFixes {
        own: vec![(0, replace_int(tmp.path(), "short").replacement)],
        ..Default::default()
    };
    // this fix for the source overlaps the source's own fix that is not applied
    let other = TidyFixes {
        others: vec![OtherFileFix {
            path: tmp.path().join("fix.cpp"),
            replacement: Replacement {
                text: "long".to_string(),
                ..int_x
            },
            ..header_fix(tmp.path())
        }],
        ..Default::default()
    };
    let mut logs = vec![vec![], vec![], vec![]];
    apply_other_file_fixes(
        &files,
        &[(0, source), (1, header), (2, other)],
        &clang_params,
        &mut logs,
    )
    .unwrap();
    assert_eq!(
        patched(&files[0]).unwrap(),
        SOURCE.replace("int x", "long x")
    );
    assert!(
        messages(&logs[0])[0].starts_with("Not applying the fix"),
        "{logs:#?}"
    );
    assert_eq!(messages(&logs[2]).len(), 1, "{logs:#?}");
    assert!(
        messages(&logs[2])[0].starts_with("Applying the fix"),
        "{logs:#?}"
    );
}

/// A fix for another file is not applied if the separator it leaves behind (which is
/// removed like `clang-tidy --fix` does) is outside the changed lines of that file.
#[test]
#[allow(clippy::single_range_in_vec_init)]
fn separator_outside_changed_lines() {
    const CTOR: &str = "struct S { S(); };\nstruct T {\n  T() :\n      s() {}\n  S s;\n};\n";
    let tmp = workspace();
    fs::write(tmp.path().join("ctor.h"), CTOR).unwrap();
    let fix = OtherFileFix {
        path: tmp.path().join("ctor.h"),
        diagnostic: "readability-redundant-member-init".to_string(),
        replacement: Replacement {
            offset: CTOR.find("s()").unwrap(),
            length: 3,
            text: String::new(),
        },
        ..header_fix(tmp.path())
    };
    let run = |added_lines: Vec<u32>| {
        let clang_params = ClangParams {
            repo_root: tmp.path().to_path_buf(),
            gen_patch: true,
            lines_changed_only: LinesChangedOnly::On,
            ..Default::default()
        };
        let mut source = FileObj::from(PathBuf::from("fix.cpp"), vec![2], vec![2..=2]);
        source.tidy_advice = Some(TidyAdvice {
            notes: vec![source_note()],
            ..Default::default()
        });
        let files = as_files(vec![
            source,
            FileObj::from(PathBuf::from("ctor.h"), added_lines, vec![1..=6]),
        ]);
        let fixes = TidyFixes {
            others: vec![fix.clone()],
            ..Default::default()
        };
        let mut logs = vec![vec![], vec![]];
        apply_other_file_fixes(&files, &[(0, fixes)], &clang_params, &mut logs).unwrap();
        (patched(&files[1]), messages(&logs[0]).join("\n"))
    };
    // only line 4 changed, but the fix also removes the `:` on line 3
    let (patched, logs) = run(vec![4]);
    assert_eq!(patched, None);
    assert!(logs.contains("`--lines-changed-only`"), "{logs}");
    // both lines changed
    let (patched, logs) = run(vec![3, 4]);
    assert_eq!(
        patched.unwrap(),
        CTOR.replace(" :\n      s() {}", " \n       {}"),
        "{logs}"
    );
}

/// A fix in another file is not applied if a comment on a line that did not change
/// is removed with the separators next to the fix.
#[test]
#[allow(clippy::single_range_in_vec_init)]
fn removed_comment_outside_changed_lines() {
    const CTOR: &str = "struct S { S(int); };\nstruct T {\n  T() : a(0)\n  /* keep */\n  , b(1) {}\n  S a, b;\n};\n";
    let tmp = workspace();
    fs::write(tmp.path().join("ctor.h"), CTOR).unwrap();
    // the fix deletes both initializers, so the `:` and the `,` are removed,
    // and the comment between them too (as `clang-tidy --fix` does)
    let delete = |at: &str| Replacement {
        offset: CTOR.find(at).unwrap(),
        length: at.len(),
        text: String::new(),
    };
    let fixes = [delete("a(0)"), delete("b(1)")].map(|replacement| OtherFileFix {
        path: tmp.path().join("ctor.h"),
        diagnostic: "readability-redundant-member-init".to_string(),
        replacement,
        ..header_fix(tmp.path())
    });
    let run = |added_lines: Vec<u32>| {
        let clang_params = ClangParams {
            repo_root: tmp.path().to_path_buf(),
            gen_patch: true,
            lines_changed_only: LinesChangedOnly::On,
            ..Default::default()
        };
        let mut source = FileObj::from(PathBuf::from("fix.cpp"), vec![2], vec![2..=2]);
        source.tidy_advice = Some(TidyAdvice {
            notes: vec![source_note()],
            ..Default::default()
        });
        let files = as_files(vec![
            source,
            FileObj::from(PathBuf::from("ctor.h"), added_lines, vec![1..=8]),
        ]);
        let fixes = TidyFixes {
            others: fixes.to_vec(),
            ..Default::default()
        };
        let mut logs = vec![vec![], vec![]];
        apply_other_file_fixes(&files, &[(0, fixes)], &clang_params, &mut logs).unwrap();
        (patched(&files[1]), messages(&logs[0]).join("\n"))
    };
    // the comment is on line 4, which did not change
    let (patched, logs) = run(vec![3, 5]);
    assert_eq!(patched, None);
    assert!(logs.contains("`--lines-changed-only`"), "{logs}");
    // all three lines changed
    let (patched, logs) = run(vec![3, 4, 5]);
    assert_eq!(
        patched.unwrap(),
        CTOR.replace("T() : a(0)\n  /* keep */\n  , b(1) {}", "T()   {}"),
        "{logs}"
    );
}
