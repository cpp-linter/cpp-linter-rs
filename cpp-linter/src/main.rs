#![cfg(not(test))]
/// This crate is the binary executable's entrypoint.
use std::env;

use ::cpp_linter::run::run_main;
use anyhow::Result;

/// This function simply forwards CLI args to [`run_main()`].
pub fn main() -> Result<()> {
    // Keep Rust's SIGPIPE handling so a stale HTTP connection cannot kill the process.
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run_main(env::args().collect::<Vec<String>>()))
}
