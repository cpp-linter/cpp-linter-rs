#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    str::FromStr,
    sync::{Mutex, PoisonError},
    time::{Duration, SystemTime},
};

use clang_tools_manager::RequestedVersion;

use super::{
    CompilationUnit, Header, SideInput, TidyCache, TidyRun, db_side_inputs, header_line, remember,
    response_inputs, side_input_files, split_command, strip_header_list,
};
use crate::{
    clang_tools::{ClangTool, clang_tidy::run_clang_tidy},
    cli::ClangParams,
    common_fs::FileObj,
};

fn tidy_exe() -> PathBuf {
    ClangTool::ClangTidy
        .get_exe_path(
            &RequestedVersion::from_str(&std::env::var("CLANG_VERSION").unwrap_or_default())
                .unwrap(),
        )
        .unwrap()
}

fn make_params(repo_root: &Path) -> ClangParams {
    ClangParams {
        tidy_checks: "-*,readability-braces-around-statements".to_string(),
        clang_tidy_command: Some(tidy_exe()),
        repo_root: repo_root.to_path_buf(),
        gen_patch: true,
        ..Default::default()
    }
}

/// Run clang-tidy on demo/demo.cpp; returns the logs, the notes and the patched file.
fn run(params: &ClangParams) -> (String, String, Vec<u8>) {
    let file = Mutex::new(FileObj::new(PathBuf::from("demo/demo.cpp")));
    let mut file = file.lock().unwrap();
    let (logs, _) = run_clang_tidy(&mut file, params).unwrap();
    let logs = logs
        .into_iter()
        .map(|(_, msg)| msg)
        .collect::<Vec<_>>()
        .join("\n");
    let notes = format!("{:?}", file.tidy_advice.as_ref().unwrap().notes);
    let patched = fs::read(file.patched_path.as_ref().unwrap()).unwrap();
    (logs, notes, patched)
}

/// A start time after every file was written.
fn later() -> SystemTime {
    SystemTime::now() + Duration::from_secs(3600)
}

fn cache_for(params: &ClangParams, content: &[u8]) -> Option<TidyCache> {
    let file = FileObj::new(PathBuf::from("demo/demo.cpp"));
    let cmd = Command::new(params.clang_tidy_command.as_ref().unwrap());
    TidyCache::new(&file, params, &cmd, content)
}

#[test]
fn results_reused_until_something_changes() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let params = make_params(tmp.path());

    let (logs, notes, patched) = run(&params);
    assert!(logs.contains("Running \""));
    assert!(logs.contains(super::LIST_HEADERS_ARG));
    assert!(notes.contains("readability-braces-around-statements"));
    // the list of headers is not shown as clang-tidy's summary
    assert!(!logs.contains("demo.hpp\n"));

    // nothing changed
    let (logs, cached_notes, cached_patch) = run(&params);
    assert!(logs.contains("Using cached clang-tidy results for demo/demo.cpp"));
    assert!(!logs.contains("Running \""), "{logs}");
    assert_eq!(cached_notes, notes);
    assert_eq!(cached_patch, patched);

    // a header changed
    let header = tmp.path().join("demo/demo.hpp");
    let mut content = fs::read_to_string(&header).unwrap();
    content.push_str("\n// changed\n");
    fs::write(&header, content).unwrap();
    let (logs, ..) = run(&params);
    assert!(logs.contains("Running \""));
    let (logs, ..) = run(&params);
    assert!(logs.contains("Using cached"));

    // a config file changed
    fs::write(tmp.path().join(".clang-tidy"), "Checks: '-*'\n").unwrap();
    let (logs, ..) = run(&params);
    assert!(logs.contains("Running \""));

    // the arguments changed
    let params = ClangParams {
        tidy_checks: "-*,readability-*".to_string(),
        ..params
    };
    let (logs, ..) = run(&params);
    assert!(logs.contains("Running \""));
    let (logs, ..) = run(&params);
    assert!(logs.contains("Using cached"));
}

