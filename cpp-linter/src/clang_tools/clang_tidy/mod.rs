//! This module holds functionality specific to running clang-tidy and parsing it's
//! output.

use std::{
    collections::HashMap,
    env::consts::OS,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, MutexGuard},
};

// non-std crates
use clang_tools_manager::utils::normalize_path;
use regex::Regex;
use serde::Deserialize;

// project-specific modules/crates
use crate::{
    clang_tools::tool_file_arg,
    cli::ClangParams,
    common_fs::FileObj,
    error::ClangCaptureError,
    markdown::{self, Status},
};

mod cache;
mod cleanup;
pub mod other_files;
use cache::{TidyCache, TidyRun};
use other_files::{FixedLine, OtherFileFix, Replacement, TidyFixes};

/// Used to deserialize a json compilation database's translation unit.
///
/// The only purpose this serves is to normalize relative paths for build systems that
/// use/need relative paths (ie ninja).
#[derive(Deserialize, Debug, Clone)]
pub struct CompilationUnit {
    /// The directory of the build environment
    directory: String,

    /// The file path of the translation unit.
    ///
    /// Sometimes, this is relative to the build [`CompilationUnit::directory`].
    ///
    /// This is typically the path that clang-tidy uses in its stdout (for a dry run).
    /// So, having this information helps with matching clang-tidy's stdout with the
    /// repository files.
    file: String,
}

/// A structure that represents a single notification parsed from clang-tidy's stdout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TidyNotification {
    /// The file's path and name (supposedly relative to the repository root folder).
    pub filename: String,

    /// The line number from which the notification originated.
    pub line: u32,

    /// The column offset on the line from which the notification originated.
    pub cols: u32,

    /// The severity (ie error/warning/note) of the [`TidyNotification::diagnostic`]
    /// that caused the notification.
    pub severity: String,

    /// A helpful message explaining why the notification exists.
    pub rationale: String,

    /// The diagnostic name as used when configuring clang-tidy.
    pub diagnostic: String,

    /// A code block that points directly to the origin of the notification.
    ///
    /// Sometimes, this code block doesn't exist. Sometimes, it contains suggested
    /// fixes/advice. This information is purely superfluous.
    pub suggestion: Vec<String>,

    /// The list of line numbers (in the analyzed file) that clang-tidy suggested fixes for.
    pub fixed_lines: Vec<u32>,

    /// Why the diagnostic's fix was not applied: it also changes another file where it
    /// cannot be applied (eg. a header that is not one of the analyzed files).
    ///
    /// Half a fix often breaks the code (eg. a function's definition that no longer
    /// matches its declaration), so no part of such a fix is applied. Users have to
    /// apply the fix themselves, so this is mentioned in the thread comment and PR review.
    pub skipped_fixes: Vec<SkippedFix>,
}

/// A clang-tidy fix that was not applied, because it also changes another file
/// where it cannot be applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedFix {
    /// The other file's path (relative to the repository root, if possible).
    pub file: String,
    /// Why the fix cannot be applied to the other file.
    pub reason: String,
}

impl SkippedFix {
    /// Describe the skipped fix in a sentence (in markdown).
    pub fn describe(&self) -> String {
        format!(
            "This fix was not applied because it also changes `{}`, and {}.",
            self.file, self.reason
        )
    }
}

/// The URL to clang-tidy's documentation.
pub const CLANG_TIDY_URL: &str = "https://clang.llvm.org/extra/clang-tidy/";

/// The URL to clang's reference of compiler diagnostics (warning flags).
pub const CLANG_DIAGNOSTICS_URL: &str = "https://clang.llvm.org/docs/DiagnosticsReference.html";

impl TidyNotification {
    /// Get the URL of the documentation page for [`Self::diagnostic`].
    ///
    /// For clang-tidy checks, this is the check's page in [clang-tidy's documentation](CLANG_TIDY_URL).
    /// For compiler diagnostics (`clang-diagnostic-*`), this is the warning flag's entry in
    /// [clang's diagnostics reference](CLANG_DIAGNOSTICS_URL).
    ///
    /// Returns [`None`] for compiler errors (`clang-diagnostic-error`) because they are not
    /// associated with a warning flag.
    pub fn diagnostic_url(&self) -> Option<String> {
        if let Some(flag) = self.diagnostic.strip_prefix("clang-diagnostic-") {
            return if flag == "error" || flag.is_empty() {
                None
            } else {
                // The reference's anchors are the lower-case flag (`-W<flag>`) with each run
                // of other characters than letters and digits replaced by one `-`, and none
                // at the end (eg `#wc-11-narrowing` for `-Wc++11-narrowing`, `#weffc`
                // for `-Weffc++`).
                let mut anchor = String::with_capacity(flag.len() + 1);
                anchor.push('w');
                for c in flag.chars() {
                    if c.is_ascii_alphanumeric() {
                        anchor.push(c.to_ascii_lowercase());
                    } else if !anchor.ends_with('-') {
                        anchor.push('-');
                    }
                }
                let anchor = anchor.trim_end_matches('-');
                Some(format!("{CLANG_DIAGNOSTICS_URL}#{anchor}"))
            };
        }
        let (category, name) = if self.diagnostic.starts_with("clang-analyzer-") {
            self.diagnostic
                .strip_prefix("clang-analyzer-")
                .map(|n| ("clang-analyzer", n))
        } else {
            self.diagnostic.split_once('-')
        }?;
        // In production, both category and name should be non-empty strings.
        // Clang does not actually have a diagnostic name whose category or name is empty.
        debug_assert!(!category.is_empty() && !name.is_empty());
        Some(format!("{CLANG_TIDY_URL}checks/{category}/{name}.html"))
    }

    /// Get a markdown-formatted link to the documentation page for [`Self::diagnostic`].
    pub fn diagnostic_link(&self) -> String {
        match self.diagnostic_url() {
            Some(url) => format!("[{}]({url})", self.diagnostic),
            None => self.diagnostic.clone(),
        }
    }
}

