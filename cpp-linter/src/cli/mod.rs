//! This module holds the Command Line Interface design.

use std::path::PathBuf;
#[cfg(feature = "bin")]
use std::str::FromStr;

// non-std crates
#[cfg(feature = "bin")]
use clang_tools_manager::{RequestedVersion, logger::CLI_HELP_STYLE};
#[cfg(feature = "bin")]
use clap::{ArgAction, Args, Parser, Subcommand, ValueEnum, builder::FalseyValueParser};

// project specific modules
use crate::common_fs::is_stdout;

mod structs;
pub use structs::{ClangParams, FeedbackInput, LinesChangedOnly, ThreadComments};

/// An enumeration of possible verbosity levels.
#[cfg(feature = "bin")]
#[derive(Debug, Clone, PartialEq, Eq, ValueEnum)]
pub enum Verbosity {
    /// Show info messages and above.
    #[value(alias = "20")]
    Info,
    /// Also show debug messages.
    #[value(alias = "10")]
    Debug,
}

#[cfg(feature = "bin")]
impl Verbosity {
    /// Returns `true` if the verbosity level (`self`) is [`Self::Debug`].
    pub fn is_debug(&self) -> bool {
        matches!(self, Verbosity::Debug)
    }
}

/// A structure to contain parsed CLI options.
#[cfg(feature = "bin")]
#[derive(Debug, Clone, Parser)]
#[command(author, about, color = clap::ColorChoice::Auto, styles(CLI_HELP_STYLE))]
pub struct Cli {
    /// The CLI's general options, such as `--version` and `--verbosity`.
    #[command(flatten)]
    pub general_options: GeneralOptions,

    /// The CLI's source options, such as `--extensions` and `--ignore`.
    #[command(flatten)]
    pub source_options: SourceOptions,

    /// The CLI's clang-format options, such as `--style` and `--ignore-format`.
    #[command(flatten)]
    pub format_options: FormatOptions,

    /// The CLI's clang-tidy options, such as `--tidy-checks` and `--database`.
    #[command(flatten)]
    pub tidy_options: TidyOptions,

    /// The CLI's feedback options, such as `--thread-comments` and `--no-lgtm`.
    #[command(flatten)]
    pub feedback_options: FeedbackOptions,

    /// An explicit path to a file.
    ///
    /// This can be specified zero or more times, resulting in a list of files.
    /// The list of files is appended to the internal list of 'not ignored' files.
    /// Further filtering can still be applied (see [Source options](#source-options)).
    #[arg(
        name = "files",
        value_name = "FILE",
        action = ArgAction::Append,
        verbatim_doc_comment,
    )]
    pub not_ignored: Option<Vec<String>>,

    /// A subcommand to run instead of the default action of cpp-linter.
    ///
    /// This is currently only used for the `version` subcommand, which prints the version of cpp-linter and exits.
    #[command(subcommand)]
    pub commands: Option<CliCommand>,
}

/// Parse a path option, accepting an empty value.
///
/// clap rejects an empty path, but an environment variable set to `""`
/// means "not given" (see [`Cli::drop_empty_values()`]).
#[cfg(feature = "bin")]
fn parse_optional_path(value: &str) -> Result<PathBuf, std::convert::Infallible> {
    Ok(PathBuf::from(value))
}

#[cfg(feature = "bin")]
impl Cli {
    /// Treat an empty value of an optional path or git ref as not given.
    ///
    /// Every option can also be set with an environment variable, and a CI
    /// workflow often sets the variable to an empty string for an option that
    /// was left blank. That must mean the same as not giving the option, not a
    /// path or ref named `""`.
    pub fn drop_empty_values(&mut self) {
        fn drop_empty(path: &mut Option<PathBuf>) {
            if path.as_ref().is_some_and(|p| p.as_os_str().is_empty()) {
                *path = None;
            }
        }
        drop_empty(&mut self.tidy_options.database);
        drop_empty(&mut self.feedback_options.summary_output_file);
        drop_empty(&mut self.feedback_options.sarif_file);
        drop_empty(&mut self.feedback_options.code_quality_file);
        drop_empty(&mut self.feedback_options.gen_patch_path);
        if self
            .source_options
            .diff_base
            .as_ref()
            .is_some_and(|r| r.is_empty())
        {
            self.source_options.diff_base = None;
        }
    }
}

/// A subcommand for the CLI.
#[cfg(feature = "bin")]
#[derive(Debug, Clone, Subcommand)]
pub enum CliCommand {
    /// Display the version of cpp-linter and exit.
    Version,
}

