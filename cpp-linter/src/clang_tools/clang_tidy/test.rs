#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    str::FromStr,
    sync::{Arc, Mutex},
};

use clang_tools_manager::RequestedVersion;
use regex::Regex;

use crate::{
    clang_tools::{ClangTool, clang_tidy::parse_tidy_output},
    cli::{ClangParams, LinesChangedOnly},
    common_fs::FileObj,
};

use super::{
    CLANG_DIAGNOSTICS_URL, ClangCaptureError, CompilationUnit, ExportedFixes, FixPaths,
    NOTE_HEADER, OtherFileFix, Replacement, TidyAdvice, TidyNotification, apply_fixes,
    other_files::FixedLine, parse_exported_fixes, run_clang_tidy, tally_tidy_advice, tidy_failure,
};

#[test]
fn clang_diagnostic_link() {
    let note = TidyNotification {
        filename: String::from("some_src.cpp"),
        line: 1504,
        cols: 9,
        rationale: String::from("file not found"),
        severity: String::from("error"),
        diagnostic: String::from("clang-diagnostic-error"),
        suggestion: vec![],
        fixed_lines: vec![],
        skipped_fixes: vec![],
    };
    assert_eq!(note.diagnostic_link(), note.diagnostic);
}

#[test]
fn clang_diagnostic_warning_link() {
    let note = TidyNotification {
        filename: String::from("some_src.cpp"),
        line: 1504,
        cols: 9,
        rationale: String::from("unused variable 'x'"),
        severity: String::from("warning"),
        diagnostic: String::from("clang-diagnostic-unused-variable"),
        suggestion: vec![],
        fixed_lines: vec![],
        skipped_fixes: vec![],
    };
    let expected = format!(
        "[{}]({CLANG_DIAGNOSTICS_URL}#w{})",
        note.diagnostic, "unused-variable",
    );
    assert_eq!(note.diagnostic_link(), expected);
}

#[test]
fn clang_diagnostic_link_anchor() {
    for (diagnostic, anchor) in [
        ("clang-diagnostic-c++11-narrowing", "wc-11-narrowing"),
        ("clang-diagnostic-#pragma-messages", "w-pragma-messages"),
        ("clang-diagnostic-#warnings", "w-warnings"),
        ("clang-diagnostic-effc++", "weffc"),
    ] {
        let note = TidyNotification {
            filename: String::from("some_src.cpp"),
            line: 1,
            cols: 1,
            rationale: String::from("some rationale"),
            severity: String::from("warning"),
            diagnostic: String::from(diagnostic),
            suggestion: vec![],
            fixed_lines: vec![],
            skipped_fixes: vec![],
        };
        assert_eq!(
            note.diagnostic_url(),
            Some(format!("{CLANG_DIAGNOSTICS_URL}#{anchor}"))
        );
    }
}

#[test]
fn clang_analyzer_link() {
    let note = TidyNotification {
        filename: String::from("some_src.cpp"),
        line: 1504,
        cols: 9,
        rationale: String::from("Dereference of null pointer (loaded from variable 'pipe_num')"),
        severity: String::from("warning"),
        diagnostic: String::from("clang-analyzer-core.NullDereference"),
        suggestion: vec![],
        fixed_lines: vec![],
        skipped_fixes: vec![],
    };
    let expected = format!(
        "[{}](https://clang.llvm.org/extra/clang-tidy/checks/{}/{}.html)",
        note.diagnostic, "clang-analyzer", "core.NullDereference",
    );
    assert_eq!(note.diagnostic_link(), expected);
}

#[test]
fn invalid_diagnostic_link() {
    let expected = "no_diagnostic_name".to_string();
    let note = TidyNotification {
        filename: String::from("some_src.cpp"),
        line: 1504,
        cols: 9,
        rationale: String::from("some rationale"),
        severity: String::from("warning"),
        diagnostic: expected.clone(),
        suggestion: vec![],
        fixed_lines: vec![],
        skipped_fixes: vec![],
    };
    assert_eq!(note.diagnostic_link(), expected);
}

// ***************** test for regex parsing of clang-tidy stdout

#[test]
fn regex_capture() {
    let src = "tests/demo/demo.hpp:11:11: \
    warning: use a trailing return type for this function \
    [modernize-use-trailing-return-type,-warnings-as-errors]";
    let pat = Regex::new(NOTE_HEADER).unwrap();
    let cap = pat.captures(src).unwrap();
    assert_eq!(
        cap.get(0).unwrap().as_str(),
        format!(
            "{}:{}:{}: {}:{}[{},-warnings-as-errors]",
            cap.get(1).unwrap().as_str(),
            cap.get(2).unwrap().as_str(),
            cap.get(3).unwrap().as_str(),
            cap.get(4).unwrap().as_str(),
            cap.get(5).unwrap().as_str(),
            cap.get(6).unwrap().as_str()
        )
        .as_str()
    )
}

#[test]
fn regex_capture_diagnostic_names() {
    let pat = Regex::new(NOTE_HEADER).unwrap();
    for (line, name) in [
        (
            "src/a.cpp:2:30: error: type 'double' cannot be narrowed to 'int' \
            in initializer list [clang-diagnostic-c++11-narrowing]",
            "clang-diagnostic-c++11-narrowing",
        ),
        (
            "src/a.cpp:4:9: warning: hi [clang-diagnostic-#pragma-messages]",
            "clang-diagnostic-#pragma-messages",
        ),
        (
            "src/a.cpp:5:2: warning: todo [clang-diagnostic-#warnings,-warnings-as-errors]",
            "clang-diagnostic-#warnings",
        ),
        (
            "src/a.cpp:126:25: warning: 15 is a magic number; consider replacing it \
            with a named constant \
            [cppcoreguidelines-avoid-magic-numbers,readability-magic-numbers]",
            "cppcoreguidelines-avoid-magic-numbers",
        ),
        (
            "src/a.cpp:7:1: warning: use auto [modernize-use-auto]",
            "modernize-use-auto",
        ),
    ] {
        assert_eq!(&pat.captures(line).unwrap()[6], name, "{line}");
    }
    // Brackets in the message that do not hold a diagnostic name are not taken as one.
    let cap = pat
        .captures("src/a.cpp:1:1: note: in instantiation [with auto = typename T::type]")
        .unwrap();
    assert_eq!(&cap[6], "with");
}

#[test]
fn use_extra_args() {
    let exe_path = ClangTool::ClangTidy
        .get_exe_path(
            &RequestedVersion::from_str(
                env::var("CLANG_VERSION").unwrap_or("".to_string()).as_str(),
            )
            .unwrap(),
        )
        .unwrap();
    let tmp_workspace = crate::test_common::setup_tmp_workspace();
    let file = FileObj::new(PathBuf::from("demo/demo.cpp"));
    let arc_file = Arc::new(Mutex::new(file));
    let extra_args = vec!["-std=c++17".to_string(), "-Wall".to_string()];
    let clang_params = ClangParams {
        style: "".to_string(),
        tidy_checks: "".to_string(), // use .clang-tidy config file
        lines_changed_only: LinesChangedOnly::Off,
        database: None,
        extra_args: extra_args.clone(), // <---- the reason for this test
        database_json: None,
        format_filter: None,
        tidy_filter: None,
        clang_tidy_command: Some(exe_path),
        clang_format_command: None,
        repo_root: tmp_workspace.path().to_path_buf(),
        gen_patch: false,
    };
    let mut file_lock = arc_file.lock().unwrap();
    fs::create_dir_all(clang_params.get_cache_path()).unwrap();
    let logs = run_clang_tidy(&mut file_lock, &clang_params)
        .unwrap()
        .0
        .into_iter()
        .filter_map(|(_lvl, msg)| {
            if msg.contains("Running ") {
                Some(msg)
            } else {
                None
            }
        })
        .collect::<Vec<String>>();
    let args = &logs
        .first()
        .expect("expected a log message about invoked clang-tidy command")
        .split(' ')
        .collect::<Vec<&str>>();
    println!("args: {:?}", args);
    for arg in &extra_args {
        let extra_arg = format!("--extra-arg={arg}");
        assert!(args.contains(&extra_arg.as_str()));
    }
}