/// The heading of a review suggestion that no clang-tidy note fixes.
///
/// Such a suggestion only has changes from clang-format.
pub(crate) const FORMAT_SUGGESTION_HEADING: &str = "**clang-format** suggests this formatting.\n";

impl TidyNotification {
    /// Describe this notification in a PR review comment (in markdown).
    ///
    /// The comment is shown under the line it is about,
    /// so the file name and line number are left out:
    /// a line with the severity and the linked diagnostic name, then the rationale,
    /// then the parts of the fix that were not applied (if any).
    pub(crate) fn review_text(&self) -> String {
        let (mark, severity) = match self.severity.as_str() {
            "error" => (Status::Failed.small_mark(), String::from("Error")),
            "warning" => (Status::Warned.small_mark(), String::from("Warning")),
            other => {
                let mut chars = other.chars();
                let word = chars
                    .next()
                    .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
                    .unwrap_or_default();
                (String::from("ℹ"), word)
            }
        };
        let mut text = format!(
            "{mark} **{severity}**: {}\n\n{}\n",
            self.diagnostic_link(),
            markdown::escape(&self.rationale)
        );
        for skipped in &self.skipped_fixes {
            text.push_str(&format!(
                "\n{} {}\n",
                Status::Warned.small_mark(),
                skipped.describe()
            ));
        }
        text
    }
}

/// A struct to hold notification from clang-tidy about a single file
#[derive(Debug, Clone, Default)]
pub struct TidyAdvice {
    /// A list of notifications parsed from clang-tidy stdout.
    pub notes: Vec<TidyNotification>,

    /// Is `true` if clang-tidy did not analyze the file (see [`tidy_failure()`]).
    ///
    /// Such a file has no [`TidyAdvice::notes`], but it still counts as a failed
    /// clang-tidy check, so an out-of-date or empty compilation database (or a
    /// `.clang-tidy` file that cannot be parsed) does not pass silently.
    pub failed: bool,
}

impl TidyAdvice {
    pub(crate) fn get_suggestion_help(&self, start_line: u32, end_line: u32) -> String {
        let mut diagnostics = vec![];
        for note in &self.notes {
            // A fix can change more than one line of the same hunk.
            // Describe the note once, not once per fixed line.
            if note
                .fixed_lines
                .iter()
                .any(|fixed_line| (start_line..=end_line).contains(fixed_line))
            {
                diagnostics.push(note.review_text());
            }
        }
        if diagnostics.is_empty() {
            return FORMAT_SUGGESTION_HEADING.to_string();
        }
        diagnostics.join("\n")
    }
}

/// A regex pattern to capture the clang-tidy note header.
///
/// The last group is the first name in the closing brackets. Names of clang's own
/// diagnostics can hold other characters than letters, digits, `-` and `.`
/// (eg `clang-diagnostic-c++11-narrowing` or `clang-diagnostic-#warnings`).
/// Other names that follow (aliases of the check or `-warnings-as-errors`) are left out.
const NOTE_HEADER: &str = r"^(.+):(\d+):(\d+):\s(\w+):(.*)\[([^\]\s,]+),?[^\]]*\]$";

/// A regex pattern to match ANSI color codes.
///
/// clang-tidy emits them even when piped if `.clang-tidy` sets `UseColor: true`.
const ANSI_ESCAPE: &str = r"\x1b\[[0-9;]*m";

/// Parses clang-tidy stdout.
///
/// Here it helps to have the JSON database deserialized for normalizing paths present
/// in the notifications.
fn parse_tidy_output(
    tidy_stdout: &[u8],
    database_json: &Option<Vec<CompilationUnit>>,
    repo_root: &Path,
) -> Result<Vec<TidyNotification>, ClangCaptureError> {
    let note_header = Regex::new(NOTE_HEADER)?;
    let ansi_escape = Regex::new(ANSI_ESCAPE)?;
    let mut notification = None;
    let mut result = Vec::new();
    for line in String::from_utf8(tidy_stdout.to_vec())
        .map_err(|e| ClangCaptureError::NonUtf8Output {
            task: "convert clang-tidy stdout".to_string(),
            source: e,
        })?
        .lines()
    {
        let line = ansi_escape.replace_all(line, "");
        if let Some(captured) = note_header.captures(&line) {
            // First check that the diagnostic name is a actual diagnostic name.
            // Sometimes clang-tidy uses square brackets to enclose additional context
            // about the diagnostic rationale. For example: '[with auto = typename ...]'
            // We need to ignore such cases as they do not start a diagnostic report.
            if captured
                .get(6)
                .is_some_and(|diag| !diag.as_str().contains(' ') && diag.as_str().contains('-'))
            {
                // starting a new TidyNotification; store the previous one (if any) to results
                if let Some(note) = notification {
                    result.push(note);
                }

                // normalize the filename path and try to make it relative to the repo root
                let mut filename = PathBuf::from(&captured[1]);
                // if database was given try to use that first
                if let Some(db_json) = &database_json {
                    let mut found_unit = false;
                    for unit in db_json {
                        let unit_path =
                            PathBuf::from_iter([unit.directory.as_str(), unit.file.as_str()]);
                        // clang-tidy may report the path as it is written in the database
                        // (relative to the unit's directory) or joined with the directory.
                        if unit_path == filename || Path::new(&unit.file) == filename {
                            filename =
                                normalize_path(&PathBuf::from_iter([&unit.directory, &unit.file]));
                            found_unit = true;
                            break;
                        }
                    }
                    if !found_unit {
                        // file was not a named unit in the database (eg. a header);
                        // clang-tidy reports it relative to the unit's directory if the
                        // unit's own path is relative (eg. in a database from Meson).
                        // Otherwise, assume the path is relative to working directory.
                        let base = db_json
                            .iter()
                            .map(|unit| Path::new(&unit.directory))
                            .find(|dir| dir.join(&filename).exists())
                            .unwrap_or(repo_root);
                        filename = normalize_path(&base.join(&filename));
                    }
                } else {
                    // still need to normalize the relative path despite missing database info.
                    // let's assume the file is relative to current working directory.
                    filename = normalize_path(&PathBuf::from_iter([repo_root, &filename]));
                }

                if filename.is_absolute()
                    && let Ok(file_n) = filename.strip_prefix(repo_root)
                {
                    // if this filename can't be made into a relative path, then it is
                    // likely not a member of the project's sources (ie /usr/include/stdio.h)
                    filename = file_n.to_path_buf();
                }

                notification = Some(TidyNotification {
                    filename: filename.to_string_lossy().to_string().replace('\\', "/"),
                    line: captured[2].parse()?,
                    cols: captured[3].parse()?,
                    severity: String::from(&captured[4]),
                    rationale: String::from(&captured[5]).trim().to_string(),
                    diagnostic: String::from(&captured[6]),
                    suggestion: Vec::new(),
                    fixed_lines: Vec::new(),
                    skipped_fixes: vec![],
                });
            }
        } else if let Some(note) = &mut notification {
            // append lines of code that are part of
            // the previous line's notification
            note.suggestion.push(line.into_owned());
        }
    }
    if let Some(note) = notification {
        result.push(note);
    }
    Ok(result)
}