/// A struct to describe the CLI's general options.
#[cfg(feature = "bin")]
#[derive(Debug, Clone, Args)]
#[group(id = "General options", multiple = true, required = false)]
pub struct GeneralOptions {
    /// The desired version of the clang tools to use.
    ///
    /// Accepted options are:
    ///
    /// - A semantic version specifier, eg. `>=10, <13`, `=12.0.1`, or simply `16`.
    ///   A version without an operator is a minimum within that major version:
    ///   `18.1.8` accepts 18.1.8 or a newer 18.x release, and `16` accepts any 16.x release.
    ///   Use `=18.1.8` to require exactly that version. System package managers
    ///   are not used for such a version because they only install by major version.
    /// - `latest` for the newest major version that cpp-linter can install
    ///   from its static binaries (any minor or patch release of it).
    ///   This version is fixed when cpp-linter is built, so it only changes
    ///   with a cpp-linter update.
    /// - A blank string (`''`) to use the platform's default
    ///   installed version.
    /// - A path to where the clang tools are
    ///   installed (if using a custom install location).
    ///   All paths specified here are converted to absolute.
    /// - If this option is specified without a value, then
    ///   the cpp-linter version is printed and the program exits.
    #[cfg_attr(
        feature = "bin",
        arg(env = "CPP_LINTER_CLANG_VERSION",
            short = 'V',
            long,
            default_missing_value = "CPP-LINTER-VERSION",
            num_args = 0..=1,
            value_parser = RequestedVersion::from_str,
            default_value = "",
            help_heading = "General options",
            verbatim_doc_comment
        )
    )]
    pub version: RequestedVersion,

    /// This controls the log messages' verbosity.
    ///
    /// This option does not affect the verbosity of resulting
    /// thread comments or file annotations.
    #[cfg_attr(
        feature = "bin",
        arg(env = "CPP_LINTER_VERBOSITY",
            short = 'v',
            long,
            default_value = "info",
            default_missing_value = "debug",
            num_args = 0..=1,
            help_heading = "General options",
            value_name = "LEVEL",
        )
    )]
    pub verbosity: Verbosity,

    /// Exit with code 1 when any check fails.
    ///
    /// By default, cpp-linter exits with code 0 even when checks fail,
    /// and a CI workflow reads the `checks-failed` output variable instead.
    /// Use this option when only the exit code is read, as in a shell script,
    /// a git hook or a coding agent.
    ///
    /// This can also be enabled with the `CPP_LINTER_STRICT_EXIT` environment variable
    /// (`PRE_COMMIT=1` has the same effect).
    ///
    /// Exit codes:
    ///
    /// - `0`: no check failed, or checks failed without this option.
    /// - `1`: checks failed (with this option), or the run stopped on an error.
    ///   The `cpp-linter` command prints the error on a line starting with `Error:`.
    ///   The `main()` function of the Python and Node.js bindings raises it as an exception instead.
    /// - `2`: the command line arguments are invalid.
    #[cfg_attr(
        feature = "bin",
        arg(
            short = 'S',
            long,
            env = "CPP_LINTER_STRICT_EXIT",
            default_value_t = false,
            default_missing_value = "true",
            num_args = 0..=1,
            action = ArgAction::Set,
            value_parser = FalseyValueParser::new(),
            help_heading = "General options",
            value_name = "BOOL",
            verbatim_doc_comment,
        )
    )]
    pub strict: bool,

    /// Whether to use the system's available package managers.
    ///
    /// By default, this matches the value of a CI environment variable.
    /// For non-CI contexts, this allows users to opt-in to using
    /// system package managers.
    ///
    /// When allowed, system package managers are tried first.
    /// If they are not allowed or fail, then the clang tools are
    /// downloaded from PyPI, and then from the static binaries
    /// built by cpp-linter (for compatible platforms).
    #[arg(
        long,
        default_missing_value = "true",
        action = ArgAction::SetTrue,
        value_parser = FalseyValueParser::new(),
        conflicts_with = "no_mod_sys",
    )]
    pub mod_sys: bool,

    /// Strictly disallow using the system's package managers.
    ///
    /// This can be used to override the default behavior of `--mod-sys`,
    /// useful in sensitive CI environments like self-hosted runners.
    #[arg(
        long,
        default_missing_value = "true",
        action = ArgAction::SetTrue,
        value_parser = FalseyValueParser::new(),
        conflicts_with = "mod_sys",
    )]
    pub no_mod_sys: bool,

    /// Deprecated and ignored.
    ///
    /// cpp-linter v1 used this to set the number of parallel jobs.
    /// v2 always analyzes files in parallel, so a given value only
    /// causes a deprecation warning. Like v1, the value must be an integer
    /// (v1 treated zero or a negative value as "use all CPUs").
    #[arg(
        short = 'j',
        long,
        value_name = "JOBS",
        hide = true,
        allow_negative_numbers = true,
        overrides_with = "jobs"
    )]
    pub jobs: Option<i32>,
}

