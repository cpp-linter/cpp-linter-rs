#![cfg(feature = "bin")]
//! A module to initialize and customize the logger object used in (most) stdout.

use std::{
    env,
    io::{Write, stderr, stdout},
    sync::atomic::Ordering,
};

use clap::builder::{
    Styles,
    styling::{AnsiColor, Color, Style},
};
use colored::{Colorize, control::set_override};
use log::{Level, LevelFilter, Log, Metadata, Record};

/// A color scheme to use for CLI `--help` output.
pub const CLI_HELP_STYLE: Styles = Styles::styled()
    .usage(Style::new().fg_color(Some(Color::Ansi(AnsiColor::BrightBlue))))
    .header(
        Style::new()
            .fg_color(Some(Color::Ansi(AnsiColor::BrightBlue)))
            .underline(),
    )
    .placeholder(Style::new().fg_color(Some(Color::Ansi(AnsiColor::Yellow))))
    .literal(Style::new().fg_color(Some(Color::Ansi(AnsiColor::BrightGreen))))
    .context_value(Style::new().fg_color(Some(Color::Ansi(AnsiColor::Cyan))))
    .invalid(Style::new().fg_color(Some(Color::Ansi(AnsiColor::BrightRed))));

use crate::LOG_TO_STDERR;

#[derive(Default)]
struct SimpleLogger;

/// Write all log messages (including log grouping commands) and
/// progress bars (see [`ProgressBar`](crate::ProgressBar)) to stderr instead of stdout.
///
/// This is meant for local (non-CI) use, when stdout is kept for output
/// that other programs read, such as a SARIF log.
/// In CI, logs stay on stdout so that log grouping commands and log messages
/// are shown in order.
pub fn set_log_to_stderr(enabled: bool) {
    LOG_TO_STDERR.store(enabled, Ordering::Relaxed);
}

/// Are log messages written to stderr instead of stdout?
///
/// See [`set_log_to_stderr()`].
pub fn is_log_to_stderr() -> bool {
    LOG_TO_STDERR.load(Ordering::Relaxed)
}

/// Let a closed stdout end the program quietly, like most command line tools do.
///
/// Rust ignores `SIGPIPE`, so writing to a pipe whose reader has exited
/// (eg. `cpp-linter | head -1`) fails, and `println!` panics.
/// This restores the default action, so the process just ends.
/// Only call it from a program's `main()`: the Python and Node.js bindings run in
/// the interpreter's process, which keeps its own signal handling.
/// It does nothing on Windows, which has no `SIGPIPE`.
pub fn reset_sigpipe() {
    #[cfg(unix)]
    // SAFETY: called once at the start of `main()`, before the async runtime starts its threads.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

impl SimpleLogger {
    /// Write one log record to `out`.
    ///
    /// A failed write is ignored: a logger has nowhere to report it, and the
    /// output may be gone on purpose (eg. `cpp-linter | head` closes the pipe early).
    fn write_record(&self, out: &mut impl Write, record: &Record) {
        if record.target() == "CI_LOG_GROUPING" {
            // this log is meant to manipulate a CI workflow's log grouping
            let _ = writeln!(out, "{}", record.args()).and_then(|()| out.flush());
        } else if self.enabled(record.metadata()) {
            let written = match record.module_path() {
                Some(module)
                    if !(module.starts_with("cpp_linter") || module.starts_with("clang_tools")) =>
                {
                    writeln!(
                        out,
                        "[{}]{{{}:{}}}: {}",
                        Self::level_color(&record.level()),
                        module,
                        record.line().unwrap_or_default(),
                        record.args()
                    )
                }
                _ => writeln!(
                    out,
                    "[{}]: {}",
                    Self::level_color(&record.level()),
                    record.args()
                ),
            };
            let _ = written.and_then(|()| out.flush());
        }
    }

    fn level_color(level: &Level) -> String {
        let name = format!("{:>5}", level.as_str().to_uppercase());
        match level {
            Level::Error => name.red().bold().to_string(),
            Level::Warn => name.yellow().bold().to_string(),
            Level::Info => name.green().bold().to_string(),
            Level::Debug => name.blue().bold().to_string(),
            Level::Trace => name.magenta().bold().to_string(),
        }
    }
}

impl Log for SimpleLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record) {
        if is_log_to_stderr() {
            self.write_record(&mut stderr().lock(), record);
        } else {
            self.write_record(&mut stdout().lock(), record);
        }
    }

    fn flush(&self) {}
}