/// Get the units of `file` from the compilation database, if it has any.
///
/// Relative paths in clang-tidy's output belong to the build directory of these units.
/// Other units can have a file of the same name in their own build directory.
fn units_of_file(file: &Path, clang_params: &ClangParams) -> Option<Vec<CompilationUnit>> {
    let repo_root = std::path::absolute(&clang_params.repo_root).ok()?;
    let target = normalize_path(&repo_root.join(file));
    let units: Vec<_> = clang_params
        .database_json
        .iter()
        .flatten()
        .filter(|unit| normalize_path(&Path::new(&unit.directory).join(&unit.file)) == target)
        .cloned()
        .collect();
    (!units.is_empty()).then_some(units)
}

/// Get a total count of clang-tidy advice from the given list of [FileObj]s.
pub fn tally_tidy_advice(files: &[Arc<Mutex<FileObj>>]) -> Result<u64, String> {
    let mut total = 0;
    for file in files {
        let file = file.lock().map_err(|e| e.to_string())?;
        if let Some(advice) = &file.tidy_advice {
            if advice.failed {
                total += 1;
            }
            for tidy_note in &advice.notes {
                let file_path = PathBuf::from(&tidy_note.filename);
                if file_path == file.name {
                    total += 1;
                }
            }
        }
    }
    Ok(total)
}

/// The YAML document that clang-tidy writes with `--export-fixes`.
///
/// Only the fields needed to apply fixes are deserialized.
#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "PascalCase")]
struct ExportedFixes {
    #[serde(default)]
    diagnostics: Vec<ExportedDiagnostic>,
}

/// A single diagnostic in [`ExportedFixes`].
#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
struct ExportedDiagnostic {
    diagnostic_name: String,
    diagnostic_message: ExportedMessage,

    /// The directory that relative paths in this diagnostic are relative to.
    ///
    /// clang-tidy analyzes one translation unit per invocation,
    /// so this is the same for every diagnostic in one [`ExportedFixes`].
    /// If missing, paths are resolved from clang-tidy's working directory.
    #[serde(default)]
    build_directory: String,
}

/// The location and fixes of an [`ExportedDiagnostic`].
#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "PascalCase")]
struct ExportedMessage {
    #[serde(default)]
    message: String,
    #[serde(default)]
    file_path: String,
    #[serde(default)]
    file_offset: usize,
    #[serde(default)]
    replacements: Vec<ExportedReplacement>,
}

/// A single text replacement in an [`ExportedMessage`].
#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
struct ExportedReplacement {
    file_path: String,
    offset: usize,
    length: usize,
    #[serde(default)]
    replacement_text: String,
}

/// Resolves the paths in [`ExportedFixes`] and compares them to the analyzed file.
struct FixPaths<'a> {
    /// The absolute, normalized path to the analyzed file.
    target: &'a Path,
    /// The canonical path to the analyzed file, used when a lexical comparison fails
    /// (eg. because of symbolic links).
    canonical_target: Option<PathBuf>,
    /// clang-tidy's working directory (absolute).
    working_dir: &'a Path,
    /// Results of [`Self::other_file()`], keyed by the paths given to it.
    cache: HashMap<(&'a str, &'a str), Option<PathBuf>>,
}

impl<'a> FixPaths<'a> {
    fn new(target: &'a Path, working_dir: &'a Path) -> Self {
        Self {
            target,
            canonical_target: fs::canonicalize(target).ok(),
            working_dir,
            cache: HashMap::new(),
        }
    }

    /// Get the absolute, normalized path of a `path` reported by clang-tidy.
    fn resolve(&self, build_dir: &str, path: &str) -> PathBuf {
        let base = if build_dir.is_empty() {
            self.working_dir
        } else {
            Path::new(build_dir)
        };
        normalize_path(&base.join(path))
    }

    /// Get the resolved `path` (reported by clang-tidy) if it is not the analyzed file.
    ///
    /// Returns [`None`] if the `path` is the analyzed file.
    fn other_file(&mut self, build_dir: &'a str, path: &'a str) -> Option<PathBuf> {
        if let Some(result) = self.cache.get(&(build_dir, path)) {
            return result.clone();
        }
        let resolved = self.resolve(build_dir, path);
        let is_target = resolved == self.target
            || self
                .canonical_target
                .as_ref()
                .is_some_and(|target| fs::canonicalize(&resolved).is_ok_and(|p| p == *target));
        let result = (!is_target).then_some(resolved);
        self.cache.insert((build_dir, path), result.clone());
        result
    }
}