/// A struct to describe the CLI's source options.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "bin", derive(Args))]
#[cfg_attr(
    feature = "bin",
    group(id = "Source options", multiple = true, required = false)
)]
pub struct SourceOptions {
    /// A comma-separated list of file extensions to analyze.
    ///
    /// Surrounding whitespace and a leading `.` are ignored,
    /// so `.cpp, .h` is the same as `cpp,h`.
    #[cfg_attr(
        feature = "bin",
        arg(env = "CPP_LINTER_EXTENSIONS",
            short,
            long,
            value_delimiter = ',',
            default_value = "c,h,C,H,cpp,hpp,cc,hh,c++,h++,cxx,hxx",
            value_parser = parse_extension,
            help_heading = "Source options",
            value_name = "EXTS",
        )
    )]
    pub extensions: Vec<String>,

    /// The path to the repository root directory.
    ///
    /// This path should be relative to the current
    /// working directory. It can also be an absolute path.
    #[cfg_attr(
        feature = "bin",
        arg(
            env = "CPP_LINTER_REPO_ROOT",
            short,
            long,
            default_value = ".",
            help_heading = "Source options",
            value_name = "DIR",
        )
    )]
    pub repo_root: PathBuf,

    /// This controls what part of the files are analyzed.
    #[cfg_attr(
        feature = "bin",
        arg(
            env = "CPP_LINTER_LINES_CHANGED_ONLY",
            short,
            long,
            default_value = "true",
            help_heading = "Source options",
            value_name = "WHICH",
            ignore_case = true,
            verbatim_doc_comment
        )
    )]
    pub lines_changed_only: LinesChangedOnly,

    /// Set this option to false to analyze any source files in the repo.
    ///
    /// This is automatically enabled if
    /// [`--lines-changed-only`](#-l-lines-changed-only) is enabled.
    ///
    /// > [!NOTE]
    /// > The `GITHUB_TOKEN` should be supplied when running on a
    /// > private repository with this option enabled, otherwise the runner
    /// > does not have the privilege to list the changed files for an event.
    /// >
    /// > See [Authenticating with the `GITHUB_TOKEN`](
    /// > https://docs.github.com/en/actions/reference/authentication-in-a-workflow).
    #[cfg_attr(
        feature = "bin",
        arg(env = "CPP_LINTER_FILES_CHANGED_ONLY",
            short,
            long,
            default_value = "false",
            default_missing_value = "true",
            default_value_ifs = [
                ("lines-changed-only", "true", "true"),
                ("lines-changed-only", "on", "true"),
                ("lines-changed-only", "1", "true"),
                ("lines-changed-only", "diff", "true"),
            ],
            num_args = 0..=1,
            action = ArgAction::Set,
            value_parser = FalseyValueParser::new(),
            help_heading = "Source options",
            value_name = "BOOL",
            verbatim_doc_comment,
        )
    )]
    pub files_changed_only: bool,

    /// Set this option with path(s) to ignore (or not ignore).
    ///
    /// - In the case of multiple paths, you can use `|` to separate each path.
    /// - There is no need to use `./` for each entry; a blank entry
    ///   represents the repo-root path (eg. `'|!src'` ignores everything except `src`).
    ///   A blank string (`''`) on its own means nothing is ignored.
    /// - This can also have files, but the file's path (relative to
    ///   the [`--repo-root`](#-r-repo-root)) has to be specified with the filename.
    /// - Submodules are automatically ignored. Hidden directories (beginning
    ///   with a `.`) are also ignored automatically.
    /// - Prefix a path with `!` to explicitly not ignore it. This can be
    ///   applied to a submodule's path (if desired) but not hidden directories.
    /// - Glob patterns are supported here. Path separators in glob patterns should
    ///   use `/` because `\` represents an escaped literal.
    #[cfg_attr(
        feature = "bin",
        arg(
            env = "CPP_LINTER_IGNORE",
            short,
            long,
            value_delimiter = '|',
            default_value = ".github|target",
            help_heading = "Source options",
            value_name = "PATHS",
            verbatim_doc_comment
        )
    )]
    pub ignore: Vec<String>,

    /// The git reference to use as the base for diffing changed files.
    ///
    /// This can be any valid git ref, such as a branch name, tag name, or commit SHA.
    /// If it is an integer, then it is treated as the number of parent commits from HEAD.
    ///
    /// This option only applies to non-CI contexts (eg. local CLI use).
    #[cfg_attr(
        feature = "bin",
        arg(
            env = "CPP_LINTER_DIFF_BASE",
            short = 'b',
            long,
            value_name = "REF",
            help_heading = "Source options",
            verbatim_doc_comment
        )
    )]
    pub diff_base: Option<String>,

    /// Assert this switch to ignore any staged changes when
    /// generating a diff of changed files.
    /// Useful when used with [`--diff-base`](#-b-diff-base).
    #[cfg_attr(
        feature = "bin",
        arg(
            env = "CPP_LINTER_IGNORE_INDEX",
            default_value_t = false,
            long,
            help_heading = "Source options"
        )
    )]
    pub ignore_index: bool,
}

/// A struct to describe the CLI's clang-format options.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "bin", derive(Args))]
#[cfg_attr(
    feature = "bin",
    group(id = "Clang-format options", multiple = true, required = false)
)]
pub struct FormatOptions {
    /// The style rules to use.
    ///
    /// - Set this to `file` to have clang-format use the closest relative
    ///   .clang-format file. Same as passing no value to this option.
    /// - Set this to a blank string (`''`) to disable using clang-format
    ///   entirely.
    ///
    /// > [!NOTE]
    /// > If this is not a blank string, then fixes suggested by clang-tidy
    /// > (if [`--tidy-checks`](#-c-tidy-checks) is not `-*`) are also
    /// > formatted with this style.
    /// > This is done to ensure suggestions from both clang-tidy and
    /// > clang-format are consistent.
    #[cfg_attr(
        feature = "bin",
        arg(env = "CPP_LINTER_STYLE",
            short,
            long,
            default_value = "llvm",
            default_missing_value = "file",
            num_args = 0..=1,
            help_heading = "Clang-format options",
            verbatim_doc_comment
        )
    )]
    pub style: String,

    /// Similar to [`--ignore`](#-i-ignore) but applied
    /// exclusively to files analyzed by clang-format.
    #[cfg_attr(
        feature = "bin",
        arg(
            env = "CPP_LINTER_IGNORE_FORMAT",
            short = 'M',
            long,
            value_delimiter = '|',
            help_heading = "Clang-format options",
            value_name = "PATHS",
        )
    )]
    pub ignore_format: Option<Vec<String>>,
}

