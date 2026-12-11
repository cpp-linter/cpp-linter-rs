#![cfg(not(test))]
/// This crate is the binary executable's entrypoint.
use std::env;

use ::cpp_linter::run::run_main;
use anyhow::Result;
#[cfg(unix)]
use clang_tools_manager::logger::reset_sigpipe;

/// This function simply forwards CLI args to [`run_main()`].
pub fn main() -> Result<()> {
    // before the async runtime starts its threads
    #[cfg(unix)]
    reset_sigpipe();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run_main(env::args().collect::<Vec<String>>()))
}