/// Convert a byte `offset` in `content` into a 1-based line number.
fn offset_to_line(content: &[u8], offset: usize) -> u32 {
    let end = offset.min(content.len());
    content[..end].iter().filter(|b| **b == b'\n').count() as u32 + 1
}

/// Apply the clang-tidy `fixes` that pertain to the analyzed file onto its `content`.
///
/// Fixes for any other file (eg. a header declaring a function defined in the analyzed
/// file) are not applied here, so nothing outside the analyzed file is ever changed.
/// They are returned in [`TidyFixes::others`] instead, to be applied (if allowed)
/// after all files are analyzed; see [`other_files::apply_other_file_fixes()`].
///
/// Each diagnostic's `fixed_lines` (in the original `content`) are recorded in the
/// matching `notes`, and in [`TidyFixes::fixed`] (in case the fix is not applied after all).
fn apply_fixes<'a>(
    fixes: &'a ExportedFixes,
    paths: &mut FixPaths<'a>,
    content: &[u8],
    notes: &mut [TidyNotification],
    logs: &mut Vec<(log::Level, String)>,
) -> (Vec<u8>, TidyFixes) {
    let mut tidy_fixes = TidyFixes::default();
    // the diagnostics whose fix is not applied at all
    let mut dropped = vec![];
    for (id, diag) in fixes.diagnostics.iter().enumerate() {
        if let Some(supplier) = pointee_fix_supplier(diag, &fixes.diagnostics) {
            logs.push((
                log::Level::Info,
                format!(
                    "Skipping the fix of {} that readability-non-const-parameter also makes: {}",
                    diag.diagnostic_name, diag.diagnostic_message.message,
                ),
            ));
            // readability-non-const-parameter inserts its `const` where this diagnostic points,
            // so this diagnostic is fixed (on that line) too.
            let own_line = paths
                .other_file(&diag.build_directory, &diag.diagnostic_message.file_path)
                .is_none()
                .then(|| offset_to_line(content, diag.diagnostic_message.file_offset));
            if let Some(line) = own_line
                && let Some(note) = find_note(diag, paths, content, notes)
            {
                if !note.fixed_lines.contains(&line) {
                    note.fixed_lines.push(line);
                }
                // only if the other fix is applied
                tidy_fixes.fixed.push(FixedLine::new(supplier, note, line));
            }
            continue;
        }
        let first_other = tidy_fixes.others.len();
        let Some(fixed_lines) =
            collect_diagnostic_fixes(id, diag, paths, content, &mut tidy_fixes, logs)
        else {
            // a diagnostic that borrows this fix (see above) is not fixed either
            dropped.push(id);
            continue;
        };
        let other_fixes = &mut tidy_fixes.others[first_other..];
        if fixed_lines.is_empty() && other_fixes.is_empty() {
            continue;
        }
        let Some(note) = find_note(diag, paths, content, notes) else {
            continue;
        };
        for line in fixed_lines {
            if !note.fixed_lines.contains(&line) {
                note.fixed_lines.push(line);
            }
            tidy_fixes.fixed.push(FixedLine::new(id, note, line));
        }
        for fix in other_fixes {
            // the fixed lines in the other file are recorded once the fix is applied
            fix.note = Some(TidyNotification {
                fixed_lines: vec![],
                ..note.clone()
            });
        }
    }
    // A fix that would be skipped because it overlaps another fix is not applied at all,
    // so no part of it changes another file. clang-tidy already discards conflicting
    // fixes before exporting them, so this is only a safeguard.
    let own = tidy_fixes.own.iter().map(|(_, r)| r).collect::<Vec<_>>();
    let mut overlapping = arrange(&own, content.len())
        .into_iter()
        .filter(|(_, verdict)| *verdict == Verdict::Overlaps)
        .map(|(index, _)| tidy_fixes.own[index].0)
        .collect::<Vec<_>>();
    overlapping.sort_unstable();
    overlapping.dedup();
    for id in &overlapping {
        logs.push((
            log::Level::Warn,
            format!(
                "Skipping the fix for {} because it overlaps another fix in {}",
                fixes.diagnostics[*id].diagnostic_name,
                paths.target.to_string_lossy(),
            ),
        ));
    }
    dropped.extend(overlapping);
    if !dropped.is_empty() {
        tidy_fixes.drop_diagnostics(&dropped, notes);
    }
    let own = tidy_fixes
        .own
        .iter()
        .map(|(_, r)| r.clone())
        .collect::<Vec<_>>();
    let patched = patch_content(content, &own, paths.target, logs);
    (patched, tidy_fixes)
}

/// Is `diag` a misc-const-correctness fix that a readability-non-const-parameter fix
/// (in `all`) also makes?
///
/// Returns the index (in `all`) of the readability-non-const-parameter diagnostic
/// that makes the same fix.
///
/// For a pointer parameter that is only read, both checks make what it points to
/// `const`: misc-const-correctness as `int const *p` and readability-non-const-parameter
/// as `const int *p`. Applying both makes `const int const *p`, which GCC rejects
/// (duplicate `const`). The fix of readability-non-const-parameter is kept,
/// because it also fixes every other declaration of the function, and it does not
/// change a macro that the parameter's type uses (eg. `int PTR p`).
///
/// Both diagnostics are about the same parameter if readability-non-const-parameter
/// inserts `const` where the misc-const-correctness diagnostic points
/// (the start of that parameter's declaration).
fn pointee_fix_supplier(diag: &ExportedDiagnostic, all: &[ExportedDiagnostic]) -> Option<usize> {
    let msg = &diag.diagnostic_message;
    if diag.diagnostic_name != "misc-const-correctness"
        || !msg.message.starts_with("pointee of variable ")
        || msg.replacements.is_empty()
    {
        return None;
    }
    all.iter().position(|other| {
        other.diagnostic_name == "readability-non-const-parameter"
            && other.diagnostic_message.replacements.iter().any(|fix| {
                fix.file_path == msg.file_path
                    && fix.offset == msg.file_offset
                    && fix.length == 0
                    && fix.replacement_text.trim() == "const"
            })
    })
}