/// A struct to describe the CLI's clang-tidy options.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "bin", derive(Args))]
#[cfg_attr(
    feature = "bin",
    group(id = "Clang-tidy options", multiple = true, required = false)
)]
pub struct TidyOptions {
    /// Similar to [`--ignore`](#-i-ignore) but applied
    /// exclusively to files analyzed by clang-tidy.
    #[cfg_attr(
        feature = "bin",
        arg(
            env = "CPP_LINTER_IGNORE_TIDY",
            short = 'D',
            long,
            value_delimiter = '|',
            help_heading = "Clang-tidy options",
            value_name = "PATHS",
        )
    )]
    pub ignore_tidy: Option<Vec<String>>,

    /// A comma-separated list of globs with optional `-` prefix.
    ///
    /// Globs are processed in order of appearance in the list.
    /// Globs without `-` prefix add checks with matching names to the set,
    /// globs with the `-` prefix remove checks with matching names from the set of
    /// enabled checks. This option's value is appended to the value of the 'Checks'
    /// option in a .clang-tidy file (if any).
    ///
    /// - It is possible to disable clang-tidy entirely by setting this option to
    ///   `'-*'`.
    /// - It is also possible to rely solely on a .clang-tidy config file by
    ///   specifying this option as a blank string (`''`).
    /// - The default does not add the Clang Static Analyzer checks
    ///   (`clang-analyzer-*`) because they can make clang-tidy many times slower.
    ///   clang-tidy 22 and newer also leave them out of their own defaults.
    ///   clang-tidy 21 and older still enable them unless `-clang-analyzer-*` is added.
    ///   Add `clang-analyzer-*` to this option or to a .clang-tidy file to enable them.
    ///
    /// See also clang-tidy docs for more info.
    #[cfg_attr(feature = "bin", arg(env = "CPP_LINTER_TIDY_CHECKS",
        short = 'c',
        long,
        default_value = "boost-*,bugprone-*,performance-*,readability-*,portability-*,modernize-*,cppcoreguidelines-*",
        default_missing_value = "",
        num_args = 0..=1,
        help_heading = "Clang-tidy options",
        value_name = "CHECKS",
        verbatim_doc_comment
    ))]
    pub tidy_checks: String,

    /// The path that is used to read a compile command database.
    ///
    /// For example, it can be a CMake build directory in which a file named
    /// compile_commands.json exists (set `CMAKE_EXPORT_COMPILE_COMMANDS` to `ON`).
    /// When no build path is specified, a search for compile_commands.json will be
    /// attempted through all parent paths of the first input file, and cpp-linter
    /// warns that clang-tidy may report false "file not found" errors. See [LLVM docs about
    /// setup tooling](https://clang.llvm.org/docs/HowToSetupToolingForLLVM.html)
    /// for an example of setting up Clang Tooling on a source tree.
    #[cfg_attr(
        feature = "bin",
        arg(
            env = "CPP_LINTER_DATABASE",
            value_parser = parse_optional_path,
            short = 'p',
            long,
            value_name = "PATH",
            help_heading = "Clang-tidy options",
        )
    )]
    pub database: Option<PathBuf>,

    /// A string of extra arguments passed to clang-tidy for use as compiler arguments.
    ///
    /// This can be specified more than once for each
    /// additional argument. Recommend using quotes around the value and
    /// avoid using spaces between name and value (use `=` instead):
    ///
    /// ```shell
    /// cpp-linter --extra-arg="-std=c++17" --extra-arg="-Wall"
    /// ```
    #[cfg_attr(feature = "bin", arg(env = "CPP_LINTER_EXTRA_ARG",
        short = 'x',
        long,
        action = ArgAction::Append,
        help_heading = "Clang-tidy options",
        value_name = "ARG",
        verbatim_doc_comment
    ))]
    pub extra_arg: Vec<String>,
}