#[test]
fn missing_header_not_cached() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let params = make_params(tmp.path());
    fs::write(
        tmp.path().join("demo/demo.cpp"),
        "#include \"generated.h\"\nint main() { for (;;) break; }\n",
    )
    .unwrap();
    let (logs, notes, _) = run(&params);
    assert!(notes.contains("clang-diagnostic-error"), "{notes}");
    let (logs2, ..) = run(&params);
    assert!(logs2.contains("Running \""), "{logs}\n{logs2}");
    // the header is generated: the results change
    fs::write(tmp.path().join("demo/generated.h"), "#pragma once\n").unwrap();
    let (_, notes, _) = run(&params);
    assert!(!notes.contains("clang-diagnostic-error"), "{notes}");
    assert!(notes.contains("readability-braces-around-statements"));
}

#[test]
fn header_changed_while_running() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let params = make_params(tmp.path());
    let header = tmp.path().join("demo/demo.hpp");
    let cache = cache_for(&params, b"content").unwrap();
    let started = SystemTime::now();
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&header, "// edited\n").unwrap();
    let stderr = format!(". {}\n", header.display());
    let err = cache
        .store(&TidyRun::default(), &stderr, started)
        .unwrap_err();
    assert!(err.contains("changed while clang-tidy ran"), "{err}");
    cache.store(&TidyRun::default(), &stderr, later()).unwrap();
    assert!(cache.load().is_some());
}

#[test]
fn config_of_header_folder() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let params = make_params(tmp.path());
    let inc = std::path::absolute(tmp.path()).unwrap().join("inc");
    fs::create_dir(&inc).unwrap();
    fs::write(inc.join("h.hpp"), "#pragma once\n").unwrap();
    let cache = cache_for(&params, b"content").unwrap();
    let stderr = format!(". {}\n", inc.join("h.hpp").display());
    cache.store(&TidyRun::default(), &stderr, later()).unwrap();
    assert!(cache.load().is_some());
    // a new config file for the header's folder
    fs::write(inc.join(".clang-tidy"), "Checks: '-*'\n").unwrap();
    assert!(cache.load().is_none());
    cache.store(&TidyRun::default(), &stderr, later()).unwrap();
    assert!(cache.load().is_some());
    // the config file changed
    fs::write(inc.join(".clang-tidy"), "Checks: '*'\n").unwrap();
    assert!(cache.load().is_none());
}

#[cfg(unix)]
#[test]
fn dot_dot_after_symlink() {
    // like `/../lib/gcc/x86_64-linux-gnu/13/../../../../include/c++/13/vector`
    // where `/lib` links to `/usr/lib`
    let tmp = crate::test_common::setup_tmp_workspace();
    let root = std::path::absolute(tmp.path()).unwrap();
    fs::create_dir_all(root.join("usr/lib/gcc/13")).unwrap();
    fs::create_dir_all(root.join("usr/include")).unwrap();
    fs::write(root.join("usr/include/vector"), "").unwrap();
    std::os::unix::fs::symlink(root.join("usr/lib"), root.join("lib")).unwrap();
    let cache = cache_for(&make_params(tmp.path()), b"content").unwrap();
    let listed = root.join("lib/gcc/13/../../../include/vector");
    assert_eq!(
        cache.resolve(&listed.to_string_lossy()),
        vec![listed.clone()]
    );
}

#[test]
fn invalid_entries_are_not_used() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let params = make_params(tmp.path());
    let header = tmp.path().join("demo/demo.hpp");
    let cache = cache_for(&params, b"content").unwrap();
    let tidy_run = TidyRun {
        stdout: b"out".to_vec(),
        stderr: String::from("summary\n"),
        success: true,
        fixes: None,
    };

    // nothing stored yet
    assert_eq!(cache.load(), None);
    // a corrupt entry
    fs::create_dir_all(cache.path.parent().unwrap()).unwrap();
    fs::write(&cache.path, "{").unwrap();
    assert_eq!(cache.load(), None);

    let stderr = format!(". {}\n.. ./demo/demo.hpp\nsummary\n", header.display());
    cache.store(&tidy_run, &stderr, later()).unwrap();
    assert_eq!(cache.load(), Some(tidy_run.clone()));
    let json = fs::read_to_string(&cache.path).unwrap();
    // the same header listed twice (absolute and relative) is stored once
    assert_eq!(json.matches("demo.hpp").count(), 1);

    // another key
    let other = cache_for(&params, b"other content").unwrap();
    assert_eq!(other.path, cache.path);
    assert_eq!(other.load(), None);

    // a header changed or is gone
    fs::write(&header, "changed").unwrap();
    assert_eq!(cache.load(), None);
    fs::remove_file(&header).unwrap();
    assert_eq!(cache.load(), None);
}