/// Sort the replacements of one `diag` into [`TidyFixes::own`] or [`TidyFixes::others`].
///
/// The `id` identifies the diagnostic in the [`TidyFixes`].
///
/// Returns the lines (in the analyzed file's `content`) that this diagnostic fixes.
/// Returns [`None`] if a replacement is out of bounds of the analyzed file;
/// then no part of the diagnostic's fix is kept, because half a fix can break the code.
fn collect_diagnostic_fixes<'a>(
    id: usize,
    diag: &'a ExportedDiagnostic,
    paths: &mut FixPaths<'a>,
    content: &[u8],
    tidy_fixes: &mut TidyFixes,
    logs: &mut Vec<(log::Level, String)>,
) -> Option<Vec<u32>> {
    let build_dir = diag.build_directory.as_str();
    let mut fixed_lines = vec![];
    let (mut own, mut others) = (vec![], vec![]);
    for replacement in &diag.diagnostic_message.replacements {
        if let Some(other) = paths.other_file(build_dir, &replacement.file_path) {
            others.push(OtherFileFix {
                path: other,
                diagnostic: diag.diagnostic_name.clone(),
                id,
                replacement: Replacement::from(replacement),
                note: None,
            });
        } else if replacement
            .offset
            .checked_add(replacement.length)
            .is_some_and(|end| end <= content.len())
        {
            let line = offset_to_line(content, replacement.offset);
            if !fixed_lines.contains(&line) {
                fixed_lines.push(line);
            }
            own.push((id, Replacement::from(replacement)));
        } else {
            logs.push((
                log::Level::Warn,
                format!(
                    "Skipping the fix for {} because a part of it is out of bounds of {}: \
                    {replacement:?}",
                    diag.diagnostic_name,
                    paths.target.to_string_lossy(),
                ),
            ));
            return None;
        }
    }
    tidy_fixes.own.extend(own);
    tidy_fixes.others.extend(others);
    Some(fixed_lines)
}

/// Find the notification (parsed from stdout) that matches a `diag`.
fn find_note<'a, 'n>(
    diag: &'a ExportedDiagnostic,
    paths: &mut FixPaths<'a>,
    content: &[u8],
    notes: &'n mut [TidyNotification],
) -> Option<&'n mut TidyNotification> {
    let msg = &diag.diagnostic_message;
    let (diag_path, diag_line) = match paths.other_file(&diag.build_directory, &msg.file_path) {
        None => (
            paths.target.to_path_buf(),
            Some(offset_to_line(content, msg.file_offset)),
        ),
        Some(other) => {
            let line = fs::read(&other)
                .ok()
                .map(|c| offset_to_line(&c, msg.file_offset));
            (other, line)
        }
    };
    notes.iter_mut().find(|note| {
        note.diagnostic == diag.diagnostic_name
            && Some(note.line) == diag_line
            && diag_path.ends_with(&note.filename)
    })
}

/// Apply the given `replacements` onto a file's original `content`,
/// the way `clang-tidy --fix` does.
///
/// The `replacements` are applied in their given order (clang-tidy's order),
/// except that they are sorted by offset (an insertion before a replacement at the same
/// offset). So, when several fixes insert text at the same offset, every text is
/// inserted, in clang-tidy's order (eg. a `}` for each of the nested `if` statements
/// that readability-braces-around-statements adds braces to). An identical replacement
/// of text is only applied once. A replacement that overlaps another is not applied.
///
/// Afterward, the separators that the applied fixes left behind are removed
/// (see [`cleanup::cleanup_traced()`]).
///
/// The `file` is only used in log messages.
pub(super) fn patch_content(
    content: &[u8],
    replacements: &[Replacement],
    file: &Path,
    logs: &mut Vec<(log::Level, String)>,
) -> Vec<u8> {
    patch_content_traced(content, replacements, file, logs).0
}

/// A separator that was removed after the fixes were applied
/// (see [`patch_content_traced()`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RemovedSeparator {
    /// Where the separator is in the original content (a byte offset).
    pub offset: usize,
    /// The other bytes (not whitespace) of the original content that were removed with
    /// the separator, eg. a comment between it and the next removed separator.
    pub with: Vec<usize>,
    /// The indices (in the given replacements) of the applied fixes next to it.
    pub next_to: Vec<usize>,
}

/// Like [`patch_content()`], but also returns the separators that were removed
/// after the fixes were applied.
pub(super) fn patch_content_traced(
    content: &[u8],
    replacements: &[Replacement],
    file: &Path,
    logs: &mut Vec<(log::Level, String)>,
) -> (Vec<u8>, Vec<RemovedSeparator>) {
    let replacements = replacements.iter().collect::<Vec<_>>();
    let mut patched = Vec::with_capacity(content.len());
    // the ranges of the applied fixes' text in `patched`
    let mut edits = vec![];
    // the index (in `replacements`) of each item in `edits`
    let mut applied = vec![];
    let mut cursor = 0;
    for (index, verdict) in arrange(&replacements, content.len()) {
        let replacement = replacements[index];
        match verdict {
            Verdict::Duplicate => {}
            Verdict::OutOfBounds => logs.push((
                log::Level::Warn,
                format!(
                    "Skipping a fix that is out of bounds of {}: {replacement:?}",
                    file.to_string_lossy(),
                ),
            )),
            Verdict::Overlaps => logs.push((
                log::Level::Warn,
                format!(
                    "Skipping a fix that overlaps another fix in {}: {replacement:?}",
                    file.to_string_lossy(),
                ),
            )),
            Verdict::Apply => {
                patched.extend_from_slice(&content[cursor..replacement.offset]);
                let start = patched.len();
                patched.extend_from_slice(replacement.text.as_bytes());
                edits.push(start..patched.len());
                applied.push(index);
                cursor = replacement.offset + replacement.length;
            }
        }
    }
    patched.extend_from_slice(&content[cursor..]);
    let (patched, removed) = cleanup::cleanup_traced(patched, &edits);
    // the offset in `content` of an offset in `patched`, and whether it is in a fix's text:
    // the text after the last fix before it is unchanged,
    // and a separator in a fix's text is where that fix is
    let original = |at: usize| {
        let before = edits.partition_point(|e| e.end <= at);
        if edits.get(before).is_some_and(|e| e.contains(&at)) {
            (replacements[applied[before]].offset, true)
        } else if let Some(last) = before.checked_sub(1) {
            let replacement = replacements[applied[last]];
            let offset = replacement.offset + replacement.length + (at - edits[last].end);
            (offset, false)
        } else {
            (at, false)
        }
    };
    let removed = removed
        .into_iter()
        .map(|separator| RemovedSeparator {
            offset: original(separator.offset).0,
            with: separator
                .with
                .into_iter()
                .filter_map(|at| match original(at) {
                    (offset, false) => Some(offset),
                    (_, true) => None,
                })
                .collect(),
            next_to: separator.edits.map(|edit| applied[edit]).collect(),
        })
        .collect();
    (patched, removed)
}