/// A function to initialize the private `LOGGER`.
///
/// The logging level defaults to [`LevelFilter::Info`].
/// This logs a debug message about [`SetLoggerError`](struct@log::SetLoggerError)
/// if the `LOGGER` is already initialized.
pub fn try_init_logger() {
    let logger: SimpleLogger = SimpleLogger;
    if matches!(
        env::var("CPP_LINTER_COLOR").as_deref(),
        Ok("on" | "1" | "true")
    ) {
        set_override(true);
    }
    if let Err(e) =
        log::set_boxed_logger(Box::new(logger)).map(|()| log::set_max_level(LevelFilter::Info))
    {
        // logger singleton already instantiated.
        // we'll just use whatever the current config is.
        log::debug!("{e:?}");
    }
}

#[cfg(test)]
mod test {
    use std::env;

    use log::{Level, Log, Record};

    use super::{SimpleLogger, try_init_logger};

    #[test]
    fn trace_log() {
        unsafe {
            env::set_var("CPP_LINTER_COLOR", "true");
        }
        try_init_logger();
        log::set_max_level(log::LevelFilter::Trace);
        log::trace!("A dummy log statement for code coverage");
    }

    #[test]
    fn all_records() {
        unsafe {
            env::remove_var("CPP_LINTER_COLOR");
        }
        try_init_logger();
        // initializing twice exercises the "already initialized" path.
        try_init_logger();
        let logger = SimpleLogger;
        let levels = [
            Level::Error,
            Level::Warn,
            Level::Info,
            Level::Debug,
            Level::Trace,
        ];
        for module in [Some("clang_tools_manager"), Some("other_crate"), None] {
            for level in levels {
                logger.log(
                    &Record::builder()
                        .args(format_args!("A dummy {level} log statement"))
                        .level(level)
                        .module_path(module)
                        .line(Some(42))
                        .build(),
                );
            }
        }
        // a log command used for CI log grouping (always written)
        logger.log(
            &Record::builder()
                .args(format_args!("::group::dummy group"))
                .target("CI_LOG_GROUPING")
                .level(Level::Trace)
                .build(),
        );
        logger.flush();
    }

    /// A writer whose reader is gone, like stdout piped to `head` after it exits.
    ///
    /// With `buffered`, writes succeed and only the flush fails.
    struct ClosedPipe {
        buffered: bool,
    }

    impl std::io::Write for ClosedPipe {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.buffered {
                Ok(buf.len())
            } else {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }

    #[test]
    fn closed_pipe_does_not_panic() {
        log::set_max_level(log::LevelFilter::Info);
        let logger = SimpleLogger;
        for buffered in [false, true] {
            for (target, module) in [
                ("cpp_linter", Some("cpp_linter")),
                ("other", Some("other_crate")),
                ("CI_LOG_GROUPING", None),
            ] {
                let record = Record::builder()
                    .args(format_args!("not shown"))
                    .target(target)
                    .level(Level::Info)
                    .module_path(module)
                    .build();
                logger.write_record(&mut ClosedPipe { buffered }, &record);
            }
        }
    }

    #[test]
    #[cfg(unix)]
    fn sigpipe_is_reset() {
        super::reset_sigpipe();
        // SAFETY: no other test changes the action for SIGPIPE;
        // this sets the same action again and reads back the one before it.
        let previous = unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
        assert_eq!(previous, libc::SIG_DFL);
    }

    #[test]
    fn records_to_stderr() {
        super::set_log_to_stderr(true);
        let logger = SimpleLogger;
        let info = Record::builder()
            .args(format_args!("written to stderr"))
            .level(Level::Info)
            .module_path(Some("cpp_linter"))
            .build();
        logger.log(&info);
        let group = Record::builder()
            .args(format_args!("start_log_group: dummy"))
            .target("CI_LOG_GROUPING")
            .level(Level::Info)
            .build();
        logger.log(&group);
        super::set_log_to_stderr(false);

        // the same format is used for either stream
        let mut out = Vec::new();
        logger.write_record(&mut out, &group);
        assert_eq!(String::from_utf8(out).unwrap(), "start_log_group: dummy\n");
    }
}