#[test]
fn some_results_are_not_stored() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let params = make_params(tmp.path());
    let cache = cache_for(&params, b"content").unwrap();
    let mut tidy_run = TidyRun {
        stdout: vec![0xff],
        ..Default::default()
    };
    assert!(
        cache
            .store(&tidy_run, "", later())
            .unwrap_err()
            .contains("UTF-8")
    );
    tidy_run.stdout.clear();
    let err = cache
        .store(&tidy_run, ". missing.h\n", later())
        .unwrap_err();
    assert!(err.contains("missing.h"));
    assert!(!cache.path.exists());
    // the entry can't replace a folder
    fs::create_dir_all(cache.path.join("sub")).unwrap();
    assert!(cache.store(&tidy_run, "", later()).is_err());
    assert_eq!(
        fs::read_dir(cache.path.parent().unwrap()).unwrap().count(),
        1
    );
    // the cache folder can't be made
    fs::remove_dir_all(tmp.path().join(ClangParams::CACHE_DIR)).unwrap();
    fs::write(tmp.path().join(ClangParams::CACHE_DIR), "").unwrap();
    assert!(cache.store(&tidy_run, "", later()).is_err());
}

#[test]
fn results_used_even_if_not_stored() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let params = make_params(tmp.path());
    // a file where the cache folder should be
    let tidy_dir = tmp
        .path()
        .join(ClangParams::CACHE_DIR)
        .join(super::TIDY_DIR);
    fs::create_dir_all(tidy_dir.parent().unwrap()).unwrap();
    fs::write(&tidy_dir, "").unwrap();
    let (logs, notes, _) = run(&params);
    assert!(logs.contains("Did not cache the clang-tidy results for demo/demo.cpp"));
    assert!(notes.contains("readability-braces-around-statements"));
}

#[test]
fn relative_headers_from_build_dir() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let root = std::path::absolute(tmp.path()).unwrap();
    let build = root.join("build");
    fs::create_dir(&build).unwrap();
    let params = ClangParams {
        database_json: Some(vec![
            CompilationUnit {
                directory: build.to_string_lossy().to_string(),
                file: String::from("../demo/demo.cpp"),
            },
            CompilationUnit {
                directory: build.to_string_lossy().to_string(),
                file: String::from("../demo/other.cpp"),
            },
        ]),
        ..make_params(tmp.path())
    };
    let cache = cache_for(&params, b"").unwrap();
    assert_eq!(cache.bases, vec![build.clone(), root.clone()]);
    // a file that is not in the database (eg. a header) borrows a unit's command
    let header = FileObj::new(PathBuf::from("demo/demo.hpp"));
    let cmd = Command::new(params.clang_tidy_command.as_ref().unwrap());
    let cache = TidyCache::new(&header, &params, &cmd, b"").unwrap();
    assert_eq!(cache.bases, vec![build.clone(), root.clone()]);
    // unless the units use different folders
    let mut two_dirs = params.clone();
    two_dirs.database_json.as_mut().unwrap()[1].directory = root.to_string_lossy().to_string();
    let cache = TidyCache::new(&header, &two_dirs, &cmd, b"").unwrap();
    assert_eq!(cache.bases, vec![root.clone()]);
    let cache = cache_for(&params, b"").unwrap();
    assert_eq!(
        cache.resolve("../demo/demo.hpp"),
        vec![build.join("../demo/demo.hpp")]
    );
    assert_eq!(
        cache.resolve("demo/demo.hpp"),
        vec![root.join("demo/demo.hpp")]
    );
    assert!(cache.resolve("missing.hpp").is_empty());
    // every folder's copy may be read
    fs::write(build.join("config.h"), "").unwrap();
    fs::write(root.join("config.h"), "").unwrap();
    assert_eq!(
        cache.resolve("./config.h"),
        vec![build.join("config.h"), root.join("config.h")]
    );
}

#[test]
fn file_changed_while_running() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let params = make_params(tmp.path());
    let cache = cache_for(&params, b"content").unwrap();
    let started = SystemTime::now();
    std::thread::sleep(Duration::from_millis(20));
    fs::write(tmp.path().join("demo/demo.cpp"), "// edited\n").unwrap();
    let err = cache.store(&TidyRun::default(), "", started).unwrap_err();
    assert!(err.contains("the file changed"), "{err}");
}