/// What [`patch_content()`] does with a replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Apply,
    /// The same replacement of text was just applied.
    Duplicate,
    OutOfBounds,
    /// The replacement overlaps a replacement that is applied.
    Overlaps,
}

/// Decide how [`patch_content()`] applies `replacements` to a file of `len` bytes.
///
/// Returns the indices of the `replacements` in the order they are applied, each
/// with its [`Verdict`].
fn arrange(replacements: &[&Replacement], len: usize) -> Vec<(usize, Verdict)> {
    let mut order = (0..replacements.len()).collect::<Vec<_>>();
    // a stable sort keeps clang-tidy's order of fixes at the same offset
    order.sort_by_key(|i| (replacements[*i].offset, replacements[*i].length > 0));
    let mut cursor = 0;
    let mut last: Option<&Replacement> = None;
    order
        .into_iter()
        .map(|index| {
            let replacement = replacements[index];
            let verdict = if replacement.length > 0 && last == Some(replacement) {
                Verdict::Duplicate
            } else if replacement
                .offset
                .checked_add(replacement.length)
                .is_none_or(|end| end > len)
            {
                Verdict::OutOfBounds
            } else if replacement.offset < cursor {
                Verdict::Overlaps
            } else {
                cursor = replacement.offset + replacement.length;
                last = Some(replacement);
                Verdict::Apply
            };
            (index, verdict)
        })
        .collect()
}

/// Write the `patched` content of a `file` to the cache.
///
/// Returns the path to the cached file.
pub(super) fn write_cache(
    clang_params: &ClangParams,
    file: &Path,
    patched: &[u8],
) -> Result<PathBuf, ClangCaptureError> {
    let cache_patch_path = clang_params.get_cache_path().join(file);
    fs::create_dir_all(
        cache_patch_path
            .parent()
            .ok_or(ClangCaptureError::UnknownCacheParentPath)?,
    )
    .map_err(ClangCaptureError::MkDirFailed)?;
    fs::write(&cache_patch_path, patched).map_err(|e| ClangCaptureError::WriteFileFailed {
        file_name: cache_patch_path.to_string_lossy().to_string(),
        source: e,
    })?;
    Ok(cache_patch_path)
}

/// The clang-tidy configuration for files that no `.clang-tidy` file applies to.
///
/// Without it, clang-tidy 22 and newer have no checks to run.
const RECOMMENDED_CONFIG: &str = include_str!("recommended.clang-tidy");

/// Does a `.clang-tidy` file apply to `file`?
///
/// Like clang-tidy, this looks in the file's folder and all of its parent folders, and
/// skips empty files.
fn has_tidy_config(file: &Path) -> bool {
    std::path::absolute(file).is_ok_and(|path| {
        path.ancestors().skip(1).any(|dir| {
            fs::metadata(dir.join(".clang-tidy")).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
        })
    })
}

/// Build the clang-tidy command that analyzes the given `file`.
///
/// clang-tidy exports its fixes to `fixes_path` instead of applying them.
///
/// If `list_headers` is true, clang-tidy also lists the opened headers on stderr
/// (see [`cache::LIST_HEADERS_ARG`]).
fn build_tidy_command(
    file: &FileObj,
    clang_params: &ClangParams,
    fixes_path: &Path,
    list_headers: bool,
) -> Result<Command, ClangCaptureError> {
    let cmd_path = clang_params
        .clang_tidy_command
        .as_ref()
        .ok_or(ClangCaptureError::ToolPathUnknown("clang-tidy"))?;
    let mut cmd = Command::new(cmd_path);
    cmd.current_dir(&clang_params.repo_root);
    let has_config = has_tidy_config(&clang_params.repo_root.join(&file.name));
    if clang_params.tidy_checks.is_empty() {
        if !has_config {
            cmd.arg(format!("--config={RECOMMENDED_CONFIG}"));
        }
    } else if has_config {
        cmd.args(["-checks", &clang_params.tidy_checks]);
    } else {
        // clang-tidy 21 and older run the Clang Static Analyzer checks by default, which
        // can take minutes for one file. Turn that default off; checks named after it
        // still count. This would also turn off those of a `.clang-tidy` file, hence
        // only without one.
        cmd.args([
            "-checks",
            &format!("-clang-analyzer-*,{}", clang_params.tidy_checks),
        ]);
    }
    if let Some(db) = &clang_params.database {
        cmd.args(["-p", &db.to_string_lossy()]);
    }
    for arg in &clang_params.extra_args {
        // Use `--extra-arg=...` syntax to prevent values getting
        // interpreted as a clang-tidy options.
        // At this point, values should already be split by
        // whitespace in `ClangParams::from(&cli)` via
        // `crate::cli::convert_extra_arg_val()`.
        cmd.arg(format!("--extra-arg={arg}").as_str());
    }
    let file_name = file.name.to_string_lossy();
    let ranges = file.get_ranges(&clang_params.lines_changed_only);
    if !ranges.is_empty() {
        let filter = format!(
            "[{{\"name\":{:?},\"lines\":{:?}}}]",
            file_name.replace('/', if OS == "windows" { "\\" } else { "/" }),
            ranges
                .iter()
                .map(|r| [r.start(), r.end()])
                .collect::<Vec<_>>()
        );
        cmd.args(["--line-filter", filter.as_str()]);
    }
    if list_headers {
        cmd.arg(cache::LIST_HEADERS_ARG);
    }
    cmd.arg("--export-fixes");
    cmd.arg(fixes_path);
    cmd.arg(tool_file_arg(&file.name));
    Ok(cmd)
}