/// A struct to describe the CLI's feedback options.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "bin", derive(Args))]
#[cfg_attr(
    feature = "bin",
    group(id = "Feedback options", multiple = true, required = false)
)]
pub struct FeedbackOptions {
    /// Set this option to true to enable the use of thread comments as feedback.
    ///
    /// > [!NOTE]
    /// > To use thread comments, the `GITHUB_TOKEN` (provided by
    /// > Github to each repository) must be declared as an environment
    /// > variable.
    /// >
    /// > See [Authenticating with the `GITHUB_TOKEN`](
    /// > https://docs.github.com/en/actions/reference/authentication-in-a-workflow).
    #[cfg_attr(feature = "bin", arg(env = "CPP_LINTER_THREAD_COMMENTS",
        short = 't',
        long,
        default_value = "false",
        default_missing_value = "update",
        num_args = 0..=1,
        help_heading = "Feedback options",
        value_name = "WHEN",
        ignore_case = true,
        verbatim_doc_comment
    ))]
    pub thread_comments: ThreadComments,

    /// Set this option to true or false to enable or disable the use of a
    /// thread comment that basically says 'Looks Good To Me' (when all checks pass).
    ///
    /// > [!IMPORTANT]
    /// > The [`--thread-comments`](#-t-thread-comments)
    /// > option also notes further implications.
    #[cfg_attr(feature = "bin", arg(env = "CPP_LINTER_NO_LGTM",
        short = 'g',
        long,
        default_value_t = true,
        action = ArgAction::Set,
        value_parser = FalseyValueParser::new(),
        help_heading = "Feedback options",
        value_name = "BOOL",
        verbatim_doc_comment,
    ))]
    pub no_lgtm: bool,

    /// Set this option to true or false to enable or disable the use of
    /// a workflow step summary when the run has concluded.
    #[cfg_attr(feature = "bin", arg(env = "CPP_LINTER_STEP_SUMMARY",
        short = 'w',
        long,
        default_value_t = false,
        default_missing_value = "true",
        num_args = 0..=1,
        action = ArgAction::Set,
        value_parser = FalseyValueParser::new(),
        help_heading = "Feedback options",
        value_name = "BOOL",
    ))]
    pub step_summary: bool,

    /// Provide this option with a path to which a summary comment is written.
    ///
    /// A relative path is relative to the current working directory.
    #[cfg_attr(
        feature = "bin",
        arg(
            env = "CPP_LINTER_SUMMARY_OUTPUT_FILE",
            value_parser = parse_optional_path,
            short = 'o',
            long,
            value_name = "PATH",
            help_heading = "Feedback options",
        )
    )]
    pub summary_output_file: Option<PathBuf>,

    /// Provide this option with a path to which clang-tidy diagnostics are
    /// written in the [SARIF 2.1.0](https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html)
    /// format.
    ///
    /// A relative path is relative to the current working directory.
    /// Use `-` to write the SARIF log to stdout instead of a file.
    /// Outside CI, log messages (including file annotations) and the generated patch
    /// then go to stderr, so stdout holds only the SARIF log.
    ///
    /// The SARIF file only includes clang-tidy diagnostics that are also
    /// reported in other forms of feedback. So, source filters like
    /// [`--lines-changed-only`](#-l-lines-changed-only) and
    /// [`--ignore-tidy`](#-d-ignore-tidy) are respected.
    /// The SARIF file is written even if no diagnostics were found.
    ///
    /// > [!TIP]
    /// > In GitHub Actions, the SARIF file can be uploaded to
    /// > [GitHub code scanning](https://docs.github.com/en/code-security/code-scanning/integrating-with-code-scanning/uploading-a-sarif-file-to-github)
    /// > with the `github/codeql-action/upload-sarif` action.
    /// > Code scanning treats each upload for a branch as the full state of that branch,
    /// > so scan whole files there. See [GitHub Code Scanning](code-scanning.md).
    #[cfg_attr(
        feature = "bin",
        arg(
            env = "CPP_LINTER_SARIF_FILE",
            value_parser = parse_optional_path,
            long,
            value_name = "PATH",
            help_heading = "Feedback options",
            verbatim_doc_comment,
        )
    )]
    pub sarif_file: Option<PathBuf>,

    /// Provide this option with a path to which clang-format and clang-tidy
    /// findings are written as a
    /// [GitLab Code Quality report](https://docs.gitlab.com/ci/testing/code_quality/#code-quality-report-format).
    ///
    /// A relative path is relative to the current working directory.
    /// Use `-` to write the report to stdout instead of a file. As with `--sarif-file -`,
    /// log messages and the generated patch then go to stderr outside CI.
    /// Only one of `--sarif-file` and `--code-quality-file` can be `-`.
    ///
    /// Like the SARIF file, the report only includes findings that are also
    /// reported in other forms of feedback. So, source filters like
    /// [`--lines-changed-only`](#-l-lines-changed-only) and
    /// [`--ignore-tidy`](#-d-ignore-tidy) are respected.
    /// Unlike the SARIF file, the report also includes clang-format findings.
    /// The report is written even if no findings were found (an empty array).
    ///
    /// > [!TIP]
    /// > In GitLab CI/CD, declare the file as a
    /// > [`codequality` report artifact](https://docs.gitlab.com/ci/yaml/artifacts_reports/#artifactsreportscodequality)
    /// > to show the findings in merge requests.
    #[cfg_attr(
        feature = "bin",
        arg(
            env = "CPP_LINTER_CODE_QUALITY_FILE",
            value_parser = parse_optional_path,
            long,
            value_name = "PATH",
            help_heading = "Feedback options",
            verbatim_doc_comment,
        )
    )]
    pub code_quality_file: Option<PathBuf>,

    /// Set this option to false to disable the use of
    /// file annotations as feedback.
    ///
    /// > [!NOTE]
    /// > GitHub shows only the first 10 annotations of each level
    /// > (error, warning, notice) in a step, and 50 in a job.
    /// > cpp-linter logs a warning when some annotations will not be shown.
    /// > The step summary and the thread comment list every finding.
    #[cfg_attr(feature = "bin", arg(env = "CPP_LINTER_FILE_ANNOTATIONS",
        short = 'a',
        long,
        default_value_t = true,
        action = ArgAction::Set,
        value_parser = FalseyValueParser::new(),
        help_heading = "Feedback options",
        value_name = "BOOL",
        verbatim_doc_comment,
    ))]
    pub file_annotations: bool,

    /// Set to `true` to enable Pull Request reviews.
    ///
    /// v1's `--tidy-review` and `--format-review` are aliases of this option.
    /// It can be given more than once; reviews are enabled if any value is `true`.
    #[cfg_attr(feature = "bin", arg(env = "CPP_LINTER_PR_REVIEW",
        short = 'P',
        long,
        default_missing_value = "true",
        num_args = 0..=1,
        action = ArgAction::Append,
        value_parser = FalseyValueParser::new(),
        help_heading = "Feedback options",
        value_name = "BOOL",
        aliases = ["format-review", "tidy-review"],
        short_aliases = ['d', 'm'],
    ))]
    pub pr_review: Vec<bool>,

    /// Set to `true` to prevent Pull Request reviews from
    /// approving or requesting changes.
    #[cfg_attr(feature = "bin", arg(env = "CPP_LINTER_PASSIVE_REVIEWS",
        short = 'R',
        long,
        default_value_t = false,
        default_missing_value = "true",
        num_args = 0..=1,
        action = ArgAction::Set,
        value_parser = FalseyValueParser::new(),
        help_heading = "Feedback options",
        value_name = "BOOL",
    ))]
    pub passive_reviews: bool,

    /// Set to `true` to generate a patch file of applied clang fixes.
    ///
    /// The path to the generated patch file is printed in the logs and
    /// set as the output variable `fix-patch-path` in CI workflows.
    /// The files themselves are not changed; see [`--fix`](#-f-fix) for that.
    #[cfg_attr(feature = "bin", arg(env = "CPP_LINTER_GEN_PATCH",
        long,
        default_value_t = false,
        default_missing_value = "true",
        num_args = 0..=1,
        action = ArgAction::Set,
        value_parser = FalseyValueParser::new(),
        help_heading = "Feedback options",
        value_name = "BOOL",
    ))]
    pub gen_patch: bool,

    /// Write the patch file of applied clang fixes to this path.
    ///
    /// Setting this implies [`--gen-patch`](#-gen-patch).
    /// A relative path is relative to the current working directory.
    /// If not set, the patch is written to `.cpp-linter-cache/auto-fix.patch`
    /// in the [`--repo-root`](#-r-repo-root) folder.
    ///
    /// This can also be set with the `GEN_PATCH_PATH` environment variable,
    /// so the same variable can be used to apply the patch afterward:
    ///
    /// ```shell
    /// export GEN_PATCH_PATH=fixes.patch
    /// cpp-linter
    /// git apply "$GEN_PATCH_PATH"
    /// ```
    #[cfg_attr(
        feature = "bin",
        arg(
            long,
            value_name = "PATH",
            env = "GEN_PATCH_PATH",
            value_parser = parse_optional_path,
            help_heading = "Feedback options",
            verbatim_doc_comment,
        )
    )]
    pub gen_patch_path: Option<PathBuf>,

    /// Set to `true` to apply the clang fixes to the files, like `clang-tidy --fix`.
    ///
    /// The fixes are the same ones that [`--gen-patch`](#-gen-patch) writes to a patch:
    /// clang-format fixes and clang-tidy fixes, limited by
    /// [`--lines-changed-only`](#-l-lines-changed-only). The changed files are listed
    /// in the log. Nothing is staged or committed, so as a pre-commit hook, the changes
    /// are left in the working tree for review (like other hooks that fix files).
    ///
    /// The fixes are applied after all feedback is made, so the feedback still
    /// describes the files as they were.
    #[cfg_attr(feature = "bin", arg(env = "CPP_LINTER_FIX",
        short = 'F',
        long,
        default_value_t = false,
        default_missing_value = "true",
        num_args = 0..=1,
        action = ArgAction::Set,
        value_parser = FalseyValueParser::new(),
        help_heading = "Feedback options",
        value_name = "BOOL",
    ))]
    pub fix: bool,
}