#[test]
fn file_changed_while_running_in_key() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let params = make_params(tmp.path());
    let config = tmp.path().join(".clang-tidy");
    fs::write(&config, "Checks: '-*'\n").unwrap();
    let cache = cache_for(&params, b"content").unwrap();
    let started = SystemTime::now();
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&config, "Checks: '*'\n").unwrap();
    let err = cache.store(&TidyRun::default(), "", started).unwrap_err();
    assert!(err.contains(".clang-tidy changed"), "{err}");
}

#[test]
fn forced_includes_and_response_files_in_key() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let root = std::path::absolute(tmp.path()).unwrap();
    let build = root.join("build");
    fs::create_dir(&build).unwrap();
    fs::write(build.join("forced.h"), "#define A 0\n").unwrap();
    fs::write(build.join("forced.h.pch"), "").unwrap();
    fs::write(build.join("flags.rsp"), "-DX @more.rsp").unwrap();
    fs::write(
        build.join("more.rsp"),
        "-include-pch forced.h.pch -include forced.h",
    )
    .unwrap();
    let db = build.join("compile_commands.json");
    let entry = |command: &str| {
        serde_json::json!([{
            "directory": build.to_string_lossy(),
            "command": command,
            "file": "../demo/demo.cpp",
        }])
        .to_string()
    };
    fs::write(&db, entry("clang++ @flags.rsp -c ../demo/demo.cpp")).unwrap();
    let params = ClangParams {
        database: Some(build.clone()),
        ..make_params(tmp.path())
    };
    let key = cache_for(&params, b"").unwrap().key;
    // a forced include changed (found through nested response files)
    fs::write(build.join("forced.h"), "#define A 1\n").unwrap();
    let key2 = cache_for(&params, b"").unwrap().key;
    assert_ne!(key2, key);
    // the precompiled header changed
    fs::write(build.join("forced.h.pch"), "1").unwrap();
    let key3 = cache_for(&params, b"").unwrap().key;
    assert_ne!(key3, key2);
    // a response file changed
    fs::write(
        build.join("more.rsp"),
        "-include-pch forced.h.pch -include forced.h -DY",
    )
    .unwrap();
    assert_ne!(cache_for(&params, b"").unwrap().key, key3);
    // a forced include without a precompiled header: its includes are unknown
    fs::write(build.join("more.rsp"), "-include forced.h").unwrap();
    assert!(cache_for(&params, b"").is_none());

    // a precompiled header that can't be found without the include path
    fs::write(
        &db,
        entry("clang++ -include-pch not-here.pch -c ../demo/demo.cpp"),
    )
    .unwrap();
    assert!(cache_for(&params, b"").is_none());

    // `arguments` instead of `command`, and the other spellings
    for args in [
        vec!["--include=forced.h", "-include-pch", "forced.h.pch"],
        vec!["-includeforced.h", "--include-pch=forced.h.pch"],
        vec!["-imacros=forced.h", "-include-pch../build/forced.h.pch"],
        // CMake's precompiled headers
        vec![
            "-Xclang",
            "-include-pch",
            "-Xclang",
            "forced.h.pch",
            "-Xclang",
            "-include",
            "-Xclang",
            "forced.h",
        ],
    ] {
        let arg = args.join(" ");
        let mut arguments = vec!["clang++"];
        arguments.extend(args.iter());
        arguments.extend(["-c", "../demo/demo.cpp"]);
        let json = serde_json::json!([{
            "directory": build.to_string_lossy(),
            "arguments": arguments,
            "file": "../demo/demo.cpp",
        }]);
        fs::write(&db, json.to_string()).unwrap();
        let key = cache_for(&params, b"").unwrap().key;
        fs::write(build.join("forced.h"), format!("// {arg}\n")).unwrap();
        assert_ne!(cache_for(&params, b"").unwrap().key, key, "{arg}");
    }
    // forced includes without a precompiled header: their includes are unknown
    for args in [
        vec!["-imacros", "forced.h"],
        vec!["-Xclang", "-include", "-Xclang", "forced.h"],
    ] {
        let mut arguments = vec!["clang++"];
        arguments.extend(args.iter());
        arguments.extend(["-c", "../demo/demo.cpp"]);
        let json = serde_json::json!([{
            "directory": build.to_string_lossy(),
            "arguments": arguments,
            "file": "../demo/demo.cpp",
        }]);
        fs::write(&db, json.to_string()).unwrap();
        assert!(cache_for(&params, b"").is_none(), "{}", args.join(" "));
    }

    // only the commands for the checked file count, if it has any
    let json = serde_json::json!([
        {
            "directory": build.to_string_lossy(),
            "command": "clang++ -include forced.h -c other.cpp",
            "file": "other.cpp",
        },
        {
            "directory": build.to_string_lossy(),
            "command": "clang++ @flags.rsp -c ../demo/demo.cpp",
            "file": "../demo/demo.cpp",
        },
    ]);
    fs::write(&db, json.to_string()).unwrap();
    fs::write(build.join("more.rsp"), "-DZ").unwrap();
    assert!(cache_for(&params, b"").is_some());
    let json = serde_json::json!([{
        "directory": build.to_string_lossy(),
        "command": "clang++ -include forced.h -c other.cpp",
        "file": "other.cpp",
    }]);
    fs::write(&db, json.to_string()).unwrap();
    assert!(cache_for(&params, b"").is_none());

    // compile_flags.txt and extra arguments
    let params = ClangParams {
        database: None,
        extra_args: vec![String::from("-include"), String::from("forced.h")],
        ..params
    };
    fs::remove_file(&db).unwrap();
    fs::write(root.join("forced.h"), "").unwrap();
    fs::write(
        root.join("demo/compile_flags.txt"),
        "-include-pch\n../pch\n",
    )
    .unwrap();
    // a forced include without a precompiled header in the same arguments
    fs::write(root.join("pch"), "").unwrap();
    assert!(cache_for(&params, b"").is_none());
    let params = ClangParams {
        extra_args: vec![String::from("-include-pch"), String::from("pch")],
        ..params
    };
    let key = cache_for(&params, b"").unwrap().key;
    fs::write(root.join("pch"), "// changed\n").unwrap();
    assert_ne!(cache_for(&params, b"").unwrap().key, key);
    fs::remove_file(root.join("pch")).unwrap();
    assert!(cache_for(&params, b"").is_none());
}