/// Remove the file at `path`, if it exists.
fn remove_file_if_exists(path: &Path) -> Result<(), ClangCaptureError> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(ClangCaptureError::RemoveFileFailed {
                file_name: path.to_string_lossy().to_string(),
                source: e,
            })
        }
        _ => Ok(()),
    }
}

/// Read (and then remove) the fixes that clang-tidy exported to `fixes_path`.
///
/// clang-tidy does not write the file if there was nothing to report.
fn read_exported_fixes(fixes_path: &Path) -> Result<Option<String>, ClangCaptureError> {
    let yml = match fs::read_to_string(fixes_path) {
        Ok(yml) => yml,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(ClangCaptureError::ReadFileFailed {
                file_name: fixes_path.to_string_lossy().to_string(),
                source: e,
            });
        }
    };
    remove_file_if_exists(fixes_path)?;
    Ok(Some(yml))
}

/// Parse the fixes that clang-tidy exported to `fixes_path` (if any).
fn parse_exported_fixes(
    yml: Option<&str>,
    fixes_path: &Path,
) -> Result<ExportedFixes, ClangCaptureError> {
    let Some(yml) = yml else {
        return Ok(ExportedFixes::default());
    };
    // The parser's default budget (eg. 250,000 nodes) guards against untrusted input.
    // This file comes from clang-tidy, and a large TU (like an amalgamated source file)
    // can easily exceed that budget.
    let mut options = serde_saphyr::Options::default();
    options.budget = None;
    serde_saphyr::from_str_with_options(yml, options).map_err(|e| {
        ClangCaptureError::ParseFixesFailed {
            file_name: fixes_path.to_string_lossy().to_string(),
            source: Box::new(e),
        }
    })
}

/// Find out whether clang-tidy failed to analyze a file, from how it exited.
///
/// Returns the part of clang-tidy's `stderr` that explains the failure, or [`None`]
/// if clang-tidy analyzed the file.
///
/// clang-tidy exits with an error and reports nothing when it crashes, for example
/// when the compilation database names a build directory that does not exist
/// ("LLVM ERROR: Cannot chdir into ..."). It exits successfully but skips the file
/// when the compilation database has no entry to compile it with (for example an
/// empty `compile_commands.json`). Either way, the file was not checked.
///
/// clang-tidy also ignores a `.clang-tidy` file that it cannot parse, and then runs
/// with other checks (or none). The file was not checked as configured, however
/// clang-tidy exits.
///
/// A non-zero exit with notes is not a failure: clang-tidy also exits with an error
/// when it reports compiler errors. Neither is "no checks enabled", which is how a
/// `.clang-tidy` file turns clang-tidy off for some folders.
pub(crate) fn tidy_failure(
    success: bool,
    stderr: &str,
    notes: &[TidyNotification],
) -> Option<String> {
    let skipped = stderr.contains("Compile command not found.");
    let bad_config = stderr
        .lines()
        .any(|line| line.starts_with("Error parsing "));
    let crashed = !success
        && notes.is_empty()
        && !stderr
            .lines()
            .any(|line| line.trim() == "Error: no checks enabled.");
    if !skipped && !bad_config && !crashed {
        return None;
    }
    // Leave out a crash's stack dump. For a bad config, keep only what is wrong with
    // it, so that other messages cannot push that past the line limit.
    let reason = stderr
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .filter(|line| {
            !bad_config || line.starts_with("Error parsing ") || line.contains(".clang-tidy:")
        })
        .take_while(|line| {
            !line.starts_with("PLEASE submit a bug report") && !line.starts_with("Stack dump:")
        })
        .take(10)
        .collect::<Vec<_>>()
        .join("\n");
    Some(if reason.is_empty() {
        String::from("clang-tidy exited with an error and reported nothing")
    } else {
        reason
    })
}