#[test]
fn skip_parse_tidy_diagnostic_rationale() {
    let tidy_out = r#"
TrenchBroom/TrenchBroom/common/test/src/mdl/tst_ReadFreeImageTexture.cpp:46:19: error: use of undeclared identifier 'readFreeImageTexture' [clang-diagnostic-error]
   46 |            return readFreeImageTexture(reader);
      |                   ^
TrenchBroom/TrenchBroom/lib/KdLib/include/kd/result.h:659:32: note: in instantiation of function template specialization 'tb::mdl::(anonymous namespace)::loadTexture(const std::string &)::(anonymous class)::operator()<std::shared_ptr<tb::fs::File>>' requested here
  659 |     using Fn_Result = decltype(f(std::declval<Value&&>()));
      |                                ^
TrenchBroom/TrenchBroom/lib/KdLib/include/kd/result.h:2949:29: note: in instantiation of function template specialization 'kdl::result<std::shared_ptr<tb::fs::File>, kdl::result_error>::and_then<(lambda at TrenchBroom/TrenchBroom/common/test/src/mdl/tst_ReadFreeImageTexture.cpp:44:48)>' requested here
 2949 |   return std::forward<R>(r).and_then(t.and_then);
      |                             ^
TrenchBroom/TrenchBroom/common/test/src/mdl/tst_ReadFreeImageTexture.cpp:44:32: note: in instantiation of function template specialization 'kdl::detail::operator|<kdl::result<std::shared_ptr<tb::fs::File>, kdl::result_error>, (lambda at TrenchBroom/TrenchBroom/common/test/src/mdl/tst_ReadFreeImageTexture.cpp:44:48)>' requested here
   44 |   return diskFS.openFile(name) | kdl::and_then([](const auto& file) {
      |                                ^
TrenchBroom/TrenchBroom/lib/KdLib/include/kd/result.h:661:19: error: static assertion failed due to requirement 'is_result_v<int>': Function must return a result type [clang-diagnostic-error]
  661 |     static_assert(is_result_v<Fn_Result>, "Function must return a result type");
      |                   ^~~~~~~~~~~~~~~~~~~~~~
TrenchBroom/TrenchBroom/lib/KdLib/include/kd/result.h:2949:29: note: in instantiation of function template specialization 'kdl::result<std::shared_ptr<tb::fs::File>, kdl::result_error>::and_then<(lambda at TrenchBroom/TrenchBroom/common/test/src/mdl/tst_ReadFreeImageTexture.cpp:44:48)>' requested here
 2949 |   return std::forward<R>(r).and_then(t.and_then);
      |                             ^
TrenchBroom/TrenchBroom/common/test/src/mdl/tst_ReadFreeImageTexture.cpp:44:32: note: in instantiation of function template specialization 'kdl::detail::operator|<kdl::result<std::shared_ptr<tb::fs::File>, kdl::result_error>, (lambda at TrenchBroom/TrenchBroom/common/test/src/mdl/tst_ReadFreeImageTexture.cpp:44:48)>' requested here
   44 |   return diskFS.openFile(name) | kdl::and_then([](const auto& file) {
      |                                ^
TrenchBroom/TrenchBroom/lib/KdLib/include/kd/result.h:663:77: error: no type named 'type' in 'kdl::detail::chain_results<kdl::result<std::shared_ptr<tb::fs::File>, kdl::result_error>, int>' [clang-diagnostic-error]
  663 |     using Cm_Result = typename detail::chain_results<My_Result, Fn_Result>::type;
      |                       ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~^~~~
TrenchBroom/TrenchBroom/lib/KdLib/include/kd/result.h:667:48: error: no matching function for call to object of type 'const (lambda at TrenchBroom/TrenchBroom/common/test/src/mdl/tst_ReadFreeImageTexture.cpp:44:48)' [clang-diagnostic-error]
  667 |         [&](value_type&& v) { return Cm_Result{f(std::move(v))}; },
      |                                                ^
TrenchBroom/TrenchBroom/lib/KdLib/include/kd/result.h:667:29: note: while substituting into a lambda expression here
  667 |         [&](value_type&& v) { return Cm_Result{f(std::move(v))}; },
      |                             ^
TrenchBroom/TrenchBroom/lib/KdLib/include/kd/result.h:2949:29: note: in instantiation of function template specialization 'kdl::result<std::shared_ptr<tb::fs::File>, kdl::result_error>::and_then<(lambda at TrenchBroom/TrenchBroom/common/test/src/mdl/tst_ReadFreeImageTexture.cpp:44:48)>' requested here
 2949 |   return std::forward<R>(r).and_then(t.and_then);
      |                             ^
TrenchBroom/TrenchBroom/common/test/src/mdl/tst_ReadFreeImageTexture.cpp:44:32: note: in instantiation of function template specialization 'kdl::detail::operator|<kdl::result<std::shared_ptr<tb::fs::File>, kdl::result_error>, (lambda at TrenchBroom/TrenchBroom/common/test/src/mdl/tst_ReadFreeImageTexture.cpp:44:48)>' requested here
   44 |   return diskFS.openFile(name) | kdl::and_then([](const auto& file) {
      |                                ^
TrenchBroom/TrenchBroom/common/test/src/mdl/tst_ReadFreeImageTexture.cpp:44:48: note: candidate template ignored: substitution failure [with file:auto = typename std::remove_reference<shared_ptr<File> &>::type]
   44 |   return diskFS.openFile(name) | kdl::and_then([](const auto& file) {
      |                                                ^
"#;
    let advice = parse_tidy_output(tidy_out.as_bytes(), &None, &PathBuf::from(".")).unwrap();
    assert_eq!(advice.len(), 4);
    for note in advice {
        assert!(note.diagnostic.contains('-'));
        assert!(!note.diagnostic.contains(' '));
    }
}

#[test]
fn parse_colored_tidy_output() {
    // clang-tidy 18 output when `.clang-tidy` sets `UseColor: true`
    // cspell:ignore mwarning mvariable mnote deadcode
    let tidy_out = concat!(
        "\x1b[1ma.cpp:1:17: \x1b[0m\x1b[0;1;35mwarning: \x1b[0m\x1b[1mvariable name 'x' is too short, expected at least 3 characters [readability-identifier-length]\x1b[0m\n",
        "    1 | int main(){ int x = 0; x = 1; return 0; }\x1b[0m\n",
        "      | \x1b[0;1;32m                ^\n",
        "\x1b[0m\x1b[1ma.cpp:1:24: \x1b[0m\x1b[0;1;35mwarning: \x1b[0m\x1b[1mValue stored to 'x' is never read [clang-analyzer-deadcode.DeadStores]\x1b[0m\n",
        "    1 | int main(){ int x = 0; x = 1; return 0; }\x1b[0m\n",
        "      | \x1b[0;1;32m                       ^   ~\n",
        "\x1b[0m\x1b[1ma.cpp:1:24: \x1b[0m\x1b[0;1;36mnote: \x1b[0mValue stored to 'x' is never read\x1b[0m\n",
        "    1 | int main(){ int x = 0; x = 1; return 0; }\x1b[0m\n",
        "      | \x1b[0;1;32m                       ^   ~\n",
        "\x1b[0m\n",
    );
    let notes = parse_tidy_output(tidy_out.as_bytes(), &None, &PathBuf::from(".")).unwrap();
    let diagnostics = notes
        .iter()
        .map(|n| n.diagnostic.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        diagnostics,
        [
            "readability-identifier-length",
            "clang-analyzer-deadcode.DeadStores"
        ]
    );
    assert_eq!(notes[0].filename, "a.cpp");
    assert_eq!((notes[1].line, notes[1].cols), (1, 24));
    for note in &notes {
        assert!(!note.rationale.contains('\x1b'));
        assert!(note.suggestion.iter().all(|l| !l.contains('\x1b')));
    }
}

fn dummy_note(filename: &str, fixed_lines: Vec<u32>) -> TidyNotification {
    TidyNotification {
        filename: filename.to_string(),
        line: 5,
        cols: 1,
        severity: String::from("warning"),
        rationale: String::from("a dummy rationale"),
        diagnostic: String::from("modernize-use-auto"),
        suggestion: vec![],
        fixed_lines,
        skipped_fixes: vec![],
    }
}

#[test]
fn tally_counts_matching_notes() {
    use super::{TidyAdvice, tally_tidy_advice};

    let mut file = FileObj::new(PathBuf::from("demo.cpp"));
    file.tidy_advice = Some(TidyAdvice {
        notes: vec![
            // matches the file name -> counted
            dummy_note("demo.cpp", vec![]),
            // does not match the file name -> not counted
            dummy_note("other.cpp", vec![]),
        ],
        ..Default::default()
    });
    let files = vec![Arc::new(Mutex::new(file))];
    assert_eq!(tally_tidy_advice(&files).unwrap(), 1);
}

#[test]
fn suggestion_help_with_and_without_fixes() {
    use super::TidyAdvice;

    let advice = TidyAdvice {
        notes: vec![dummy_note("demo.cpp", vec![5])],
        ..Default::default()
    };
    // A fixed line within the range yields the severity, the diagnostic and the rationale.
    let help = advice.get_suggestion_help(1, 10);
    assert_eq!(
        help,
        "<img alt=\"⚠\" width=\"20\" align=\"absmiddle\" src=\"https://cpp-linter.github.io/m/w.png\"> **Warning**: [modernize-use-auto](https://clang.llvm.org/extra/clang-tidy/checks/modernize/use-auto.html)\n\na dummy rationale\n"
    );
    // No fixed line within the range: the suggestion only has clang-format changes.
    let help = advice.get_suggestion_help(20, 30);
    assert_eq!(help, "**clang-format** suggests this formatting.\n");
}

#[test]
fn review_text_for_other_severities() {
    let mut note = dummy_note("demo.cpp", vec![]);
    note.severity = String::from("note");
    assert_eq!(
        note.review_text(),
        "ℹ **Note**: [modernize-use-auto](https://clang.llvm.org/extra/clang-tidy/checks/modernize/use-auto.html)\n\na dummy rationale\n"
    );
}

#[test]
fn suggestion_help_lists_a_multi_line_fix_once() {
    use super::{SkippedFix, TidyAdvice};

    // One fix that changes two lines of the same hunk (e.g. adding braces).
    let mut note = dummy_note("demo.cpp", vec![5, 6]);
    note.skipped_fixes.push(SkippedFix {
        file: "demo.h".to_string(),
        reason: "that file is not one of the analyzed files".to_string(),
    });
    let advice = TidyAdvice {
        notes: vec![note],
        ..Default::default()
    };
    let help = advice.get_suggestion_help(1, 10);
    assert_eq!(help.matches("a dummy rationale").count(), 1);
    assert_eq!(
        help.matches("/m/w.png\"> This fix was not applied").count(),
        1
    );
    // The note is still listed when only one of its fixed lines is in the hunk.
    let help = advice.get_suggestion_help(6, 8);
    assert_eq!(help.matches("a dummy rationale").count(), 1);
}

#[test]
fn suggestion_help_with_skipped_fixes() {
    use super::{SkippedFix, TidyAdvice};

    let mut note = dummy_note("demo.cpp", vec![5]);
    note.skipped_fixes.push(SkippedFix {
        file: "demo.h".to_string(),
        reason: "that file is not one of the analyzed files".to_string(),
    });
    let advice = TidyAdvice {
        notes: vec![note],
        ..Default::default()
    };
    let help = advice.get_suggestion_help(5, 5);
    assert!(help.contains(
        "/m/w.png\"> This fix was not applied because it also changes `demo.h`, \
        and that file is not one of the analyzed files.\n"
    ));
}

#[test]
fn parse_non_utf8_output() {
    let err = parse_tidy_output(&[0xFF, 0xFE], &None, &PathBuf::from(".")).unwrap_err();
    assert!(matches!(err, ClangCaptureError::NonUtf8Output { .. }));
}

/// A missing include, exactly as clang-tidy prints it (it reports clang's fatal
/// error as `error`), is the note that the comment counts as a missing include.
#[test]
fn parse_missing_include() {
    let notes = parse_tidy_output(
        b"demo.cpp:1:10: error: 'nope.h' file not found [clang-diagnostic-error]\n",
        &None,
        &env::current_dir().unwrap(),
    )
    .unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].severity, "error");
    assert_eq!(notes[0].diagnostic, "clang-diagnostic-error");
    assert!(
        notes[0].rationale.ends_with("file not found"),
        "{:?}",
        notes[0].rationale
    );
}

#[test]
fn parse_with_database_units() {
    let build_dir = env::current_dir().unwrap().join("build");
    let database_json = Some(vec![
        CompilationUnit {
            directory: build_dir.to_string_lossy().to_string(),
            file: "../other.cpp".to_string(),
        },
        CompilationUnit {
            directory: build_dir.to_string_lossy().to_string(),
            file: "../demo.cpp".to_string(),
        },
    ]);
    let tidy_out = format!(
        "{}:1:1: warning: some rationale [modernize-use-auto]\n\
        {}:2:1: warning: other rationale [modernize-use-auto]\n",
        build_dir.join("../demo.cpp").to_string_lossy(),
        build_dir.join("../unknown.cpp").to_string_lossy(),
    );
    let notes = parse_tidy_output(
        tidy_out.as_bytes(),
        &database_json,
        &env::current_dir().unwrap(),
    )
    .unwrap();
    assert_eq!(notes.len(), 2);
    // path of a file in the database is resolved and made relative to the repo root
    assert_eq!(notes[0].filename, "demo.cpp");
    // path of a file not in the database is also made relative to the repo root
    assert_eq!(notes[1].filename, "unknown.cpp");

    // clang-tidy can also report the path exactly as written in the database (eg. meson)
    let notes = parse_tidy_output(
        b"../demo.cpp:1:1: warning: some rationale [modernize-use-auto]\n",
        &database_json,
        &env::current_dir().unwrap(),
    )
    .unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].filename, "demo.cpp");
}

fn make_clang_params(
    repo_root: &std::path::Path,
    clang_tidy_command: Option<PathBuf>,
) -> ClangParams {
    ClangParams {
        tidy_checks: "-*,modernize-use-auto".to_string(),
        clang_tidy_command,
        repo_root: repo_root.to_path_buf(),
        ..Default::default()
    }
}

#[test]
fn tidy_missing_source_file() {
    let tmp_workspace = crate::test_common::setup_tmp_workspace();
    let clang_params = make_clang_params(tmp_workspace.path(), Some(PathBuf::from("clang-tidy")));
    let file = Mutex::new(FileObj::new(PathBuf::from("demo/missing.cpp")));
    let err = run_clang_tidy(&mut file.lock().unwrap(), &clang_params).unwrap_err();
    assert!(matches!(err, ClangCaptureError::ReadFileFailed { .. }));
}

#[test]
fn tidy_command_not_found() {
    let tmp_workspace = crate::test_common::setup_tmp_workspace();
    let clang_params = make_clang_params(
        tmp_workspace.path(),
        Some(tmp_workspace.path().join("non-existent-clang-tidy")),
    );
    let file = Mutex::new(FileObj::new(PathBuf::from("demo/demo.cpp")));
    let err = run_clang_tidy(&mut file.lock().unwrap(), &clang_params).unwrap_err();
    assert!(matches!(err, ClangCaptureError::FailedToRunCommand { .. }));
    // the source file is left untouched
    assert_eq!(
        fs::read_to_string(tmp_workspace.path().join("demo/demo.cpp")).unwrap(),
        fs::read_to_string("tests/demo/demo.cpp").unwrap()
    );
}

#[cfg(unix)]
#[test]
fn tidy_cache_not_writable() {
    let tmp_workspace = crate::test_common::setup_tmp_workspace();
    let tools_dir = tempfile::tempdir().unwrap();
    let fake_tidy = crate::test_common::make_fake_tool(tools_dir.path(), "clang-tidy", "");
    let mut clang_params = make_clang_params(tmp_workspace.path(), Some(fake_tidy));
    clang_params.gen_patch = true;
    // a directory where the patched file should be cached
    fs::create_dir_all(clang_params.get_cache_path().join("demo/demo.cpp")).unwrap();
    let file = Mutex::new(FileObj::new(PathBuf::from("demo/demo.cpp")));
    let err = run_clang_tidy(&mut file.lock().unwrap(), &clang_params).unwrap_err();
    assert!(matches!(err, ClangCaptureError::WriteFileFailed { .. }));
}

#[cfg(unix)]
#[test]
fn tidy_non_utf8_output() {
    let tmp_workspace = crate::test_common::setup_tmp_workspace();
    let tools_dir = tempfile::tempdir().unwrap();
    let fake_tidy = crate::test_common::make_fake_tool(
        tools_dir.path(),
        "clang-tidy",
        r"printf '\377\376'; printf 'some summary' >&2",
    );
    let clang_params = make_clang_params(tmp_workspace.path(), Some(fake_tidy));
    let file = Mutex::new(FileObj::new(PathBuf::from("demo/demo.cpp")));
    let err = run_clang_tidy(&mut file.lock().unwrap(), &clang_params).unwrap_err();
    assert!(matches!(err, ClangCaptureError::NonUtf8Output { .. }));
}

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

const FIX_HEADER: &str = "#pragma once\nvoid set(int *p);\n";
const FIX_SOURCE: &str = "#include \"fix.h\"\nvoid set(int *p) {\n  int x = *p;\n  (void)x;\n}\n";

/// A fix for a diagnostic in the analyzed source file can also change a header
/// (see cpp-linter/cpp-linter-rs#475).
/// Neither file in the worktree should be modified,
/// but the fix for the analyzed file should be cached.
#[test]
fn fixes_do_not_modify_worktree() {
    let tmp_workspace = tempfile::TempDir::with_prefix("cpp-linter-unit-tests_").unwrap();
    fs::write(tmp_workspace.path().join("fix.h"), FIX_HEADER).unwrap();
    fs::write(tmp_workspace.path().join("fix.cpp"), FIX_SOURCE).unwrap();
    let clang_params = ClangParams {
        tidy_checks: "-*,readability-non-const-parameter".to_string(),
        clang_tidy_command: Some(get_tidy_exe()),
        repo_root: tmp_workspace.path().to_path_buf(),
        gen_patch: true,
        ..Default::default()
    };
    let file = Mutex::new(FileObj::new(PathBuf::from("fix.cpp")));
    let mut file = file.lock().unwrap();
    let (_logs, fixes) = run_clang_tidy(&mut file, &clang_params).unwrap();

    // worktree is untouched
    assert_eq!(
        fs::read_to_string(tmp_workspace.path().join("fix.h")).unwrap(),
        FIX_HEADER
    );
    assert_eq!(
        fs::read_to_string(tmp_workspace.path().join("fix.cpp")).unwrap(),
        FIX_SOURCE
    );

    // the fix for the analyzed file is cached
    let patched = fs::read_to_string(file.patched_path.as_ref().unwrap()).unwrap();
    assert_eq!(
        patched,
        FIX_SOURCE.replace("set(int *p)", "set(const int *p)")
    );
    // the exported fixes are cleaned up
    assert!(
        !fs::read_dir(clang_params.get_cache_path())
            .unwrap()
            .any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".yml"))
    );

    let notes = &file.tidy_advice.as_ref().unwrap().notes;
    let note = notes
        .iter()
        .find(|n| n.diagnostic == "readability-non-const-parameter")
        .unwrap();
    assert_eq!(note.fixed_lines, vec![2]);

    // the fix for the header is returned (to be applied later, if allowed)
    assert_eq!(fixes.own.len(), 1);
    assert_eq!(fixes.others.len(), 1);
    let header_fix = &fixes.others[0];
    assert_eq!(header_fix.diagnostic, "readability-non-const-parameter");
    assert!(header_fix.path.ends_with("fix.h"));
}

#[test]
fn fixes_not_cached_when_gen_patch_false() {
    let tmp_workspace = tempfile::TempDir::with_prefix("cpp-linter-unit-tests_").unwrap();
    fs::write(tmp_workspace.path().join("fix.h"), FIX_HEADER).unwrap();
    fs::write(tmp_workspace.path().join("fix.cpp"), FIX_SOURCE).unwrap();
    let clang_params = ClangParams {
        tidy_checks: "-*,readability-non-const-parameter".to_string(),
        clang_tidy_command: Some(get_tidy_exe()),
        repo_root: tmp_workspace.path().to_path_buf(),
        gen_patch: false,
        ..Default::default()
    };
    let file = Mutex::new(FileObj::new(PathBuf::from("fix.cpp")));
    let mut file = file.lock().unwrap();
    let (_logs, fixes) = run_clang_tidy(&mut file, &clang_params).unwrap();

    // patched_path is None because gen_patch is false
    assert!(file.patched_path.is_none());

    // but notes and advice are still populated
    let notes = &file.tidy_advice.as_ref().unwrap().notes;
    let note = notes
        .iter()
        .find(|n| n.diagnostic == "readability-non-const-parameter")
        .unwrap();
    assert_eq!(note.fixed_lines, vec![2]);
    assert_eq!(fixes.own.len(), 1);
    assert_eq!(fixes.others.len(), 1);
}

/// A file name that starts with `-` is not read as an option by clang-tidy.
#[test]
fn file_name_starts_with_dash() {
    let tmp_workspace = tempfile::TempDir::with_prefix("cpp-linter-unit-tests_").unwrap();
    fs::write(tmp_workspace.path().join("fix.h"), FIX_HEADER).unwrap();
    fs::write(tmp_workspace.path().join("-fix.cpp"), FIX_SOURCE).unwrap();
    let clang_params = ClangParams {
        tidy_checks: "-*,readability-non-const-parameter".to_string(),
        clang_tidy_command: Some(get_tidy_exe()),
        repo_root: tmp_workspace.path().to_path_buf(),
        lines_changed_only: LinesChangedOnly::On,
        gen_patch: true,
        ..Default::default()
    };
    // only line 2 (the diagnostic's line) was added, so `--line-filter` is used too
    #[allow(clippy::single_range_in_vec_init)]
    let file = Mutex::new(FileObj::from(
        PathBuf::from("-fix.cpp"),
        vec![2],
        vec![2..=2],
    ));
    let mut file = file.lock().unwrap();
    let (logs, _fixes) = run_clang_tidy(&mut file, &clang_params).unwrap();
    let file_arg = format!(" {}", Path::new(".").join("-fix.cpp").display());
    assert!(
        logs.iter().any(|(_, msg)| msg.contains(&file_arg)),
        "{logs:?}"
    );
    let notes = &file.tidy_advice.as_ref().unwrap().notes;
    let note = notes
        .iter()
        .find(|n| n.diagnostic == "readability-non-const-parameter")
        .unwrap();
    assert_eq!(note.filename, "-fix.cpp");
    assert_eq!(note.fixed_lines, vec![2]);
    let patched = fs::read_to_string(file.patched_path.as_ref().unwrap()).unwrap();
    assert_eq!(
        patched,
        FIX_SOURCE.replace("set(int *p)", "set(const int *p)")
    );
}

fn dummy_fixes(target: &Path) -> String {
    let target = target.to_string_lossy();
    format!(
        r#"---
MainSourceFile:  '{target}'
Diagnostics:
  - DiagnosticName:  modernize-use-auto
    DiagnosticMessage:
      Message:         'a ''quoted'' rationale'
      FilePath:        '{target}'
      FileOffset:      7
      Replacements:
        - FilePath:        'fix.h'
          Offset:          0
          Length:          4
          ReplacementText: 'nope'
        - FilePath:        '{target}'
          Offset:          7
          Length:          3
          ReplacementText: "auto\nx"
        # a duplicate is ignored
        - FilePath:        '{target}'
          Offset:          7
          Length:          3
          ReplacementText: "auto\nx"
    Level:           Warning
    BuildDirectory:  '{build_dir}'
  # a fix with an out-of-bounds part is ignored, with its part for another file
  - DiagnosticName:  modernize-use-auto
    DiagnosticMessage:
      Message:         'another rationale'
      FilePath:        '{target}'
      FileOffset:      0
      Replacements:
        - FilePath:        '{target}'
          Offset:          0
          Length:          4
          ReplacementText: 'nope'
        - FilePath:        '{target}'
          Offset:          100
          Length:          1
          ReplacementText: 'oob'
        - FilePath:        'fix.h'
          Offset:          4
          Length:          1
          ReplacementText: 'nope'
    Level:           Warning
    BuildDirectory:  '{build_dir}'
  # a fix that overlaps another fix is ignored, with its part for another file
  - DiagnosticName:  readability-identifier-naming
    DiagnosticMessage:
      Message:         'an overlapping fix'
      FilePath:        '{target}'
      FileOffset:      8
      Replacements:
        - FilePath:        '{target}'
          Offset:          8
          Length:          1
          ReplacementText: 'overlap'
        - FilePath:        'fix.h'
          Offset:          8
          Length:          1
          ReplacementText: 'nope'
    Level:           Warning
    BuildDirectory:  '{build_dir}'
...
"#,
        build_dir = target
            .trim_end_matches("demo.cpp")
            .trim_end_matches(['/', '\\']),
    )
}

#[test]
fn apply_exported_fixes() {
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("demo.cpp");
    let content = b"line\n  int y;\n";
    let fixes: ExportedFixes = serde_saphyr::from_str(&dummy_fixes(&target)).unwrap();
    assert_eq!(fixes.diagnostics.len(), 3);
    let mut notes = vec![dummy_note("demo.cpp", vec![])];
    notes[0].line = 2;
    let mut logs = vec![];
    let mut paths = FixPaths::new(&target, tmp.path());
    let (patched, tidy_fixes) = apply_fixes(&fixes, &mut paths, content, &mut notes, &mut logs);
    assert_eq!(String::from_utf8(patched).unwrap(), "line\n  auto\nx y;\n");
    assert_eq!(notes[0].fixed_lines, vec![2]);
    let messages = logs.into_iter().map(|(_, msg)| msg).collect::<Vec<_>>();
    assert_eq!(messages.len(), 2, "{messages:#?}");
    assert!(messages[0].contains("out of bounds"));
    assert!(
        messages[1].contains("readability-identifier-naming because it overlaps"),
        "{messages:#?}"
    );
    // the fixes with an out-of-bounds or overlapping part are not applied at all
    assert!(tidy_fixes.own.iter().all(|(id, _)| *id == 0));
    assert_eq!(
        tidy_fixes.fixed,
        vec![FixedLine::new(0, &notes[0], 2)],
        "{:#?}",
        tidy_fixes.fixed
    );
    // the fix for another file is not applied, but returned
    assert_eq!(
        tidy_fixes.others,
        vec![OtherFileFix {
            path: tmp.path().join("fix.h"),
            diagnostic: "modernize-use-auto".to_string(),
            id: 0,
            replacement: Replacement {
                offset: 0,
                length: 4,
                text: "nope".to_string(),
            },
            // the matching note, to explain the fix once it is applied
            note: Some(TidyNotification {
                fixed_lines: vec![],
                skipped_fixes: vec![],
                ..notes[0].clone()
            }),
        }]
    );
}

#[test]
fn apply_fixes_without_matching_note() {
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("demo.cpp");
    let content = b"line\n  int y;\n";
    let fixes: ExportedFixes = serde_saphyr::from_str(&dummy_fixes(&target)).unwrap();
    // the only note is about another line (eg. its diagnostic's note was filtered out)
    let mut notes = vec![dummy_note("demo.cpp", vec![])];
    notes[0].line = 1;
    let mut logs = vec![];
    let mut paths = FixPaths::new(&target, tmp.path());
    let (patched, tidy_fixes) = apply_fixes(&fixes, &mut paths, content, &mut notes, &mut logs);
    // the fix is still applied, but no note claims it
    assert_eq!(String::from_utf8(patched).unwrap(), "line\n  auto\nx y;\n");
    assert!(notes[0].fixed_lines.is_empty());
    // the fix for another file is still returned, without a note to explain it
    assert_eq!(tidy_fixes.others.len(), 1);
    assert_eq!(tidy_fixes.others[0].note, None);
}

#[test]
fn fix_paths_resolve() {
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("src/demo.cpp");
    let build_dir = tmp.path().join("build");
    let build_dir = build_dir.to_string_lossy();
    let mut paths = FixPaths::new(&target, tmp.path());
    // relative paths are resolved from the build directory
    assert!(paths.other_file(&build_dir, "../src/demo.cpp").is_none());
    // or from the working directory if no build directory is given
    assert!(paths.other_file("", "src/demo.cpp").is_none());
    assert_eq!(
        paths.other_file("", "src/demo.hpp"),
        Some(tmp.path().join("src/demo.hpp"))
    );
    // cached results are reused
    assert!(paths.other_file(&build_dir, "../src/demo.cpp").is_none());
}

/// Make a fake clang-tidy that runs `cmd` with the path given to `--export-fixes` as `$2`.
#[cfg(unix)]
fn make_fake_exporting_tidy_unix(dir: &Path, cmd: &str) -> PathBuf {
    crate::test_common::make_fake_tool(
        dir,
        "clang-tidy",
        &format!(
            r#"while [ "$#" -gt 0 ]; do
  if [ "$1" = "--export-fixes" ]; then {cmd}; fi
  shift
done"#
        ),
    )
}

#[cfg(unix)]
#[test]
fn tidy_bad_exported_fixes() {
    let tmp_workspace = crate::test_common::setup_tmp_workspace();
    let tools_dir = tempfile::tempdir().unwrap();
    let fake_tidy =
        make_fake_exporting_tidy_unix(tools_dir.path(), r#"printf 'Diagnostics: [' > "$2""#);
    let clang_params = make_clang_params(tmp_workspace.path(), Some(fake_tidy));
    let file = Mutex::new(FileObj::new(PathBuf::from("demo/demo.cpp")));
    let err = run_clang_tidy(&mut file.lock().unwrap(), &clang_params).unwrap_err();
    assert!(matches!(err, ClangCaptureError::ParseFixesFailed { .. }));
}

#[cfg(unix)]
#[test]
fn tidy_unreadable_exported_fixes() {
    let tmp_workspace = crate::test_common::setup_tmp_workspace();
    let tools_dir = tempfile::tempdir().unwrap();
    // a directory where the exported fixes should be
    let fake_tidy = make_fake_exporting_tidy_unix(tools_dir.path(), r#"mkdir "$2""#);
    let clang_params = make_clang_params(tmp_workspace.path(), Some(fake_tidy));
    let file = Mutex::new(FileObj::new(PathBuf::from("demo/demo.cpp")));
    let err = run_clang_tidy(&mut file.lock().unwrap(), &clang_params).unwrap_err();
    assert!(matches!(err, ClangCaptureError::ReadFileFailed { .. }));
}

#[test]
fn tidy_stale_fixes_not_removable() {
    let tmp_workspace = crate::test_common::setup_tmp_workspace();
    let clang_params = make_clang_params(tmp_workspace.path(), Some(PathBuf::from("clang-tidy")));
    // a directory where a stale file of exported fixes would be
    fs::create_dir_all(
        clang_params
            .get_cache_path()
            .join(format!("demo/demo.cpp.{}.fixes.yml", std::process::id())),
    )
    .unwrap();
    let file = Mutex::new(FileObj::new(PathBuf::from("demo/demo.cpp")));
    let err = run_clang_tidy(&mut file.lock().unwrap(), &clang_params).unwrap_err();
    assert!(matches!(err, ClangCaptureError::RemoveFileFailed { .. }));
}

/// A diagnostic reported in another file (eg. a header) can suggest a fix
/// for the analyzed file. The fixed lines are recorded in the header's note.
#[test]
fn fixed_lines_of_diagnostic_in_other_file() {
    let tmp = tempfile::tempdir().unwrap();
    let header = tmp.path().join("fix.h");
    fs::write(&header, FIX_HEADER).unwrap();
    let target = tmp.path().join("demo.cpp");
    let (target_str, header_str) = (target.to_string_lossy(), header.to_string_lossy());
    let yml = format!(
        r#"---
MainSourceFile:  '{target_str}'
Diagnostics:
  - DiagnosticName:  modernize-use-auto
    DiagnosticMessage:
      Message:         'a rationale'
      FilePath:        '{header_str}'
      FileOffset:      22
      Replacements:
        - FilePath:        '{target_str}'
          Offset:          7
          Length:          3
          ReplacementText: 'auto'
    Level:           Warning
    BuildDirectory:  '{build_dir}'
...
"#,
        build_dir = tmp.path().to_string_lossy(),
    );
    let fixes: ExportedFixes = serde_saphyr::from_str(&yml).unwrap();
    let mut notes = vec![dummy_note("fix.h", vec![])];
    notes[0].line = 2;
    let mut logs = vec![];
    let mut paths = FixPaths::new(&target, tmp.path());
    let (patched, tidy_fixes) = apply_fixes(
        &fixes,
        &mut paths,
        b"line\n  int y;\n",
        &mut notes,
        &mut logs,
    );
    assert_eq!(String::from_utf8(patched).unwrap(), "line\n  auto y;\n");
    assert!(logs.is_empty(), "{logs:#?}");
    assert!(tidy_fixes.others.is_empty());
    assert_eq!(notes[0].fixed_lines, vec![2]);
}

#[test]
fn tidy_failure_reasons() {
    // a crash: the stack dump is left out
    let crash = "LLVM ERROR: Cannot chdir into \"/gone/build\"!\n\
        PLEASE submit a bug report to https://github.com/llvm/llvm-project/issues/\n\
        Stack dump:\n0.\tProgram arguments: clang-tidy demo.cpp\n";
    assert_eq!(
        tidy_failure(false, crash, &[]).unwrap(),
        "LLVM ERROR: Cannot chdir into \"/gone/build\"!"
    );
    // a file without an entry in the compilation database is skipped
    let skipped = "Skipping /repo/demo.cpp. Compile command not found.\n";
    assert_eq!(
        tidy_failure(true, skipped, &[]).unwrap(),
        "Skipping /repo/demo.cpp. Compile command not found."
    );
    // an error exit without any explanation
    assert_eq!(
        tidy_failure(false, "", &[]).unwrap(),
        "clang-tidy exited with an error and reported nothing"
    );
    // compiler errors make clang-tidy exit with an error, but they are findings
    let compiler_errors = "1 error generated.\nError while processing demo.cpp.\n";
    assert!(tidy_failure(false, compiler_errors, &[dummy_note("demo.cpp", vec![])]).is_none());
    // a .clang-tidy file can turn off all checks for some folders
    assert!(tidy_failure(false, "Error: no checks enabled.\n", &[]).is_none());
    // but not a crash that only mentions those words
    let crash = "LLVM ERROR: Cannot chdir into \"/gone/no checks enabled/build\"!\n";
    assert!(tidy_failure(false, crash, &[]).is_some());
    // clang-tidy ignores a .clang-tidy file that it cannot parse, even if it then
    // exits successfully
    let unparsed = "Error parsing /repo/.clang-tidy: Invalid argument\n";
    assert_eq!(
        tidy_failure(true, unparsed, &[dummy_note("demo.cpp", vec![])]).unwrap(),
        "Error parsing /repo/.clang-tidy: Invalid argument"
    );
    // other messages are left out of the reason
    let noisy = "Running without flags.\n\
        /repo/.clang-tidy:2:1: error: unknown key 'NotAKey'\n\
        NotAKey: false\n\
        Error parsing /repo/.clang-tidy: Invalid argument\n";
    assert_eq!(
        tidy_failure(true, noisy, &[]).unwrap(),
        "/repo/.clang-tidy:2:1: error: unknown key 'NotAKey'\n\
         Error parsing /repo/.clang-tidy: Invalid argument"
    );
    // or ends up with no checks to run
    let no_checks =
        "Error parsing /repo/.clang-tidy: Invalid argument\nError: no checks enabled.\n";
    assert!(tidy_failure(false, no_checks, &[]).is_some());
    // a normal run, with or without a summary
    assert!(tidy_failure(true, "", &[]).is_none());
    assert!(tidy_failure(true, "2 warnings generated.\n", &[]).is_none());
}

#[test]
fn tally_counts_failed_files() {
    let mut failed = FileObj::new(PathBuf::from("demo.cpp"));
    failed.tidy_advice = Some(TidyAdvice {
        failed: true,
        ..Default::default()
    });
    let mut found = FileObj::new(PathBuf::from("demo.cpp"));
    found.tidy_advice = Some(TidyAdvice {
        notes: vec![dummy_note("demo.cpp", vec![])],
        ..Default::default()
    });
    let files = [failed, found].map(|file| Arc::new(Mutex::new(file)));
    assert_eq!(tally_tidy_advice(&files).unwrap(), 2);
}

#[cfg(unix)]
#[test]
fn tidy_crash_counts_as_failed() {
    let tmp_workspace = crate::test_common::setup_tmp_workspace();
    let tools_dir = tempfile::tempdir().unwrap();
    let fake_tidy = crate::test_common::make_fake_tool(
        tools_dir.path(),
        "clang-tidy",
        r#"printf 'LLVM ERROR: Cannot chdir into "/gone/build"!\nStack dump:\n0. clang-tidy\n' >&2; exit 134"#,
    );
    let mut clang_params = make_clang_params(tmp_workspace.path(), Some(fake_tidy));
    clang_params.gen_patch = true;
    let file = Mutex::new(FileObj::new(PathBuf::from("demo/demo.cpp")));
    let mut file = file.lock().unwrap();
    let (logs, fixes) = run_clang_tidy(&mut file, &clang_params).unwrap();
    let advice = file.tidy_advice.as_ref().unwrap();
    assert!(advice.failed);
    assert!(advice.notes.is_empty());
    assert!(fixes.own.is_empty() && fixes.others.is_empty());
    let (level, msg) = logs.last().unwrap();
    assert_eq!(*level, log::Level::Warn);
    assert!(msg.starts_with("clang-tidy did not analyze demo/demo.cpp"));
    assert!(msg.ends_with("LLVM ERROR: Cannot chdir into \"/gone/build\"!"));
}

#[cfg(unix)]
#[test]
fn tidy_unparsed_config_counts_as_failed() {
    let tmp_workspace = crate::test_common::setup_tmp_workspace();
    let tools_dir = tempfile::tempdir().unwrap();
    // clang-tidy falls back to other checks and exits successfully
    let fake_tidy = crate::test_common::make_fake_tool(
        tools_dir.path(),
        "clang-tidy",
        r#"printf 'Error parsing /repo/.clang-tidy: Invalid argument\n' >&2; exit 0"#,
    );
    let clang_params = make_clang_params(tmp_workspace.path(), Some(fake_tidy));
    let file = Mutex::new(FileObj::new(PathBuf::from("demo/demo.cpp")));
    let mut file = file.lock().unwrap();
    let (logs, _) = run_clang_tidy(&mut file, &clang_params).unwrap();
    assert!(file.tidy_advice.as_ref().unwrap().failed);
    let (level, msg) = logs.last().unwrap();
    assert_eq!(*level, log::Level::Warn);
    assert!(msg.ends_with("Error parsing /repo/.clang-tidy: Invalid argument"));
}

/// Make a workspace with `demo.cpp` and a compilation database (`build/compile_commands.json`).
fn workspace_with_database(database: &str) -> (tempfile::TempDir, ClangParams) {
    let tmp_workspace = tempfile::TempDir::with_prefix("cpp-linter-unit-tests_").unwrap();
    fs::write(
        tmp_workspace.path().join("demo.cpp"),
        "int main() { return 0; }\n",
    )
    .unwrap();
    let build = tmp_workspace.path().join("build");
    fs::create_dir(&build).unwrap();
    fs::write(build.join("compile_commands.json"), database).unwrap();
    let mut clang_params = make_clang_params(tmp_workspace.path(), Some(get_tidy_exe()));
    clang_params.database = Some(build);
    (tmp_workspace, clang_params)
}

/// A compilation database that was made in another folder (eg. on another machine).
#[test]
fn tidy_with_database_from_another_folder() {
    let missing = env::temp_dir().join("cpp-linter-unit-tests-missing-build-dir");
    assert!(!missing.exists());
    let database = serde_json::json!([{
        "directory": missing,
        "command": "c++ -c demo.cpp",
        "file": missing.join("demo.cpp"),
    }])
    .to_string();
    let (_tmp_workspace, clang_params) = workspace_with_database(&database);
    let file = Mutex::new(FileObj::new(PathBuf::from("demo.cpp")));
    let mut file = file.lock().unwrap();
    run_clang_tidy(&mut file, &clang_params).unwrap();
    assert!(file.tidy_advice.as_ref().unwrap().failed);
}

/// A compilation database without any entries (eg. a header-only CMake project).
#[test]
fn tidy_with_empty_database() {
    let (_tmp_workspace, clang_params) = workspace_with_database("[]");
    let file = Mutex::new(FileObj::new(PathBuf::from("demo.cpp")));
    let mut file = file.lock().unwrap();
    run_clang_tidy(&mut file, &clang_params).unwrap();
    assert!(file.tidy_advice.as_ref().unwrap().failed);
}

/// A compilation database that matches the checkout is used as usual.
#[test]
fn tidy_with_matching_database() {
    let (tmp_workspace, mut clang_params) = workspace_with_database("[]");
    let database = serde_json::json!([{
        "directory": tmp_workspace.path(),
        "command": "c++ -c demo.cpp",
        "file": tmp_workspace.path().join("demo.cpp"),
    }])
    .to_string();
    let build = clang_params.database.clone().unwrap();
    fs::write(build.join("compile_commands.json"), database).unwrap();
    clang_params.tidy_checks = "-*,modernize-use-trailing-return-type".to_string();
    let file = Mutex::new(FileObj::new(PathBuf::from("demo.cpp")));
    let mut file = file.lock().unwrap();
    run_clang_tidy(&mut file, &clang_params).unwrap();
    let advice = file.tidy_advice.as_ref().unwrap();
    assert!(!advice.failed);
    assert_eq!(advice.notes.len(), 1);
}

/// Check a file that `bugprone-integer-division` and `modernize-use-trailing-return-type`
/// have a finding for, with a blank `--tidy-checks`.
///
/// Returns the names of the checks with findings and the log of the clang-tidy command.
fn tidy_without_checks(config: Option<&str>) -> (Vec<String>, String) {
    let (tmp_workspace, mut clang_params) = workspace_with_database("[]");
    clang_params.database = None;
    clang_params.tidy_checks = String::new();
    let root = tmp_workspace.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("src/demo.cpp"),
        "double half(int a) { return a / 2; }\n",
    )
    .unwrap();
    if let Some(config) = config {
        fs::write(root.join(".clang-tidy"), config).unwrap();
    }
    let file = Mutex::new(FileObj::new(PathBuf::from("src/demo.cpp")));
    let mut file = file.lock().unwrap();
    let (logs, _) = run_clang_tidy(&mut file, &clang_params).unwrap();
    let advice = file.tidy_advice.as_ref().unwrap();
    assert!(!advice.failed);
    let checks = advice
        .notes
        .iter()
        .map(|note| note.diagnostic.clone())
        .collect();
    let command = logs
        .into_iter()
        .find_map(|(_, msg)| msg.starts_with("Running ").then_some(msg))
        .unwrap();
    (checks, command)
}

/// Without a `.clang-tidy` file (or with an empty one, which clang-tidy skips), the
/// recommended checks are used.
#[test]
fn tidy_uses_recommended_checks() {
    for config in [None, Some("")] {
        let (checks, command) = tidy_without_checks(config);
        assert_eq!(checks, ["bugprone-integer-division"]);
        assert!(command.contains(" --config=<recommended checks> "));
    }
}

/// The recommended checks set a warning option that clang-tidy 22 and older do not know.
/// That must not fail a clean file in a project that uses `-Werror`.
#[test]
fn recommended_checks_allow_werror() {
    let (_tmp_workspace, mut clang_params) = workspace_with_database("[]");
    clang_params.database = None;
    clang_params.tidy_checks = String::new();
    clang_params.extra_args = vec!["-Werror=unknown-warning-option".to_string()];
    let file = Mutex::new(FileObj::new(PathBuf::from("demo.cpp")));
    let mut file = file.lock().unwrap();
    run_clang_tidy(&mut file, &clang_params).unwrap();
    assert!(!file.tidy_advice.as_ref().unwrap().failed);
}

/// A `.clang-tidy` file replaces the recommended checks, also from a parent folder.
#[test]
fn tidy_config_replaces_recommended_checks() {
    let (checks, command) =
        tidy_without_checks(Some("Checks: '-*,modernize-use-trailing-return-type'\n"));
    assert_eq!(checks, ["modernize-use-trailing-return-type"]);
    assert!(!command.contains("--config"));
}

/// Check a file with a null dereference, which only the Clang Static Analyzer reports.
///
/// Returns the names of the checks with findings and the log of the clang-tidy command.
fn tidy_null_dereference(tidy_checks: &str, config: Option<&str>) -> (Vec<String>, String) {
    let (tmp_workspace, mut clang_params) = workspace_with_database("[]");
    clang_params.database = None;
    clang_params.tidy_checks = tidy_checks.to_string();
    let root = tmp_workspace.path();
    fs::write(
        root.join("demo.cpp"),
        "int load(int *p) {\n  if (p == nullptr) {\n    return *p;\n  }\n  return 0;\n}\n",
    )
    .unwrap();
    if let Some(config) = config {
        fs::write(root.join(".clang-tidy"), config).unwrap();
    }
    let file = Mutex::new(FileObj::new(PathBuf::from("demo.cpp")));
    let mut file = file.lock().unwrap();
    let (logs, _) = run_clang_tidy(&mut file, &clang_params).unwrap();
    let advice = file.tidy_advice.as_ref().unwrap();
    assert!(!advice.failed);
    let checks = advice
        .notes
        .iter()
        .map(|note| note.diagnostic.clone())
        .collect();
    let command = logs
        .into_iter()
        .find_map(|(_, msg)| msg.starts_with("Running ").then_some(msg))
        .unwrap();
    (checks, command)
}

/// clang-tidy 21 and older run the Clang Static Analyzer checks by default, which can
/// take minutes for one file. They must only run when they are asked for.
#[test]
fn tidy_runs_analyzer_only_on_request() {
    let (checks, command) = tidy_null_dereference("performance-*", None);
    assert_eq!(checks, [] as [&str; 0]);
    assert!(command.contains(" -checks -clang-analyzer-*,performance-* "));

    let (checks, _) = tidy_null_dereference("performance-*,clang-analyzer-core.*", None);
    assert_eq!(checks, ["clang-analyzer-core.NullDereference"]);
}

/// The checks of a `.clang-tidy` file stay as clang-tidy reads them.
#[test]
fn tidy_keeps_analyzer_checks_of_config() {
    let config = "Checks: '-*,clang-analyzer-core.*'\n";
    let (checks, command) = tidy_null_dereference("performance-*", Some(config));
    assert_eq!(checks, ["clang-analyzer-core.NullDereference"]);
    assert!(command.contains(" -checks performance-* "));
}

/// An error in a header is not a finding about the file that includes it,
/// but it makes that file's findings unreliable, so it must be mentioned.
#[test]
fn tidy_warns_about_error_in_header() {
    let (tmp_workspace, mut clang_params) = workspace_with_database("[]");
    clang_params.database = None;
    clang_params.tidy_checks = "-*,modernize-use-trailing-return-type".to_string();
    let root = tmp_workspace.path();
    fs::write(root.join("demo.hpp"), "#include <no_such_header.h>\n").unwrap();
    fs::write(root.join("demo.cpp"), "#include \"demo.hpp\"\nint a;\n").unwrap();
    let file = Mutex::new(FileObj::new(PathBuf::from("demo.cpp")));
    let mut file = file.lock().unwrap();
    let (logs, _) = run_clang_tidy(&mut file, &clang_params).unwrap();
    assert!(!file.tidy_advice.as_ref().unwrap().failed);
    let warnings: Vec<_> = logs
        .iter()
        .filter(|(level, _)| *level == log::Level::Warn)
        .map(|(_, msg)| msg.as_str())
        .collect();
    assert_eq!(
        warnings,
        [
            "clang-tidy could not compile demo.cpp, so its findings may be wrong or missing:\n\
            demo.hpp:1:10: error: 'no_such_header.h' file not found"
        ]
    );

    // an error in the file itself is a finding, so it needs no warning
    fs::write(root.join("demo.cpp"), "#include <no_such_header.h>\n").unwrap();
    let file = Mutex::new(FileObj::new(PathBuf::from("demo.cpp")));
    let mut file = file.lock().unwrap();
    let (logs, _) = run_clang_tidy(&mut file, &clang_params).unwrap();
    assert_eq!(file.tidy_advice.as_ref().unwrap().notes.len(), 1);
    assert!(logs.iter().all(|(level, _)| *level != log::Level::Warn));
}

/// clang-tidy reports a header relative to the build directory when the compilation
/// database has relative paths (eg. from Meson).
#[test]
fn tidy_names_header_from_relative_database() {
    let (tmp_workspace, mut clang_params) = workspace_with_database("[]");
    let root = tmp_workspace.path();
    let build = clang_params.database.clone().unwrap();
    let units = serde_json::json!([{
        "directory": build,
        "command": "c++ -c ../demo.cpp",
        "file": "../demo.cpp",
    }]);
    fs::write(build.join("compile_commands.json"), units.to_string()).unwrap();
    clang_params.database_json = Some(serde_json::from_value(units).unwrap());
    clang_params.tidy_checks = "-*,modernize-use-trailing-return-type".to_string();
    fs::write(root.join("demo.hpp"), "#include <no_such_header.h>\n").unwrap();
    fs::write(root.join("demo.cpp"), "#include \"demo.hpp\"\nint a;\n").unwrap();
    let file = Mutex::new(FileObj::new(PathBuf::from("demo.cpp")));
    let mut file = file.lock().unwrap();
    let (logs, _) = run_clang_tidy(&mut file, &clang_params).unwrap();
    let (_, warning) = logs
        .iter()
        .find(|(level, _)| *level == log::Level::Warn)
        .unwrap();
    assert!(
        warning.contains("\ndemo.hpp:1:10: error:"),
        "unexpected path: {warning}"
    );
}

/// The same relative header path can exist in more than one build directory.
/// Only the directory of the analyzed file is the right one.
#[test]
fn tidy_names_header_from_own_build_directory() {
    let (tmp_workspace, mut clang_params) = workspace_with_database("[]");
    let root = tmp_workspace.path();
    let units = ["a", "b"].map(|name| {
        let dir = root.join(name);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("demo.hpp"), "#include <no_such_header.h>\n").unwrap();
        fs::write(dir.join("demo.cpp"), "#include \"demo.hpp\"\nint a;\n").unwrap();
        serde_json::json!({
            "directory": dir,
            "command": "c++ -c demo.cpp",
            "file": "demo.cpp",
        })
    });
    let units = serde_json::json!(units);
    let database = clang_params.database.as_ref().unwrap();
    fs::write(database.join("compile_commands.json"), units.to_string()).unwrap();
    clang_params.database_json = Some(serde_json::from_value(units).unwrap());
    clang_params.tidy_checks = "-*,modernize-use-trailing-return-type".to_string();
    for name in ["a", "b"] {
        let file = Mutex::new(FileObj::new(PathBuf::from(format!("{name}/demo.cpp"))));
        let mut file = file.lock().unwrap();
        let (logs, _) = run_clang_tidy(&mut file, &clang_params).unwrap();
        let (_, warning) = logs
            .iter()
            .find(|(level, _)| *level == log::Level::Warn)
            .unwrap();
        assert!(
            warning.contains(&format!("\n{name}/demo.hpp:1:10: error:")),
            "unexpected path: {warning}"
        );
    }
}

/// A diagnostic of `name` at `offset` that inserts each `(offset, text)` of `fixes`.
fn insert_diag(name: &str, message: &str, offset: usize, fixes: &[(usize, &str)]) -> String {
    let mut yml = format!(
        "  - DiagnosticName: {name}\n    DiagnosticMessage:\n      \
        Message: \"{message}\"\n      FilePath: 'demo.cpp'\n      \
        FileOffset: {offset}\n      Replacements:\n"
    );
    for (offset, text) in fixes {
        yml.push_str(&format!(
            "        - FilePath: 'demo.cpp'\n          Offset: {offset}\n          \
            Length: 0\n          ReplacementText: '{text}'\n"
        ));
    }
    yml
}

/// misc-const-correctness and readability-non-const-parameter both make what a
/// pointer parameter points to `const`, but only one of them is applied.
#[test]
fn pointee_made_const_once() {
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("demo.cpp");
    let content = b"int get(int *p);\nint get(int *p) {\n  return *p;\n}\n";
    // as exported by clang-tidy 23 (for `p` on line 2)
    let pointee = insert_diag(
        "misc-const-correctness",
        "pointee of variable 'p' of type 'int *' can be declared 'const'",
        25,
        &[(12, " const"), (29, " const")],
    );
    let parameter = insert_diag(
        "readability-non-const-parameter",
        "pointer parameter 'p' can be pointer to const",
        30,
        &[(8, "const "), (25, "const ")],
    );
    // the pointer itself can be `const` too (option WarnPointersAsValues)
    let pointer = insert_diag(
        "misc-const-correctness",
        "variable 'p' of type 'int *' can be declared 'const'",
        25,
        &[(30, "const ")],
    );
    let build_dir = tmp.path().to_string_lossy();
    let apply = |diagnostics: &[&String]| {
        let yml = format!(
            "---\nMainSourceFile: 'demo.cpp'\nDiagnostics:\n{}...\n",
            diagnostics
                .iter()
                .map(|diag| format!("{diag}    BuildDirectory: '{build_dir}'\n"))
                .collect::<String>()
        );
        let fixes: ExportedFixes = serde_saphyr::from_str(&yml).unwrap();
        let mut notes =
            ["misc-const-correctness", "readability-non-const-parameter"].map(|diagnostic| {
                TidyNotification {
                    line: 2,
                    diagnostic: diagnostic.to_string(),
                    ..dummy_note("demo.cpp", vec![])
                }
            });
        let mut logs = vec![];
        let mut paths = FixPaths::new(&target, tmp.path());
        let (patched, _) = apply_fixes(&fixes, &mut paths, content, &mut notes, &mut logs);
        (String::from_utf8(patched).unwrap(), logs, notes)
    };

    let (patched, logs, notes) = apply(&[&pointee, &parameter]);
    // the skipped diagnostic is still fixed on its line, by the other fix
    assert_eq!(notes[0].fixed_lines, vec![2]);
    assert_eq!(notes[1].fixed_lines, vec![1, 2]);
    assert_eq!(
        patched,
        "int get(const int *p);\nint get(const int *p) {\n  return *p;\n}\n"
    );
    assert_eq!(logs.len(), 1, "{logs:#?}");

    let (patched, logs, _) = apply(&[&pointee, &parameter, &pointer]);
    assert_eq!(
        patched,
        "int get(const int *p);\nint get(const int *const p) {\n  return *p;\n}\n"
    );
    assert_eq!(logs.len(), 1, "{logs:#?}");
    assert_eq!(logs[0].0, log::Level::Info);
    assert!(
        logs[0]
            .1
            .contains("readability-non-const-parameter also makes"),
        "{logs:#?}"
    );

    // without readability-non-const-parameter, misc-const-correctness is applied
    // (clang-tidy inserts its `const` right before the `*`)
    let (patched, logs, _) = apply(&[&pointee]);
    assert_eq!(
        patched,
        "int get(int  const*p);\nint get(int  const*p) {\n  return *p;\n}\n"
    );
    assert!(logs.is_empty(), "{logs:#?}");

    // if the fix of readability-non-const-parameter is not applied (a part of it is out
    // of bounds), the skipped diagnostic is not fixed either, whichever comes first
    let broken = insert_diag(
        "readability-non-const-parameter",
        "pointer parameter 'p' can be pointer to const",
        30,
        &[(8, "const "), (25, "const "), (999, "const ")],
    );
    for diagnostics in [[&pointee, &broken], [&broken, &pointee]] {
        let (patched, logs, notes) = apply(&diagnostics);
        assert_eq!(patched.as_bytes(), content);
        assert!(notes.iter().all(|n| n.fixed_lines.is_empty()), "{notes:#?}");
        assert_eq!(logs.len(), 2, "{logs:#?}");
    }

    // readability-non-const-parameter about another parameter does not matter
    let other = insert_diag(
        "readability-non-const-parameter",
        "pointer parameter 'q' can be pointer to const",
        30,
        &[(8, "const ")],
    );
    let (patched, logs, _) = apply(&[&pointee, &other]);
    assert_eq!(
        patched,
        "int get(const int  const*p);\nint get(int  const*p) {\n  return *p;\n}\n"
    );
    assert!(logs.is_empty(), "{logs:#?}");
}

/// The fixes of misc-const-correctness and readability-non-const-parameter for the
/// same parameter make it `const` only once, even if the pointer is a macro.
#[test]
fn tidy_fixes_add_const_once() {
    let tmp_workspace = tempfile::TempDir::with_prefix("cpp-linter-unit-tests_").unwrap();
    let source = "int get(int *p);\nint get(int *p) {\n  return *p;\n}\n\
        #define PTR *\nint deref(int PTR q) { return *q; }\n";
    fs::write(tmp_workspace.path().join("demo.cpp"), source).unwrap();
    let mut clang_params = make_clang_params(tmp_workspace.path(), Some(get_tidy_exe()));
    clang_params.tidy_checks =
        "-*,misc-const-correctness,readability-non-const-parameter".to_string();
    clang_params.gen_patch = true;
    let file = Mutex::new(FileObj::new(PathBuf::from("demo.cpp")));
    let mut file = file.lock().unwrap();
    run_clang_tidy(&mut file, &clang_params).unwrap();
    let patched = fs::read_to_string(file.patched_path.as_ref().unwrap()).unwrap();
    assert_eq!(
        patched,
        source
            .replace("(int *p)", "(const int *p)")
            .replace("(int PTR q)", "(const int PTR q)")
    );
    // the skipped diagnostic is still fixed (by the other fix), eg. for the PR review
    let notes = &file.tidy_advice.as_ref().unwrap().notes;
    assert!(
        notes.iter().all(|note| !note.fixed_lines.is_empty()),
        "{notes:#?}"
    );
}

/// The fixes of several checks are applied to the cached copy the way
/// `clang-tidy --fix` applies them to the file.
#[test]
fn fixes_match_clang_tidy_fix() {
    let cases = [
        // nested `if` statements get a closing brace each
        (
            "nested.c",
            "int f(int a, int b) {\n  int r = 0;\n  if (a)\n    if (b)\n      r = 1;\n  return r;\n}\n",
            "-*,readability-braces-around-statements",
        ),
        // removed initializers leave no separators behind
        (
            "init.cpp",
            "struct T {\n  T() : a(0), b(1), c(2) {}\n  int a;\n  int b;\n  int c;\n};\n",
            "-*,modernize-use-default-member-init",
        ),
        (
            "partial.cpp",
            "struct S {\n  S();\n};\nstruct T {\n  T(int v) : a(v), s() {}\n  int a;\n  S s;\n};\n",
            "-*,readability-redundant-member-init",
        ),
        (
            "ctor.cpp",
            "struct S {\n  S();\n};\nstruct T {\n  T() try : s() {} catch (...) {}\n  \
            T(int x) noexcept(noexcept(int{})) : s() {}\n  T(int x, int y = int{0}) : s() {}\n  \
            S s;\n};\n",
            "-*,readability-redundant-member-init",
        ),
        (
            "assert.cpp",
            "static_assert(sizeof(int) >= 4, \"\");\n",
            "-*,modernize-unary-static-assert",
        ),
        // fixes that insert text at the same offset keep clang-tidy's order
        (
            "order.cpp",
            "class C {\npublic:\n  int get_size();\nprivate:\n  int total = 0;\n};\n\
            int C::get_size() { return total; }\n",
            "-*,modernize-use-trailing-return-type,readability-make-member-function-const",
        ),
    ];
    let tidy = get_tidy_exe();
    for (name, source, checks) in cases {
        let tmp = tempfile::TempDir::with_prefix("cpp-linter-unit-tests_").unwrap();
        fs::write(tmp.path().join(name), source).unwrap();
        let mut clang_params = make_clang_params(tmp.path(), Some(tidy.clone()));
        clang_params.tidy_checks = checks.to_string();
        clang_params.extra_args = vec!["-std=c++17".to_string()];
        if name.ends_with(".c") {
            clang_params.extra_args.clear();
        }
        clang_params.gen_patch = true;
        let file = Mutex::new(FileObj::new(PathBuf::from(name)));
        let mut file = file.lock().unwrap();
        run_clang_tidy(&mut file, &clang_params).unwrap();
        let patched = fs::read_to_string(file.patched_path.as_ref().unwrap()).unwrap();
        // the worktree is untouched
        assert_eq!(fs::read_to_string(tmp.path().join(name)).unwrap(), source);

        // let clang-tidy fix a copy
        let fixed_dir = tmp.path().join("fixed");
        fs::create_dir(&fixed_dir).unwrap();
        fs::write(fixed_dir.join(name), source).unwrap();
        let mut cmd = std::process::Command::new(&tidy);
        cmd.current_dir(&fixed_dir)
            .args(["-checks", checks, "-fix"])
            .args(
                clang_params
                    .extra_args
                    .iter()
                    .map(|a| format!("--extra-arg={a}")),
            )
            .arg(name);
        let output = cmd.output().unwrap();
        let expected = fs::read_to_string(fixed_dir.join(name)).unwrap();
        assert_ne!(
            expected,
            source,
            "clang-tidy did not fix {name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(patched, expected, "{name}");
    }
}

/// Fixes that can't be applied are skipped, and the rest are kept.
#[test]
fn patch_content_skips_bad_fixes() {
    use super::{other_files::Replacement, patch_content};
    let fix = |offset, length, text: &str| Replacement {
        offset,
        length,
        text: text.to_string(),
    };
    let mut logs = vec![];
    let patched = patch_content(
        b"int a = 1;",
        &[
            fix(8, 1, "2"),
            fix(8, 1, "2"),
            fix(8, 2, "3;"),
            fix(9, 5, ""),
            fix(usize::MAX, 1, ""),
            fix(0, 0, "const "),
        ],
        Path::new("a.c"),
        &mut logs,
    );
    assert_eq!(patched, b"const int a = 2;");
    let messages = logs.iter().map(|(_, m)| m.as_str()).collect::<Vec<_>>();
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert!(messages[0].starts_with("Skipping a fix that overlaps another fix in a.c"));
    assert!(messages[1].starts_with("Skipping a fix that is out of bounds of a.c"));
    assert!(messages[2].starts_with("Skipping a fix that is out of bounds of a.c"));
}

/// A comment between two removed separators is removed with them,
/// and found in the original content.
#[test]
fn removed_comment_in_original_content() {
    use super::{RemovedSeparator, patch_content_traced};
    let content = "int v;\nT() : a(0) /**/ , b(1) {}\n";
    let delete = |at: &str| Replacement {
        offset: content.find(at).unwrap(),
        length: at.len(),
        text: String::new(),
    };
    let replacements = [
        Replacement {
            offset: 0,
            length: 3,
            text: "long".to_string(),
        },
        delete("a(0)"),
        delete("b(1)"),
    ];
    let (patched, removed) = patch_content_traced(
        content.as_bytes(),
        &replacements,
        Path::new("x"),
        &mut vec![],
    );
    assert_eq!(String::from_utf8(patched).unwrap(), "long v;\nT()   {}\n");
    let comment = content.find("/**/").unwrap();
    assert_eq!(
        removed,
        vec![
            RemovedSeparator {
                offset: content.find(" :").unwrap() + 1,
                with: (comment..comment + 4).collect(),
                next_to: vec![1, 2],
            },
            RemovedSeparator {
                offset: content.find(" ,").unwrap() + 1,
                with: vec![],
                next_to: vec![1],
            },
        ]
    );
}

/// The separators removed after the fixes are applied are found in the original content.
#[test]
fn removed_separators_in_original_content() {
    use super::{RemovedSeparator, patch_content_traced};
    let content = "int v;\nT() : s() {}\nU(), :x\n";
    let replacement = |at: &str, length: usize, text: &str| Replacement {
        offset: content.find(at).unwrap(),
        length,
        text: text.to_string(),
    };
    let replacements = [
        // shifts what follows
        replacement("int", 3, "long"),
        // deletes the only initializer, so the `:` before it is removed
        replacement("s()", 3, ""),
        // inserts text with separators of its own
        replacement(":x", 0, "f(, a)"),
    ];
    let mut logs = vec![];
    let (patched, removed) =
        patch_content_traced(content.as_bytes(), &replacements, Path::new("x"), &mut logs);
    assert_eq!(
        String::from_utf8(patched).unwrap(),
        "long v;\nT()   {}\nU(), f( a):x\n"
    );
    assert_eq!(
        removed,
        vec![
            RemovedSeparator {
                offset: content.find(" :").unwrap() + 1,
                with: vec![],
                next_to: vec![1],
            },
            RemovedSeparator {
                offset: content.find(":x").unwrap(),
                with: vec![],
                next_to: vec![2],
            },
        ]
    );
}

#[test]
fn parse_large_exported_fixes() {
    // more nodes than the YAML parser allows by default (250,000)
    let diagnostic = "  - DiagnosticName: readability-braces-around-statements
    DiagnosticMessage:
      Message: statement should be inside braces
      FilePath: ./onelua.c
      FileOffset: 6489
      Replacements: []
      Ranges:
        - FilePath: ./onelua.c
          FileOffset: 6489
          Length: 1
    Level: Warning
    BuildDirectory: /tmp
";
    let yml = format!("---\nDiagnostics:\n{}...\n", diagnostic.repeat(20_000));
    let fixes = parse_exported_fixes(Some(&yml), Path::new("onelua.c.fixes.yml")).unwrap();
    assert_eq!(fixes.diagnostics.len(), 20_000);
}