#[test]
fn split_commands() {
    let expected: &[&str] = if cfg!(windows) {
        &["cc", "-DA=b c", "d e", "f\\", "g", "@x.rsp"]
    } else {
        &["cc", "-DA=b c", "d e", "f g", "@x.rsp"]
    };
    assert_eq!(
        split_command(r#"cc -DA="b c" 'd e' f\ g  @x.rsp"#),
        expected
    );
    assert_eq!(split_command(r#"a "q\"q""#), ["a", r#"q"q"#]);
    // a backslash at the end
    let expected: &[&str] = if cfg!(windows) { &["a\\"] } else { &["a"] };
    assert_eq!(split_command("a\\"), expected);
    if cfg!(windows) {
        assert_eq!(
            split_command(r"-include C:\x\f.h"),
            ["-include", r"C:\x\f.h"]
        );
    }
    assert!(split_command("  ").is_empty());
}

#[test]
fn compile_database_in_key() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let build = tmp.path().join("build");
    fs::create_dir(&build).unwrap();
    let db = build.join("compile_commands.json");
    fs::write(&db, "[]").unwrap();
    let params = ClangParams {
        database: Some(build.clone()),
        ..make_params(tmp.path())
    };
    let key = cache_for(&params, b"").unwrap().key;
    fs::write(&db, "[ ]").unwrap();
    assert_ne!(cache_for(&params, b"").unwrap().key, key);

    // the database file itself
    let params = ClangParams {
        database: Some(db.clone()),
        ..params
    };
    assert!(cache_for(&params, b"").is_some());

    // found in a parent folder of the checked file
    let params = ClangParams {
        database: None,
        ..params
    };
    let key = cache_for(&params, b"").unwrap().key;
    fs::write(tmp.path().join("compile_flags.txt"), "-Wall").unwrap();
    assert_ne!(cache_for(&params, b"").unwrap().key, key);
}

#[test]
fn msvc_driver_not_cached() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let params = ClangParams {
        extra_args: vec![String::from("--driver-mode=cl")],
        ..make_params(tmp.path())
    };
    assert!(cache_for(&params, b"").is_none());

    let build = tmp.path().join("build");
    fs::create_dir(&build).unwrap();
    fs::write(
        build.join("compile_commands.json"),
        r#"[{"directory": ".", "command": "C:/LLVM/bin/clang-cl.exe /c demo.cpp", "file": "demo.cpp"}]"#,
    )
    .unwrap();
    let params = ClangParams {
        extra_args: vec![],
        database: Some(build),
        ..params
    };
    assert!(cache_for(&params, b"").is_none());
    // the answer is reused
    assert!(cache_for(&params, b"").is_none());
}

#[test]
fn unknown_tool_version_not_cached() {
    let tmp = crate::test_common::setup_tmp_workspace();
    let params = ClangParams {
        clang_tidy_command: Some(tmp.path().join("not-a-clang-tidy")),
        ..make_params(tmp.path())
    };
    assert!(cache_for(&params, b"").is_none());
    // the answer is reused
    assert!(cache_for(&params, b"").is_none());
}

#[test]
fn header_list_lines() {
    assert_eq!(
        header_line(". /usr/include/stdio.h\n"),
        Some("/usr/include/stdio.h")
    );
    assert_eq!(header_line("... a b.h\r\n"), Some("a b.h"));
    assert_eq!(header_line("1 warning generated."), None);
    assert_eq!(header_line(".hidden"), None);
    assert_eq!(header_line(". "), None);
    assert_eq!(
        strip_header_list(". a.h\n.. b.h\n1 warning generated.\n"),
        "1 warning generated.\n"
    );
}

#[test]
fn side_inputs_of_database() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let db = dir.join("compile_commands.json");
    let unit = |file: &str| {
        serde_json::json!({
            "directory": dir.to_string_lossy(),
            "command": "cc @common.rsp -c x.cpp",
            "file": file,
        })
    };
    fs::write(
        &db,
        serde_json::json!([unit("a.cpp"), unit("b.cpp")]).to_string(),
    )
    .unwrap();
    // a file without a command borrows every command; a side input shared by them is
    // listed once
    assert_eq!(
        db_side_inputs(&db, "1", &dir.join("c.cpp")),
        [SideInput::Response(
            dir.join("common.rsp"),
            dir.to_path_buf()
        )]
    );
    // a database that is not valid JSON has no commands
    fs::write(&db, "not json").unwrap();
    assert!(db_side_inputs(&db, "2", &dir.join("a.cpp")).is_empty());
}