impl FeedbackOptions {
    /// Are Pull Request reviews enabled by any given `--pr-review` value (or its aliases)?
    pub fn is_pr_review(&self) -> bool {
        self.pr_review.iter().any(|enabled| *enabled)
    }

    /// Does `--sarif-file` write the SARIF log to stdout (`-`)?
    pub fn is_sarif_to_stdout(&self) -> bool {
        self.sarif_file.as_deref().is_some_and(is_stdout)
    }

    /// Does `--code-quality-file` write the Code Quality report to stdout (`-`)?
    pub fn is_code_quality_to_stdout(&self) -> bool {
        self.code_quality_file.as_deref().is_some_and(is_stdout)
    }
}

/// Parses a single value of the `--extensions` option.
///
/// Surrounding whitespace and a leading `.` are removed.
/// An empty value is an error.
#[cfg(feature = "bin")]
fn parse_extension(val: &str) -> Result<String, String> {
    let ext = val.trim().trim_start_matches('.');
    if ext.is_empty() {
        Err(format!("invalid file extension: {val:?}"))
    } else {
        Ok(ext.to_string())
    }
}

/// Converts the parsed value of the `--extra-arg` option into an optional vector of strings.
///
/// This is for adapting to 2 scenarios where `--extra-arg` is either
///
/// - specified multiple times
///     - each val is appended to a [`Vec`] (by clap crate)
/// - specified once with multiple space-separated values
///     - resulting [`Vec`] is made from splitting at the spaces between
/// - not specified at all (returns empty [`Vec`])
///
/// It is preferred that the values specified in either situation do not contain spaces and are
/// quoted:
///
/// ```shell
/// --extra-arg="-std=c++17" --extra-arg="-Wall"
/// # or equivalently
/// --extra-arg="-std=c++17 -Wall"
/// ```
///
/// The cpp-linter-action (for Github CI workflows) can only use 1 `extra-arg` input option, so
/// the value will be split at spaces.
pub fn convert_extra_arg_val(args: &[String]) -> Vec<String> {
    let mut val = args.iter();
    if args.len() == 1
        && let Some(v) = val.next()
    {
        // specified once; split and return result
        v.trim_matches('\'')
            .trim_matches('"')
            .split_whitespace()
            .map(|i| i.to_string())
            .collect()
    } else {
        // specified multiple times; just strip any quotes and skip blank values
        val.map(|i| i.trim_matches('\'').trim_matches('"').trim())
            .filter(|i| !i.is_empty())
            .map(|i| i.to_string())
            .collect()
    }
}

/// Converts the parsed value of `--ignore`, `--ignore-tidy` or `--ignore-format` into patterns.
///
/// A lone blank value (eg. `--ignore=''`) means "ignore nothing".
/// Without this, clap gives `[""]`, and a blank entry is the repo root, so every file would be ignored.
///
/// A blank entry among other entries still means the repo root,
/// so `--ignore='|!src'` ignores everything except `src`.
pub fn ignore_patterns(values: &[String]) -> Vec<&str> {
    if let [only] = values
        && only.is_empty()
    {
        return vec![];
    }
    values.iter().map(String::as_str).collect()
}

/// The one-line help of each option, as `-h` and `--help` show it in a terminal.
///
/// The doc comments stay the full reference. They are also the source of the
/// CLI page in the docs, so they are left as they are.
#[cfg(feature = "bin")]
const TERMINAL_HELP: [(&str, &str); 31] = [
    ("files", "Files to check even if --ignore matches"),
    ("mod_sys", "Allow system package managers"),
    ("no_mod_sys", "Never use system package managers"),
    ("version", "Clang version: 18, latest, or a path"),
    ("verbosity", "Log level: info or debug"),
    ("strict", "Exit with 1 when any check fails"),
    ("extensions", "File extensions to check"),
    ("repo_root", "Repository root (default: .)"),
    (
        "lines_changed_only",
        "true (added lines), diff or false (all)",
    ),
    ("files_changed_only", "Check only files changed in the diff"),
    ("ignore", "Paths to ignore, separated by |"),
    ("diff_base", "Git ref or commit count to diff against"),
    ("ignore_index", "Leave staged changes out of the diff"),
    ("style", "file, llvm (default), ... or '' to skip"),
    ("ignore_format", "Like --ignore, for clang-format only"),
    ("ignore_tidy", "Like --ignore, for clang-tidy only"),
    ("tidy_checks", "Checks, or '' to use only .clang-tidy"),
    ("database", "Folder with compile_commands.json"),
    ("extra_arg", "Extra compiler argument (repeatable)"),
    ("thread_comments", "PR comment: true, false or update"),
    ("no_lgtm", "No comment when all checks pass"),
    ("step_summary", "Write a workflow step summary"),
    ("summary_output_file", "Write the summary comment to a file"),
    ("sarif_file", "Write clang-tidy findings as SARIF"),
    ("code_quality_file", "Write a GitLab Code Quality report"),
    ("file_annotations", "Annotate files (default: true)"),
    ("pr_review", "Post a PR review with suggestions"),
    ("passive_reviews", "Reviews never approve or block"),
    ("gen_patch", "Write the fixes to a patch file"),
    ("gen_patch_path", "Patch file path (implies --gen-patch)"),
    ("fix", "Apply the fixes to the files"),
];

