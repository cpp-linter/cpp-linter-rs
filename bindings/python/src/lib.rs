use pyo3::{
    exceptions::{PyOSError, PySystemExit},
    prelude::*,
};
use tokio::runtime::Builder;

use ::cpp_linter::run::run_main;

/// The command line as python sees it (`sys.argv`), starting with the script's name.
///
/// `std::env::args()` is not used: an extension module may not see the process' args
/// (on musl, eg. Alpine, it is empty), and they start with the python interpreter.
fn python_argv(py: Python<'_>) -> PyResult<Vec<String>> {
    let mut argv: Vec<String> = py.import("sys")?.getattr("argv")?.extract()?;
    if argv.is_empty() {
        // An embedded interpreter can leave `sys.argv` empty.
        argv.push("cpp-linter".to_string());
    }
    Ok(argv)
}

/// Run [`run_main()`] with the given CLI args (starting with the program's name).
fn run(args: Vec<String>) -> anyhow::Result<()> {
    Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async { run_main(args).await })
}

/// A wrapper for the ``::cpp_linter::run::run_main()```
///
/// Errors are raised as an ``OSError``.
#[pyfunction]
#[pyo3(signature = (args = None))]
fn main(py: Python<'_>, args: Option<Vec<String>>) -> PyResult<()> {
    let args = match args {
        Some(args) => args,
        None => python_argv(py)?,
    };
    run(args).map_err(|e| PyOSError::new_err(e.to_string()))
}

/// The entrypoint of the ``cpp-linter`` command that the python package installs.
///
/// Like the ``cpp-linter`` executable, this prints an error on a line starting with ``Error:``
/// and exits with code 1, instead of showing a python traceback.
#[pyfunction]
fn cli(py: Python<'_>) -> PyResult<()> {
    run(python_argv(py)?).map_err(|e| {
        eprintln!("Error: {e:?}");
        PySystemExit::new_err(1)
    })
}

/// The python binding for the cpp_linter package. It only exposes a ``main()`` function
/// (and the ``cli()`` function used as the entrypoint script).
#[pymodule(gil_used = false)]
fn cpp_linter(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(main, m)?)?;
    m.add_function(wrap_pyfunction!(cli, m)?)?;
    Ok(())
}