#[test]
fn nested_response_files() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    // a response file that does not exist has no side inputs
    let missing = dir.join("missing.rsp");
    assert!(response_inputs(&missing, dir).is_empty());
    let mut files = vec![];
    let inputs = [SideInput::Response(missing.clone(), dir.to_path_buf())];
    assert!(side_input_files(&inputs, 0, &mut files).is_some());
    assert_eq!(files, [missing]);
    // nesting stops at a depth of 8, even if a response file names itself
    let looped = dir.join("loop.rsp");
    fs::write(&looped, "@loop.rsp").unwrap();
    let mut files = vec![];
    let inputs = [SideInput::Response(looped.clone(), dir.to_path_buf())];
    assert!(side_input_files(&inputs, 0, &mut files).is_some());
    assert_eq!(files, vec![looped; 9]);
}

#[test]
fn cache_without_folders() {
    let cache = TidyCache {
        path: PathBuf::new(),
        key: String::new(),
        bases: vec![],
        target: PathBuf::from("not-here.cpp"),
        inputs: vec![],
    };
    // no folder to look for the configs of headers in
    let header = Header {
        path: PathBuf::from("a.h"),
        hash: String::new(),
    };
    assert!(cache.header_configs(&[header]).is_empty());
    // no folder to store the entry in
    assert_eq!(
        cache.store(&TidyRun::default(), "", later()),
        Err(String::from("unknown cache folder"))
    );
}

#[test]
fn poisoned_memo_left_alone() {
    let memo = Mutex::new(HashMap::new());
    remember(&memo, 1, "a");
    let poison = std::panic::catch_unwind(|| {
        let _memo = memo.lock().unwrap();
        panic!("poison the lock");
    });
    assert!(poison.is_err() && memo.is_poisoned());
    remember(&memo, 2, "b");
    let memo = memo.into_inner().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(memo, HashMap::from([(1, "a")]));
}