/// Run clang-tidy on `file`.
///
/// Returns the run's results and clang-tidy's whole stderr (which lists the opened
/// headers if `list_headers` is true).
fn run_tidy_command(
    file: &FileObj,
    clang_params: &ClangParams,
    fixes_path: &Path,
    list_headers: bool,
    logs: &mut Vec<(log::Level, String)>,
) -> Result<(TidyRun, String), ClangCaptureError> {
    let file_name = file.name.to_string_lossy();
    let mut cmd = build_tidy_command(file, clang_params, fixes_path, list_headers)?;
    logs.push((
        log::Level::Info,
        format!(
            "Running \"{} {}\"",
            cmd.get_program().to_string_lossy(),
            cmd.get_args()
                .map(|x| x.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ")
                .replace(RECOMMENDED_CONFIG, "<recommended checks>")
        ),
    ));
    let output = cmd
        .output()
        .map_err(|e| ClangCaptureError::FailedToRunCommand {
            task: format!("execute clang-tidy on file {file_name}"),
            source: e,
        })?;
    // Read (and remove) the exported fixes even if clang-tidy failed.
    let fixes = read_exported_fixes(fixes_path)?;
    let raw_stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let stderr = if list_headers {
        cache::strip_header_list(&raw_stderr)
    } else {
        raw_stderr.clone()
    };
    let run = TidyRun {
        stdout: output.stdout,
        stderr,
        success: output.status.success(),
        fixes,
    };
    Ok((run, raw_stderr))
}

/// Run clang-tidy, then parse and return it's output.
///
/// clang-tidy is not allowed to modify any files.
/// Instead, its fixes are exported (`--export-fixes`), and only the fixes for the
/// analyzed file are applied to a copy of that file in the cache.
/// The fixes for other files are returned in [`TidyFixes::others`].
pub fn run_clang_tidy(
    file: &mut MutexGuard<FileObj>,
    clang_params: &ClangParams,
) -> Result<(Vec<(log::Level, String)>, TidyFixes), ClangCaptureError> {
    let file_name = file.name.to_string_lossy().to_string();
    // Taken before the file is read, so that the cache can tell if the file changed
    // while it was checked.
    let started = std::time::SystemTime::now();
    let repo_file_path = clang_params.repo_root.join(&file.name);
    let original_content =
        fs::read(&repo_file_path).map_err(|e| ClangCaptureError::ReadFileFailed {
            file_name: file_name.clone(),
            source: e,
        })?;
    let cache_patch_path = clang_params.get_cache_path().join(&file.name);
    fs::create_dir_all(
        cache_patch_path
            .parent()
            .ok_or(ClangCaptureError::UnknownCacheParentPath)?,
    )
    .map_err(ClangCaptureError::MkDirFailed)?;
    // clang-tidy runs from the repo root, so give it an absolute path.
    let mut fixes_path = std::path::absolute(&cache_patch_path)
        .map_err(ClangCaptureError::UnknownWorkingDirectory)?
        .into_os_string();
    // Another cpp-linter process may check the same file at the same time (eg. a git hook
    // and an editor); a shared fixes file would let one process read (and remove) the
    // other's fixes, and the cache would keep the wrong result.
    fixes_path.push(format!(".{}.fixes.yml", std::process::id()));
    let fixes_path = PathBuf::from(fixes_path);
    // Don't let a stale file from a previous run get used.
    remove_file_if_exists(&fixes_path)?;

    let cache = TidyCache::new(
        file,
        clang_params,
        &build_tidy_command(file, clang_params, &fixes_path, false)?,
        &original_content,
    );
    let mut logs = vec![];
    let mut fresh = None;
    let run = match cache.as_ref().and_then(TidyCache::load) {
        Some(run) => {
            logs.push((
                log::Level::Info,
                format!("Using cached clang-tidy results for {file_name}"),
            ));
            run
        }
        None => {
            let (run, raw_stderr) =
                run_tidy_command(file, clang_params, &fixes_path, cache.is_some(), &mut logs)?;
            fresh = Some((raw_stderr, started));
            run
        }
    };
    logs.push((
        log::Level::Debug,
        format!(
            "Output from clang-tidy:\n{}",
            String::from_utf8_lossy(&run.stdout)
        ),
    ));
    if !run.stderr.is_empty() {
        logs.push((
            log::Level::Debug,
            format!("clang-tidy made the following summary:\n{}", run.stderr),
        ));
    }

    let own_units = units_of_file(&file.name, clang_params);
    let database_json = if own_units.is_some() {
        &own_units
    } else {
        &clang_params.database_json
    };
    let mut notes = parse_tidy_output(&run.stdout, database_json, &clang_params.repo_root)?;
    if let Some(reason) = tidy_failure(run.success, &run.stderr, &notes) {
        logs.push((
            log::Level::Warn,
            format!(
                "clang-tidy did not analyze {file_name}; counting it as a failed check:\n{reason}"
            ),
        ));
        file.tidy_advice = Some(TidyAdvice {
            failed: true,
            ..Default::default()
        });
        return Ok((logs, TidyFixes::default()));
    }

    // Feedback only shows notes about `file` itself, so mention here that a header it
    // includes does not compile. After such an error, clang-tidy misses findings in
    // `file` or reports false ones.
    if let Some(error) = notes.iter().find(|note| {
        note.diagnostic == "clang-diagnostic-error" && Path::new(&note.filename) != file.name
    }) {
        logs.push((
            log::Level::Warn,
            format!(
                "clang-tidy could not compile {file_name}, so its findings may be wrong or missing:\n{}:{}:{}: error: {}",
                error.filename, error.line, error.cols, error.rationale
            ),
        ));
    }

    let fixes = parse_exported_fixes(run.fixes.as_deref(), &fixes_path)?;
    // A missing file (eg. a header that is not generated yet) is not in the list of
    // opened headers, so these results could not be checked later.
    let missing_file = notes.iter().any(|note| {
        note.diagnostic == "clang-diagnostic-error" && note.rationale.ends_with("not found")
    });
    if let (Some(cache), Some((raw_stderr, started))) = (&cache, fresh)
        && !missing_file
        && let Err(reason) = cache.store(&run, &raw_stderr, started)
    {
        logs.push((
            log::Level::Debug,
            format!("Did not cache the clang-tidy results for {file_name}: {reason}"),
        ));
    }
    let working_dir = std::path::absolute(&clang_params.repo_root)
        .map_err(ClangCaptureError::UnknownWorkingDirectory)?;
    let target = normalize_path(&working_dir.join(&file.name));
    let mut paths = FixPaths::new(&target, &working_dir);
    let (patched, tidy_fixes) =
        apply_fixes(&fixes, &mut paths, &original_content, &mut notes, &mut logs);
    if clang_params.gen_patch {
        file.patched_path = Some(write_cache(clang_params, &file.name, &patched)?);
    }
    file.tidy_advice = Some(TidyAdvice {
        notes,
        failed: false,
    });
    Ok((logs, tidy_fixes))
}

#[cfg(test)]
mod test;