/// The footer of the terminal help.
#[cfg(feature = "bin")]
const TERMINAL_HELP_FOOTER: &str = "\
Environment variables:
  Each option can also be set with CPP_LINTER_<OPTION>, eg. --tidy-checks
  is CPP_LINTER_TIDY_CHECKS. Exceptions: --version is CPP_LINTER_CLANG_VERSION,
  --strict is CPP_LINTER_STRICT_EXIT, --gen-patch-path is GEN_PATCH_PATH,
  and --mod-sys/--no-mod-sys have none.

Docs: https://cpp-linter.github.io/cpp-linter-rs/cli/";

/// The command that parses the command line.
///
/// It is [`Cli::command()`] with a help that fits a terminal:
/// one line per option, and the environment variables explained once
/// in the footer. The full help (the doc comments) is in the docs.
#[cfg(feature = "bin")]
pub fn terminal_command() -> clap::Command {
    use clap::{
        CommandFactory,
        builder::{Resettable, StyledStr},
    };
    Cli::command()
        .mut_args(|arg| {
            let id = arg.get_id().as_str();
            let help = TERMINAL_HELP.iter().find(|(name, _)| *name == id);
            let mut arg = arg.hide_env(true);
            if let Some((_, help)) = help {
                arg = arg.help(*help).long_help(Resettable::<StyledStr>::Reset);
            }
            if arg.get_action().takes_values() {
                arg = arg.hide_default_value(true).hide_possible_values(true);
            }
            arg
        })
        .after_help(TERMINAL_HELP_FOOTER)
}

#[cfg(all(test, feature = "bin"))]
mod test {
    #![allow(clippy::unwrap_used)]

    use super::{
        Cli, LinesChangedOnly, RequestedVersion, ThreadComments, convert_extra_arg_val,
        ignore_patterns,
    };
    use clap::Parser;

    #[test]
    fn error_on_blank_extensions() {
        let cli = Cli::try_parse_from(vec!["cpp-linter", "-e", "c,,h"]);
        assert!(cli.is_err());
        println!("{}", cli.unwrap_err());
    }

    #[test]
    fn blank_ignore_ignores_nothing() {
        for (args, expected) in [
            (vec!["--ignore="], vec![]),
            (vec!["-i", ""], vec![]),
            (vec!["--ignore=|!src"], vec!["", "!src"]),
            (vec!["--ignore=.github|target"], vec![".github", "target"]),
            (vec![], vec![".github", "target"]),
        ] {
            let cli = Cli::parse_from([vec!["cpp-linter"], args.clone()].concat());
            assert_eq!(
                ignore_patterns(&cli.source_options.ignore),
                expected,
                "{args:?}"
            );
        }
        let cli = Cli::parse_from(["cpp-linter", "--ignore-tidy=", "--ignore-format="]);
        let tidy = cli.tidy_options.ignore_tidy.unwrap();
        let format = cli.format_options.ignore_format.unwrap();
        assert!(ignore_patterns(&tidy).is_empty());
        assert!(ignore_patterns(&format).is_empty());
    }

    #[test]
    fn mod_sys_flags() {
        let args = Cli::parse_from(vec!["cpp-linter"]);
        assert!(!args.general_options.mod_sys);
        assert!(!args.general_options.no_mod_sys);

        let args = Cli::parse_from(vec!["cpp-linter", "--mod-sys"]);
        assert!(args.general_options.mod_sys);
        assert!(!args.general_options.no_mod_sys);

        let args = Cli::parse_from(vec!["cpp-linter", "--no-mod-sys"]);
        assert!(!args.general_options.mod_sys);
        assert!(args.general_options.no_mod_sys);

        assert!(Cli::try_parse_from(vec!["cpp-linter", "--mod-sys", "--no-mod-sys"]).is_err());
    }

    #[test]
    fn pr_review_aliases_can_be_combined() {
        for (args, expected) in [
            (vec![], false),
            (vec!["-P"], true),
            (vec!["--pr-review=false"], false),
            (vec!["--tidy-review=true", "--format-review=false"], true),
            (
                vec!["--tidy-review", "false", "--format-review", "false"],
                false,
            ),
            (vec!["-d", "-m"], true),
            (vec!["--format-review=false", "--pr-review"], true),
        ] {
            let cli = Cli::parse_from([vec!["cpp-linter"], args.clone()].concat());
            assert_eq!(cli.feedback_options.is_pr_review(), expected, "{args:?}");
        }
    }

    #[test]
    fn deprecated_jobs_takes_an_integer() {
        let args = Cli::parse_from(vec!["cpp-linter", "-j", "4"]);
        assert_eq!(args.general_options.jobs, Some(4));
        let args = Cli::parse_from(vec!["cpp-linter", "--jobs", "-1"]);
        assert_eq!(args.general_options.jobs, Some(-1));
        assert!(Cli::try_parse_from(vec!["cpp-linter", "-j", "nope"]).is_err());
        let args = Cli::parse_from(vec!["cpp-linter", "-j", "1", "--jobs", "4"]);
        assert_eq!(args.general_options.jobs, Some(4));
    }

    #[test]
    fn extra_arg_0() {
        let args = Cli::parse_from(vec!["cpp-linter"]);
        let extras = convert_extra_arg_val(&args.tidy_options.extra_arg);
        assert!(extras.is_empty());
    }

    #[test]
    fn extra_arg_1() {
        let args = Cli::parse_from(vec!["cpp-linter", "--extra-arg='-std=c++17 -Wall'"]);
        let extra_args = convert_extra_arg_val(&args.tidy_options.extra_arg);
        assert_eq!(extra_args.len(), 2);
        assert_eq!(extra_args, ["-std=c++17", "-Wall"])
    }

