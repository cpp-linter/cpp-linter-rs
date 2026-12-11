#![cfg(feature = "bin")]
//! `--fix` applies the fixes to the files: the same fixes that `--gen-patch` writes to a patch.

use std::{env, fs, path::Path, process::Command};

use tempfile::TempDir;

fn demo_dir() -> TempDir {
    let tmp = TempDir::with_prefix("cpp-linter-test").unwrap();
    for name in ["demo.cpp", "demo.hpp"] {
        fs::copy(format!("tests/demo/{name}"), tmp.path().join(name)).unwrap();
    }
    tmp
}

/// Run cpp-linter in `dir` on `demo.cpp` in a local run, and return its stderr.
fn run(dir: &Path, option: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_cpp-linter"))
        .current_dir(dir)
        // a local run, not a CI run
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITEA_ACTIONS")
        .env_remove("FORGEJO_ACTIONS")
        .env_remove("GITLAB_CI")
        // checks fail in the demo, so don't exit with an error
        .env_remove("CPP_LINTER_STRICT_EXIT")
        .env_remove("PRE_COMMIT")
        .args([
            format!("-V={}", env::var("CLANG_VERSION").unwrap_or_default()),
            "--lines-changed-only=false".to_string(),
            "--files-changed-only=false".to_string(),
            "--repo-root=.".to_string(),
            "--style=llvm".to_string(),
            "--tidy-checks=-*,readability-braces-around-statements".to_string(),
            option.to_string(),
            "demo.cpp".to_string(),
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    format!("{stdout}{stderr}")
}

#[test]
fn fix_matches_patch() {
    let original = fs::read("tests/demo/demo.cpp").unwrap();

    // the patch, applied with git
    let with_patch = demo_dir();
    run(with_patch.path(), "--gen-patch-path=fixes.patch");
    let applied = Command::new("git")
        .current_dir(with_patch.path())
        // keep the line endings of the patch (Git for Windows may convert them to CRLF)
        .args(["-c", "core.autocrlf=false", "apply", "fixes.patch"])
        .output()
        .unwrap();
    assert!(applied.status.success(), "{applied:?}");
    let expected = |name: &str| fs::read(with_patch.path().join(name)).unwrap();
    assert_ne!(expected("demo.cpp"), original);

    // --fix changes the files the same way, and writes no patch
    let fixed = demo_dir();
    let log = run(fixed.path(), "--fix");
    for name in ["demo.cpp", "demo.hpp"] {
        assert_eq!(
            fs::read(fixed.path().join(name)).unwrap(),
            expected(name),
            "{name}"
        );
    }
    assert!(
        log.contains("Applied fixes to 2 file(s):\n[ INFO]:   ./demo.cpp\n[ INFO]:   ./demo.hpp\n"),
        "{log}"
    );
    assert!(!log.contains("Generated patch content:"), "{log}");
    assert!(
        !fixed
            .path()
            .join(".cpp-linter-cache/auto-fix.patch")
            .exists()
    );

    // nothing is left to fix
    let log = run(fixed.path(), "--fix");
    assert!(log.contains("No fixes to apply."), "{log}");

    // --fix=false changes nothing
    let unchanged = demo_dir();
    let log = run(unchanged.path(), "--fix=false");
    assert_eq!(
        fs::read(unchanged.path().join("demo.cpp")).unwrap(),
        original
    );
    assert!(!log.contains("Applying fixes"), "{log}");
}
