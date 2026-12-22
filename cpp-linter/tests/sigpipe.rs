#![cfg(all(unix, feature = "bin"))]
//! A broken pipe must reach the writer without terminating the whole CLI.

use std::{io::pipe, process::Command};

#[test]
fn closed_version_pipe_exits_cleanly() {
    let (reader, writer) = pipe().unwrap();
    drop(reader);
    let output = Command::new(env!("CARGO_BIN_EXE_cpp-linter"))
        .arg("--version")
        .stdout(writer)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}