    #[test]
    fn extensions_are_normalized() {
        let args = Cli::parse_from(vec!["cpp-linter", "-e", " .cpp, .h,hpp"]);
        assert_eq!(args.source_options.extensions, ["cpp", "h", "hpp"]);
        assert!(Cli::try_parse_from(vec!["cpp-linter", "-e", "c,.,h"]).is_err());
    }

    #[test]
    fn numeric_verbosity() {
        let args = Cli::parse_from(vec!["cpp-linter", "-v", "10"]);
        assert!(args.general_options.verbosity.is_debug());
        let args = Cli::parse_from(vec!["cpp-linter", "-v", "20"]);
        assert!(!args.general_options.verbosity.is_debug());
    }

    #[test]
    fn extra_arg_extra_spaces() {
        let args = Cli::parse_from(vec!["cpp-linter", "--extra-arg=' -std=c++17   -Wall '"]);
        let extra_args = convert_extra_arg_val(&args.tidy_options.extra_arg);
        assert_eq!(extra_args, ["-std=c++17", "-Wall"]);

        let args = Cli::parse_from(vec![
            "cpp-linter",
            "--extra-arg=\"-std=c++17\"",
            "--extra-arg=",
            "--extra-arg= ",
            "--extra-arg='-Wall'",
        ]);
        let extra_args = convert_extra_arg_val(&args.tidy_options.extra_arg);
        assert_eq!(extra_args, ["-std=c++17", "-Wall"]);
    }

    #[test]
    fn short_feedback_flags() {
        // same as cpp-linter v1
        let args = Cli::parse_from(vec!["cpp-linter", "-t", "true", "-g", "false"]);
        assert_eq!(args.feedback_options.thread_comments, ThreadComments::On);
        assert!(!args.feedback_options.no_lgtm);
    }

    #[test]
    fn options_from_env() {
        let vars = [
            ("CPP_LINTER_STYLE", ""),
            ("CPP_LINTER_CLANG_VERSION", "18"),
            ("CPP_LINTER_LINES_CHANGED_ONLY", "true"),
            ("CPP_LINTER_IGNORE", "build|venv"),
            ("CPP_LINTER_EXTRA_ARG", "-std=c++14 -Wall"),
            ("CPP_LINTER_PR_REVIEW", "true"),
            ("CPP_LINTER_THREAD_COMMENTS", "update"),
            ("CPP_LINTER_DATABASE", ""),
            ("CPP_LINTER_SARIF_FILE", ""),
            ("CPP_LINTER_DIFF_BASE", ""),
            ("GEN_PATCH_PATH", ""),
        ];
        unsafe {
            for (name, value) in vars {
                std::env::set_var(name, value);
            }
        }
        let mut cli = Cli::parse_from(["cpp-linter", "--style=file"]);
        unsafe {
            for (name, _) in vars {
                std::env::remove_var(name);
            }
        }
        cli.drop_empty_values();
        // A command line option wins over its environment variable.
        assert_eq!(cli.format_options.style, "file");
        assert!(matches!(
            cli.general_options.version,
            RequestedVersion::Requirement(_)
        ));
        assert!(!matches!(
            cli.source_options.lines_changed_only,
            LinesChangedOnly::Off
        ));
        assert_eq!(cli.source_options.ignore, ["build", "venv"]);
        assert_eq!(
            convert_extra_arg_val(&cli.tidy_options.extra_arg),
            ["-std=c++14", "-Wall"]
        );
        assert!(cli.feedback_options.is_pr_review());
        assert_eq!(cli.feedback_options.thread_comments, ThreadComments::Update);
        // An empty path is the same as no path.
        assert!(cli.tidy_options.database.is_none());
        assert!(cli.feedback_options.sarif_file.is_none());
        assert!(cli.source_options.diff_base.is_none());
        assert!(cli.feedback_options.gen_patch_path.is_none());
    }

    #[test]
    fn empty_env_style_disables_clang_format() {
        unsafe {
            std::env::set_var("CPP_LINTER_STYLE", "");
        }
        let cli = Cli::parse_from(["cpp-linter"]);
        unsafe {
            std::env::remove_var("CPP_LINTER_STYLE");
        }
        // An empty style is a value (clang-format is disabled), not a missing option.
        assert_eq!(cli.format_options.style, "");
    }

    #[test]
    fn extra_arg_2() {
        let args = Cli::parse_from(vec![
            "cpp-linter",
            "--extra-arg=-std=c++17",
            "--extra-arg=-Wall",
        ]);
        let extra_args = convert_extra_arg_val(&args.tidy_options.extra_arg);
        assert_eq!(extra_args.len(), 2);
        assert_eq!(extra_args, ["-std=c++17", "-Wall"])
    }

    #[test]
    fn terminal_help_has_one_line_per_option() {
        let mut cmd = super::terminal_command().term_width(80);
        for arg in cmd.get_arguments() {
            if arg.is_hide_set() || ["help"].contains(&arg.get_id().as_str()) {
                continue;
            }
            assert!(
                super::TERMINAL_HELP
                    .iter()
                    .any(|(id, _)| *id == arg.get_id().as_str()),
                "{} has no one-line help in TERMINAL_HELP",
                arg.get_id()
            );
        }
        let help = cmd.render_help().to_string();
        // `--help` prints the same one-line help as `-h`
        let long = cmd
            .clone()
            .try_get_matches_from(["cpp-linter", "--help"])
            .unwrap_err()
            .to_string();
        assert_eq!(help, long);
        for line in help.lines() {
            assert!(line.len() <= 80, "help line is too long: {line:?}");
        }
        assert!(help.lines().count() < 70);
    }

    #[test]
    fn terminal_command_keeps_doc_comments_for_docs() {
        use clap::CommandFactory;
        let cmd = Cli::command();
        let strict = cmd
            .get_arguments()
            .find(|a| a.get_id() == "strict")
            .unwrap();
        // the docs page is generated from the long help, so it must stay
        let long_help = strict.get_long_help().unwrap().to_string();
        assert!(long_help.contains("\n- `2`: the command line arguments are invalid."));
    }
}
