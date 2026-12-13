//! A module to hold all common file system functionality.

use std::{
    fmt::Debug,
    fs,
    io::Write,
    num::NonZeroU32,
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

use gix_imara_diff::{
    BasicLineDiffPrinter, Diff, Hunk, InternedInput, UnifiedDiffConfig, UnifiedDiffPrinter,
};
use sha2::{Digest, Sha256};

use crate::{
    clang_tools::{
        DiffContents, ReviewComments, Suggestion,
        clang_format::FormatAdvice,
        clang_tidy::{FORMAT_SUGGESTION_HEADING, TidyAdvice},
    },
    cli::LinesChangedOnly,
    error::FileObjError,
};

/// Replace the contents of the file at `path` (or of the file a symlink at `path` points to).
///
/// The contents are written to a temporary file next to it first, which then replaces
/// it, so a failed write (eg. a full disk) leaves the file as it was.
/// A read-only file is not replaced.
fn write_atomically(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let target = fs::canonicalize(path)?;
    let permissions = fs::metadata(&target)?.permissions();
    if permissions.readonly() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "the file is read-only",
        ));
    }
    let mut tmp = target.clone().into_os_string();
    tmp.push(format!(".{}.cpp-linter.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let mut options = fs::OpenOptions::new();
    // never reuse (or follow a symlink at) an existing path
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // only the owner can read it until it has the file's own permissions
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    let result = file
        .write_all(contents)
        .and_then(|_| {
            drop(file);
            fs::set_permissions(&tmp, permissions)
        })
        .and_then(|_| fs::rename(&tmp, &target));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// A structure to represent a file's path and line changes.
#[derive(Debug, Clone)]
pub struct FileObj {
    /// The path to the file.
    pub name: PathBuf,

    /// The list of lines with additions.
    pub added_lines: Vec<u32>,

    /// The list of ranges that span only lines with additions.
    pub added_ranges: Vec<RangeInclusive<u32>>,

    /// The list of ranges that span the lines present in diff chunks.
    pub diff_chunks: Vec<RangeInclusive<u32>>,

    /// The collection of clang-format advice for this file.
    pub format_advice: Option<FormatAdvice>,

    /// The collection of clang-format advice for this file.
    pub tidy_advice: Option<TidyAdvice>,

    /// A path to a cached file with all/any patches applied.
    pub(crate) patched_path: Option<PathBuf>,

    /// A SHA-256 digest of the file's contents when the analysis started.
    ///
    /// [`FileObj::apply_fixes()`] refuses to write the fixes if the file has changed since,
    /// because the fixes were made for the old contents.
    pub(crate) analyzed_digest: Option<[u8; 32]>,
}

impl FileObj {
    /// Instantiate a rudimentary object with only file name information.
    ///
    /// To instantiate an object with line information, use [`FileObj::from`].
    pub fn new(name: PathBuf) -> Self {
        FileObj {
            name,
            added_lines: Vec::<u32>::new(),
            added_ranges: Vec::<RangeInclusive<u32>>::new(),
            diff_chunks: Vec::<RangeInclusive<u32>>::new(),
            format_advice: None,
            tidy_advice: None,
            patched_path: None,
            analyzed_digest: None,
        }
    }

    /// Instantiate an object with file name and changed lines information.
    pub fn from(
        name: PathBuf,
        added_lines: Vec<u32>,
        diff_chunks: Vec<RangeInclusive<u32>>,
    ) -> Self {
        // filter out any line numbers that are 0 since line numbers are always 1-indexed in diffs
        let added_lines: Vec<NonZeroU32> = added_lines
            .into_iter()
            .filter_map(NonZeroU32::new)
            .collect();
        let added_ranges = FileObj::consolidate_numbers_to_ranges(&added_lines);
        FileObj {
            name,
            added_lines: added_lines.into_iter().map(|v| v.get()).collect(),
            added_ranges,
            diff_chunks,
            format_advice: None,
            tidy_advice: None,
            patched_path: None,
            analyzed_digest: None,
        }
    }

    /// A helper function to consolidate a [Vec<u32>] of line numbers into a
    /// [Vec<RangeInclusive<u32>>] in which each range describes the beginning and
    /// ending of a group of consecutive line numbers.
    fn consolidate_numbers_to_ranges(lines: &[NonZeroU32]) -> Vec<RangeInclusive<u32>> {
        let mut ranges: Vec<RangeInclusive<u32>> = Vec::new();
        let mut line_iter = lines.iter().enumerate();
        let mut range_start = match line_iter.next() {
            Some((_, number)) => number.get(),
            None => return ranges, // return empty vector if no lines
        };
        // lines.len() cannot be 0 at this point
        let last_index = lines.len() - 1;
        if last_index == 0 {
            // Single element case: push range and return
            ranges.push(RangeInclusive::new(range_start, range_start));
            return ranges;
        }
        for (index, number) in line_iter {
            // use let chain to avoid repeated lookup of lines[index - 1].
            // should always yield some value since we entered the for loop at index 1.
            if let Some(prev_line) = lines.get(index - 1)
                && number.get() - 1 != prev_line.get()
            {
                ranges.push(RangeInclusive::new(range_start, prev_line.get()));
                range_start = number.get();
            }
            if index == last_index {
                ranges.push(RangeInclusive::new(range_start, number.get()));
            }
        }
        ranges
    }

    /// Get the list of line ranges to consider based on the given
    /// [`LinesChangedOnly`] configuration.
    pub fn get_ranges(&self, lines_changed_only: &LinesChangedOnly) -> Vec<RangeInclusive<u32>> {
        match lines_changed_only {
            LinesChangedOnly::Diff => self.diff_chunks.to_vec(),
            LinesChangedOnly::On => self.added_ranges.to_vec(),
            _ => Vec::new(),
        }
    }

    /// Which lines (1-based, in the file before the fix) a review comment for this hunk
    /// should cover, if they are all in one item of [`FileObj::diff_chunks`].
    ///
    /// A hunk that only inserts lines replaces nothing, but a suggestion must replace
    /// at least one line. So the comment covers the line just above the inserted lines
    /// (or, if that one is not in the diff, the line just below them), and the
    /// suggestion repeats that line (see [`FileObj::get_suggestions()`]).
    pub fn is_hunk_in_diff(&self, hunk: &Hunk) -> Option<(u32, u32)> {
        let in_one_chunk = |start_line: u32, end_line: u32| {
            self.diff_chunks
                .iter()
                .any(|range| range.contains(&start_line) && range.contains(&end_line))
        };
        if hunk.before.is_empty() {
            // `hunk.before.start` is the 0-based index of the line below the inserted
            // lines, so it is also the 1-based number of the line above them.
            let above = hunk.before.start;
            let below = above.saturating_add(1);
            [above, below]
                .into_iter()
                .find(|&line| line > 0 && in_one_chunk(line, line))
                .map(|line| (line, line))
        } else {
            let start_line = hunk.before.start.saturating_add(1); // convert to 1-based line numbers
            let end_line = hunk.before.start + hunk.before.len() as u32;
            in_one_chunk(start_line, end_line).then_some((start_line, end_line))
        }
    }

    /// Similar to [`FileObj::is_hunk_in_diff()`] but looks for a single line instead of
    /// an entire [`DiffHunk`].
    ///
    /// This is a private function because it is only used in
    /// [`FileObj::make_suggestions_from_patch()`].
    fn is_line_in_diff(&self, line: &u32) -> bool {
        for range in &self.diff_chunks {
            if range.contains(line) {
                return true;
            }
        }
        false
    }

    /// If the file has a cached fixes, then append them to a unified patched file.
    ///
    /// This is the alternative to [`FileObj::make_suggestions_from_patch()`] when
    /// a PR review is not being posted. Both function have to create a patch by
    /// reading the original file and patched file (in cache), but
    /// [`FileObj::make_suggestions_from_patch()`] does more with the diff than this function.
    pub fn maybe_append_patch(
        &self,
        repo_root: &Path,
        patch_path: &Path,
    ) -> Result<(), FileObjError> {
        let Some(contents) = self.read_contents(repo_root)? else {
            return Ok(());
        };
        let (diff, input) = contents.make_patch();
        let file_name = self.name.to_string_lossy().replace("\\", "/");
        Self::append_patch(&file_name, &contents, &input, &diff, patch_path)?;
        Ok(())
    }

    /// Write this file's cached fixes (if any) to the file itself in `repo_root` (`--fix`).
    ///
    /// The file then has the same contents as after applying its part of the patch
    /// that [`FileObj::maybe_append_patch()`] writes.
    /// Returns `true` if the file was changed.
    pub fn apply_fixes(&self, repo_root: &Path) -> Result<bool, FileObjError> {
        let Some(patched_path) = self.patched_path.as_ref().filter(|path| path.is_file()) else {
            return Ok(false);
        };
        let patched = fs::read(patched_path).map_err(FileObjError::ReadFile)?;
        let file_path = repo_root.join(&self.name);
        let original = fs::read(&file_path).map_err(FileObjError::ReadFile)?;
        if patched == original {
            return Ok(false);
        }
        let failed =
            |e| FileObjError::ApplyFixesFailed(self.name.to_string_lossy().replace('\\', "/"), e);
        if self
            .analyzed_digest
            .is_some_and(|digest| digest != <[u8; 32]>::from(Sha256::digest(&original)))
        {
            return Err(failed(std::io::Error::other(
                "the file changed after it was analyzed",
            )));
        }
        write_atomically(&file_path, &patched).map_err(failed)?;
        Ok(true)
    }

    /// Remember the file's current contents as the ones that the analysis sees
    /// (see [`FileObj::analyzed_digest`]).
    pub(crate) fn record_analyzed_contents(&mut self, repo_root: &Path) {
        self.analyzed_digest = fs::read(repo_root.join(&self.name))
            .ok()
            .map(|contents| Sha256::digest(contents).into());
    }

    /// Read the original and cached patched contents of this file (if any) as bytes.
    ///
    /// Files are read as bytes because they may not be UTF-8 (eg. GBK or Latin-1).
    fn read_contents(&self, repo_root: &Path) -> Result<Option<DiffContents>, FileObjError> {
        let patched = match &self.patched_path {
            Some(patched_path) if patched_path.exists() => {
                fs::read(patched_path).map_err(FileObjError::ReadFile)?
            }
            _ => return Ok(None),
        };
        let original_content =
            fs::read(repo_root.join(&self.name)).map_err(FileObjError::ReadFile)?;
        Ok(Some(DiffContents::new(&original_content, &patched)))
    }

    /// write fixes to the unified patch file at `patch_path`.
    fn append_patch(
        file_name: &str,
        contents: &DiffContents,
        input: &InternedInput<&str>,
        diff: &Diff,
        patch_path: &Path,
    ) -> Result<(), FileObjError> {
        let printer = PatchPrinter(BasicLineDiffPrinter(&input.interner));
        let diff_config = UnifiedDiffConfig::default();
        let unified_diff = diff.unified_diff(&printer, diff_config, input).to_string();
        if !unified_diff.is_empty() {
            let patch_path_parent = patch_path.parent().unwrap_or(Path::new(""));
            fs::create_dir_all(patch_path_parent).map_err(FileObjError::MkDirFailed)?;
            let mut patch_file = fs::OpenOptions::new()
                .append(true)
                .create(true)
                .truncate(false)
                .open(patch_path)
                .map_err(FileObjError::OpenPatchFileFailed)?;
            patch_file
                .write_all(format!("--- a/{file_name}\n+++ b/{file_name}\n").as_bytes())
                .and_then(|_| patch_file.write_all(&contents.encode(&unified_diff)))
                .map_err(FileObjError::WritePatchFailed)?;
        }
        Ok(())
    }

    /// Create a list of [`Suggestion`](struct@crate::clang_tools::Suggestion) from a
    /// generated diff and store them in the given
    /// [`ReviewComments`](struct@crate::clang_tools::ReviewComments).
    ///
    /// The suggestions will also include diagnostics from clang-tidy that
    /// did not have a fix applied in the patch.
    pub fn make_suggestions_from_patch(
        &self,
        review_comments: &mut ReviewComments,
        summary_only: bool,
        repo_root: &Path,
        patch_path: &Path,
    ) -> Result<(), FileObjError> {
        let file_name = self.name.to_string_lossy().replace("\\", "/");
        if self.format_advice.as_ref().is_some_and(|a| a.failed) {
            // There is nothing to suggest, but the review must not approve this file.
            review_comments.has_errors = true;
            review_comments.not_posted.push(format!(
                "- **{file_name}**: clang-format failed to run, so the formatting was not checked (see the logs)"
            ));
        }
        if self.tidy_advice.as_ref().is_some_and(|a| a.failed) {
            review_comments.has_errors = true;
            review_comments.not_posted.push(format!(
                "- **{file_name}**: clang-tidy did not analyze this file, so it was not checked (see the logs)"
            ));
        }
        // An error on a changed line fails the review, with or without a patched file.
        if let Some(advice) = &self.tidy_advice
            && advice.notes.iter().any(|note| {
                note.filename == file_name
                    && note.severity == "error"
                    && self.is_line_in_diff(&note.line)
            })
        {
            review_comments.has_errors = true;
        }
        let Some(contents) = self.read_contents(repo_root)? else {
            return Ok(());
        };
        let (diff, input) = contents.make_patch();
        Self::append_patch(&file_name, &contents, &input, &diff, patch_path)?;

        if contents.is_utf8 {
            self.get_suggestions(review_comments, &diff, &input, summary_only)
                .map_err(FileObjError::DisplayStringFailed)?;
        } else {
            // A review comment is text, so it can't reproduce lines that are not UTF-8.
            // Such fixes are only mentioned in the summary (they are still in the patch file).
            let fixes = diff.hunks().count();
            if fixes > 0 {
                log::warn!(
                    "{file_name} is not UTF-8 encoded, so its fixes are only in the patch file, not in the PR review"
                );
                review_comments.not_posted.push(format!(
                    "- **{file_name}**: {} only in the patch file because the file is not UTF-8 encoded",
                    if fixes == 1 {
                        String::from("1 fix is")
                    } else {
                        format!("{fixes} fixes are")
                    }
                ));
            }
        }
        if let Some(advice) = &self.tidy_advice {
            // now check for clang-tidy warnings with no fixes applied
            // (a count of such clang-tidy diagnostics)
            let mut total = 0;
            for note in &advice.notes {
                if note.filename == file_name {
                    for skipped in &note.skipped_fixes {
                        review_comments.skipped_fixes.push(format!(
                            "- **{file_name}:{}** {}: {}",
                            note.line,
                            note.diagnostic_link(),
                            skipped.describe()
                        ));
                    }
                }
                // Skip diagnostics about other files (eg. included headers);
                // their line numbers do not refer to this file.
                if note.filename == file_name
                    && note.fixed_lines.is_empty()
                    && self.is_line_in_diff(&note.line)
                {
                    // notification had no suggestion applied in `patched`
                    total += 1;
                    if summary_only {
                        continue;
                    }
                    review_comments.in_diff += 1;
                    let suggestion = note.review_text();
                    let mut is_merged = false;
                    for s in &mut review_comments.comments {
                        if s.path == file_name
                            && s.line_end >= note.line
                            && s.line_start <= note.line
                        {
                            s.suggestion.push('\n');
                            s.suggestion.push_str(suggestion.as_str());
                            is_merged = true;
                            break;
                        }
                    }
                    if !is_merged {
                        review_comments.comments.push(Suggestion {
                            line_start: note.line,
                            line_end: note.line,
                            suggestion,
                            path: file_name.to_owned(),
                        });
                    }
                }
            }
            review_comments.tool_total += total;
        }
        Ok(())
    }

    /// Create a bunch of suggestions from a [`FileObj`]'s advice's generated `patched` buffer.
    fn get_suggestions(
        &self,
        review_comments: &mut ReviewComments,
        diff: &Diff,
        input: &InternedInput<&str>,
        summary_only: bool,
    ) -> Result<(), std::fmt::Error> {
        let file_name = self
            .name
            .to_string_lossy()
            .replace("\\", "/")
            .trim_start_matches("./")
            .to_owned();
        let mut config = UnifiedDiffConfig::default();
        config.context_len(0);
        let printer = PatchPrinter(BasicLineDiffPrinter(&input.interner));
        let mut patch_buff = String::new();
        let mut hunks_in_patch = 0u32;
        for hunk in diff.hunks() {
            hunks_in_patch += 1;
            let hunk_range = self.is_hunk_in_diff(&hunk);
            match hunk_range {
                Some((start_line, end_line)) if !summary_only => {
                    review_comments.in_diff += 1;
                    let mut suggestion = String::new();
                    let suggestion_help = self
                        .tidy_advice
                        .as_ref()
                        .map(|t| t.get_suggestion_help(start_line, end_line))
                        .unwrap_or_else(|| FORMAT_SUGGESTION_HEADING.to_string());
                    if hunk.is_pure_removal() {
                        suggestion.push_str(
                            format!(
                                "Please remove the line(s)\n- {}",
                                hunk.before
                                    .map(|l| l.saturating_add(1).to_string())
                                    .collect::<Vec<String>>()
                                    .join("\n- ")
                            )
                            .as_str(),
                        );
                    } else {
                        suggestion.push_str("```suggestion\n");
                        // A pure insertion is suggested as a change of the line it is
                        // anchored to (see `is_hunk_in_diff()`), so repeat that line.
                        let anchor = hunk
                            .is_pure_insertion()
                            .then(|| &input.before[start_line as usize - 1]);
                        let anchor_above = hunk.before.start == start_line;
                        if let Some(token) = anchor.filter(|_| anchor_above) {
                            suggestion.push_str(input.interner[*token]);
                        }
                        for token in
                            &input.after[hunk.after.start as usize..hunk.after.end as usize]
                        {
                            let line = &input.interner[*token];
                            suggestion.push_str(line);
                        }
                        if let Some(token) = anchor.filter(|_| !anchor_above) {
                            suggestion.push_str(input.interner[*token]);
                        }
                        if !suggestion.ends_with('\n') {
                            // the last line of the file has no line break;
                            // keep the closing fence on its own line.
                            suggestion.push('\n');
                        }
                        suggestion.push_str("```\n");
                    }
                    let comment = Suggestion {
                        line_start: start_line,
                        line_end: end_line,
                        suggestion: format!("{suggestion_help}\n{suggestion}"),
                        path: file_name.clone(),
                    };
                    if !review_comments.is_comment_in_suggestions(&comment) {
                        review_comments.comments.push(comment);
                    }
                }
                _ => {
                    printer.display_header(
                        &mut patch_buff,
                        hunk.before.start,
                        hunk.after.start,
                        hunk.before.len() as u32,
                        hunk.after.len() as u32,
                    )?;
                    printer.display_hunk(
                        &mut patch_buff,
                        &input.before[hunk.before.start as usize..hunk.before.end as usize],
                        &input.after[hunk.after.start as usize..hunk.after.end as usize],
                    )?;
                }
            }
        }
        if !patch_buff.is_empty() {
            let patch_buf = format!("--- a/{file_name}\n+++ b/{file_name}\n{patch_buff}");
            review_comments.full_patch.push_str(patch_buf.as_str());
        }
        review_comments.tool_total += hunks_in_patch;
        Ok(())
    }
}

/// A [`UnifiedDiffPrinter`] that writes patches `git apply` accepts.
///
/// [`BasicLineDiffPrinter`] ends a line that has no trailing newline (the last
/// line of a file) with a plain line break. `git apply` then rejects the patch,
/// because the file it patches does not have that line break.
/// This printer adds the `\ No newline at end of file` marker instead, as `git diff` does.
pub(crate) struct PatchPrinter<'a>(pub BasicLineDiffPrinter<'a, str>);

impl PatchPrinter<'_> {
    const NO_NEWLINE: &'static str = "\n\\ No newline at end of file\n";

    fn display_lines(
        &self,
        mut f: impl std::fmt::Write,
        prefix: char,
        tokens: &[gix_imara_diff::Token],
    ) -> std::fmt::Result {
        for &token in tokens {
            let line = self.0.0[token];
            write!(f, "{prefix}{line}")?;
            if !line.ends_with('\n') {
                f.write_str(Self::NO_NEWLINE)?;
            }
        }
        Ok(())
    }
}

impl UnifiedDiffPrinter for PatchPrinter<'_> {
    fn display_header(
        &self,
        f: impl std::fmt::Write,
        start_before: u32,
        start_after: u32,
        len_before: u32,
        len_after: u32,
    ) -> std::fmt::Result {
        self.0
            .display_header(f, start_before, start_after, len_before, len_after)
    }

    fn display_context_token(
        &self,
        f: impl std::fmt::Write,
        token: gix_imara_diff::Token,
    ) -> std::fmt::Result {
        self.display_lines(f, ' ', &[token])
    }

    fn display_hunk(
        &self,
        mut f: impl std::fmt::Write,
        before: &[gix_imara_diff::Token],
        after: &[gix_imara_diff::Token],
    ) -> std::fmt::Result {
        self.display_lines(&mut f, '-', before)?;
        self.display_lines(&mut f, '+', after)
    }
}

/// The output path (`-`) that means stdout for `--sarif-file` and `--code-quality-file`.
pub const STDOUT_PATH: &str = "-";

/// Is the given output `path` [`STDOUT_PATH`] (`-`)?
pub fn is_stdout(path: &Path) -> bool {
    path == Path::new(STDOUT_PATH)
}

/// Make the given `path` absolute.
///
/// This function will canonicalize the path and remove any `\\?\` prefix
/// returned by Windows API, which is really only designed for other Windows API.
///
/// This function can error if the given path fails to be canonicalized.
/// This may happen if the path does not exist or a non-final path
/// component is not a directory.
#[cfg(any(test, feature = "bin"))]
pub(crate) fn mk_path_abs<P: AsRef<Path>>(path: P) -> Result<PathBuf, std::io::Error> {
    let abs_path = path.as_ref().canonicalize()?;
    let abs_path_str = abs_path.to_string_lossy();
    Ok(PathBuf::from(abs_path_str.trim_start_matches(r"\\?\")))
}

#[cfg(test)]
mod test {
    #![allow(clippy::unwrap_used)]
    use std::{fs, path::PathBuf};

    use clang_tools_manager::logger::try_init_logger;
    use tempfile::{NamedTempFile, TempDir};

    use super::{FileObj, FormatAdvice};
    use crate::{
        clang_tools::{ClangVersions, ReviewComments},
        cli::{ClangParams, LinesChangedOnly},
    };

    // *********************** tests for FileObj::get_ranges()

    #[test]
    fn get_ranges_none() {
        let file_obj = FileObj::new(PathBuf::from("tests/demo/demo.cpp"));
        let ranges = file_obj.get_ranges(&LinesChangedOnly::Off);
        assert!(ranges.is_empty());
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn get_ranges_diff() {
        let diff_chunks = vec![1..=10];
        let added_lines = vec![4, 5, 9];
        let file_obj = FileObj::from(
            PathBuf::from("tests/demo/demo.cpp"),
            added_lines,
            diff_chunks.clone(),
        );
        let ranges = file_obj.get_ranges(&LinesChangedOnly::Diff);
        assert_eq!(ranges, diff_chunks);
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn get_ranges_added() {
        let diff_chunks = vec![1..=10];
        let added_lines = vec![4, 5, 9];
        let file_obj = FileObj::from(
            PathBuf::from("tests/demo/demo.cpp"),
            added_lines,
            diff_chunks,
        );
        let ranges = file_obj.get_ranges(&LinesChangedOnly::On);
        assert_eq!(ranges, vec![4..=5, 9..=9]);
    }

    #[test]
    fn get_ranges_single_added_line() {
        let added_lines = vec![5];
        let file_obj = FileObj::from(PathBuf::from("tests/demo/demo.cpp"), added_lines, vec![]);
        let ranges = file_obj.get_ranges(&LinesChangedOnly::On);
        assert_eq!(ranges, vec![5..=5]);
    }

    #[test]
    fn line_not_in_diff() {
        let file_obj = FileObj::new(PathBuf::from("tests/demo/demo.cpp"));
        assert!(!file_obj.is_line_in_diff(&42));
    }

    #[test]
    fn canonical_path() {
        let file_obj = FileObj::new(PathBuf::from("tests/demo/demo.cpp"));
        let canonical_path = super::mk_path_abs(&file_obj.name).unwrap();
        assert!(canonical_path.is_file());
        println!("Canonical path: {}", canonical_path.display());
        assert!(!canonical_path.to_string_lossy().starts_with(r"\\?\"));
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn pure_removal_suggestion() {
        let repo_root = TempDir::new().unwrap();
        let file_name = PathBuf::from("test_file.cpp");

        // Write original file with 3 lines
        let original_content = "line1\nline2\nline3\n";
        fs::write(repo_root.path().join(&file_name), original_content).unwrap();

        // Patched file has line2 removed
        let patched_content = "line1\nline3\n";
        let patched_file = NamedTempFile::new().unwrap();
        fs::write(patched_file.path(), patched_content).unwrap();

        // line2 is 1-indexed line 2; diff_chunks must contain it
        let mut file_obj = FileObj::from(file_name, vec![2], vec![2..=2]);
        file_obj.patched_path = Some(patched_file.path().to_path_buf());

        let mut review_comments = ReviewComments::default();
        file_obj
            .make_suggestions_from_patch(
                &mut review_comments,
                false,
                repo_root.path(),
                &ClangParams::default_patch_path(repo_root.path()),
            )
            .unwrap();

        assert_eq!(review_comments.comments.len(), 1);
        let suggestion = &review_comments.comments[0].suggestion;
        assert!(
            suggestion.contains("Please remove the line(s)\n- 2"),
            "unexpected suggestion: {suggestion}"
        );
    }

    /// Make the review suggestions for a fix of `original` into `patched`,
    /// with `diff_chunks` as the lines changed in the PR.
    fn suggestions_for(
        original: &str,
        patched: &str,
        diff_chunks: Vec<std::ops::RangeInclusive<u32>>,
    ) -> Vec<(u32, u32, String)> {
        let repo_root = TempDir::new().unwrap();
        let file_name = PathBuf::from("test_file.cpp");
        fs::write(repo_root.path().join(&file_name), original).unwrap();
        let patched_file = NamedTempFile::new().unwrap();
        fs::write(patched_file.path(), patched).unwrap();
        let added_lines = diff_chunks.iter().flat_map(|r| r.clone()).collect();
        let mut file_obj = FileObj::from(file_name, added_lines, diff_chunks);
        file_obj.patched_path = Some(patched_file.path().to_path_buf());
        let mut review_comments = ReviewComments::default();
        file_obj
            .make_suggestions_from_patch(
                &mut review_comments,
                false,
                repo_root.path(),
                &ClangParams::default_patch_path(repo_root.path()),
            )
            .unwrap();
        review_comments
            .comments
            .into_iter()
            .map(|c| {
                let body = c.suggestion.split_once("```suggestion\n").unwrap().1;
                (c.line_start, c.line_end, body.to_string())
            })
            .collect()
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn pure_insertion_keeps_the_anchor_line() {
        // A line is inserted after line 1. Accepting the suggestion must keep line 1
        // and must not touch line 2.
        let comments = suggestions_for(
            "#include <cstdio>\nint x;\n",
            "#include <cstdio>\n#include <cstdlib>\nint x;\n",
            vec![1..=2],
        );
        assert_eq!(
            comments,
            vec![(
                1,
                1,
                "#include <cstdio>\n#include <cstdlib>\n```\n".to_string()
            )]
        );
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn pure_insertion_anchored_below() {
        // At the top of the file there is no line above, so the line below is used.
        let comments = suggestions_for("int x;\n", "#include <cstdlib>\nint x;\n", vec![1..=1]);
        assert_eq!(
            comments,
            vec![(1, 1, "#include <cstdlib>\nint x;\n```\n".to_string())]
        );
        // The line above is not in the PR's diff, but the line below is.
        let comments = suggestions_for("a\nb\nc\n", "a\nb\nnew\nc\n", vec![3..=3]);
        assert_eq!(comments, vec![(3, 3, "new\nc\n```\n".to_string())]);
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn pure_insertion_outside_the_diff() {
        // Neither neighbor of the inserted line is in the PR's diff:
        // no suggestion (the fix stays in the patch).
        let comments = suggestions_for("a\nb\nc\nd\n", "a\nb\nnew\nc\nd\n", vec![4..=4]);
        assert!(comments.is_empty(), "{comments:?}");
    }

    #[test]
    fn unfixed_tidy_diagnostics() {
        use crate::clang_tools::clang_tidy::{SkippedFix, TidyAdvice, TidyNotification};

        let repo_root = TempDir::new().unwrap();
        let file_name = PathBuf::from("test_file.cpp");
        let original_content = "line1\nline2\nline3\nline4\n";
        fs::write(repo_root.path().join(&file_name), original_content).unwrap();

        // Patched file changes only line 1
        let patched_content = "LINE1\nline2\nline3\nline4\n";
        let patched_file = NamedTempFile::new().unwrap();
        fs::write(patched_file.path(), patched_content).unwrap();

        let note = |line: u32, suggestion: Vec<String>| TidyNotification {
            filename: "test_file.cpp".to_string(),
            line,
            cols: 1,
            severity: "warning".to_string(),
            rationale: format!("rationale for line {line}"),
            diagnostic: "readability-identifier-length".to_string(),
            suggestion,
            fixed_lines: vec![],
            skipped_fixes: vec![],
        };
        let mut file_obj = FileObj::from(file_name, vec![1, 3], vec![1..=1, 3..=4]);
        file_obj.patched_path = Some(patched_file.path().to_path_buf());
        file_obj.tidy_advice = Some(TidyAdvice {
            notes: vec![
                // merged into the existing suggestion for line 1
                note(1, vec![]),
                // not in any existing suggestion; creates a new suggestion
                TidyNotification {
                    skipped_fixes: vec![SkippedFix {
                        file: "test_file.h".to_string(),
                        reason: "it is not one of the analyzed files".to_string(),
                    }],
                    ..note(3, vec!["line3".to_string()])
                },
                // a diagnostic about an included header is not about this file's line 4
                TidyNotification {
                    filename: "test_file.h".to_string(),
                    severity: "error".to_string(),
                    ..note(4, vec![])
                },
            ],
            ..Default::default()
        });

        let mut review_comments = ReviewComments::default();
        file_obj
            .make_suggestions_from_patch(
                &mut review_comments,
                false,
                repo_root.path(),
                &ClangParams::default_patch_path(repo_root.path()),
            )
            .unwrap();
        assert_eq!(review_comments.comments.len(), 2);
        // 1 fix and 2 unfixed diagnostics, all within the diff (in 2 comments)
        assert_eq!(review_comments.tool_total, 3);
        assert_eq!(review_comments.in_diff, 3);
        assert!(
            review_comments.comments[0]
                .suggestion
                .contains("rationale for line 1")
        );
        let new_suggestion = &review_comments.comments[1];
        assert_eq!(new_suggestion.line_start, 3);
        assert_eq!(new_suggestion.line_end, 3);
        assert!(new_suggestion.suggestion.contains("rationale for line 3"));
        // The comment is shown under the line, so the code snippet is left out.
        assert!(!new_suggestion.suggestion.contains("line3"));
        assert!(!new_suggestion.suggestion.contains("test_file.cpp:3"));
        let skipped = "Part of this fix was not applied to `test_file.h` \
            because it is not one of the analyzed files.";
        assert!(
            new_suggestion
                .suggestion
                .contains(&format!("/m/w.png\"> {skipped}\n"))
        );
        assert_eq!(review_comments.skipped_fixes.len(), 1);
        assert!(review_comments.skipped_fixes[0].starts_with("- **test_file.cpp:3** [readability"));
        assert!(review_comments.skipped_fixes[0].ends_with(skipped));
        // the error is about another file, so the review is not marked as failed
        assert!(!review_comments.has_errors);

        // an error on a changed line of this file marks the review as failed
        let mut with_error = ReviewComments::default();
        let mut errored = FileObj::from(
            PathBuf::from("test_file.cpp"),
            vec![1, 3],
            vec![1..=1, 3..=4],
        );
        errored.patched_path = Some(patched_file.path().to_path_buf());
        errored.tidy_advice = Some(TidyAdvice {
            notes: vec![TidyNotification {
                severity: "error".to_string(),
                ..note(3, vec![])
            }],
            ..Default::default()
        });
        errored
            .make_suggestions_from_patch(
                &mut with_error,
                false,
                repo_root.path(),
                &ClangParams::default_patch_path(repo_root.path()),
            )
            .unwrap();
        assert!(with_error.has_errors);
        // also without a patched file (no fixes were made)
        errored.patched_path = None;
        let mut without_patch = ReviewComments::default();
        errored
            .make_suggestions_from_patch(
                &mut without_patch,
                false,
                repo_root.path(),
                &ClangParams::default_patch_path(repo_root.path()),
            )
            .unwrap();
        assert!(without_patch.has_errors);
        // An error with nothing to post still keeps the review from passing.
        assert_eq!(without_patch.tool_total, 0);
        let summary = without_patch.summarize(&ClangVersions::default(), &[], 0, false);
        assert!(summary.contains("/m/hf.png"), "{summary}");

        // Processing the same file again merges duplicate suggestions
        file_obj
            .make_suggestions_from_patch(
                &mut review_comments,
                false,
                repo_root.path(),
                &ClangParams::default_patch_path(repo_root.path()),
            )
            .unwrap();
        assert_eq!(review_comments.comments.len(), 2);
        assert_eq!(
            review_comments.comments[0]
                .suggestion
                .matches("```suggestion\nLINE1\n```")
                .count(),
            2
        );

        // Only counts the unfixed diagnostics in summary-only mode
        let mut summary_comments = ReviewComments::default();
        file_obj
            .make_suggestions_from_patch(
                &mut summary_comments,
                true,
                repo_root.path(),
                &ClangParams::default_patch_path(repo_root.path()),
            )
            .unwrap();
        assert!(summary_comments.comments.is_empty());
        assert_eq!(summary_comments.tool_total, 3);
        assert_eq!(summary_comments.in_diff, 0);
    }

    /// A file that clang-format failed on has no patch, but a PR review must mention it
    /// (which also keeps the review from approving).
    #[test]
    fn format_failure_is_not_posted_concern() {
        let repo_root = TempDir::new().unwrap();
        let mut file_obj = FileObj::new(PathBuf::from("failed.cpp"));
        file_obj.format_advice = Some(FormatAdvice {
            failed: true,
            ..Default::default()
        });
        let mut review_comments = ReviewComments::default();
        file_obj
            .make_suggestions_from_patch(
                &mut review_comments,
                false,
                repo_root.path(),
                &ClangParams::default_patch_path(repo_root.path()),
            )
            .unwrap();
        assert!(review_comments.comments.is_empty());
        assert_eq!(review_comments.not_posted.len(), 1);
        assert!(review_comments.not_posted[0].starts_with("- **failed.cpp**: clang-format failed"));
    }

    /// A file that clang-tidy did not analyze has no findings, but a PR review must mention it
    /// and must not pass.
    #[test]
    fn tidy_failure_is_not_posted_concern() {
        let repo_root = TempDir::new().unwrap();
        let mut file_obj = FileObj::new(PathBuf::from("failed.cpp"));
        file_obj.tidy_advice = Some(super::TidyAdvice {
            failed: true,
            ..Default::default()
        });
        let mut review_comments = ReviewComments::default();
        file_obj
            .make_suggestions_from_patch(
                &mut review_comments,
                false,
                repo_root.path(),
                &ClangParams::default_patch_path(repo_root.path()),
            )
            .unwrap();
        assert!(review_comments.comments.is_empty());
        assert!(review_comments.has_errors);
        assert_eq!(review_comments.not_posted.len(), 1);
        assert!(
            review_comments.not_posted[0]
                .starts_with("- **failed.cpp**: clang-tidy did not analyze this file")
        );
    }

    /// Two separate fixes in a file that is not UTF-8 are counted in the summary.
    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn non_utf8_file_with_two_fixes() {
        let repo_root = TempDir::new().unwrap();
        let file_name = PathBuf::from("gbk2.cpp");
        let filler = "int x;\n".repeat(10);
        let original = [
            &b"// \xd6\xd0\xce\xc4\nint  a;\n"[..],
            filler.as_bytes(),
            b"int  b;\n",
        ]
        .concat();
        let patched = [
            &b"// \xd6\xd0\xce\xc4\nint a;\n"[..],
            filler.as_bytes(),
            b"int b;\n",
        ]
        .concat();
        fs::write(repo_root.path().join(&file_name), &original).unwrap();
        let patched_file = NamedTempFile::new().unwrap();
        fs::write(patched_file.path(), &patched).unwrap();

        let mut file_obj = FileObj::from(file_name, vec![2, 13], vec![1..=13]);
        file_obj.patched_path = Some(patched_file.path().to_path_buf());
        let mut review_comments = ReviewComments::default();
        file_obj
            .make_suggestions_from_patch(
                &mut review_comments,
                false,
                repo_root.path(),
                &repo_root.path().join("fixes.patch"),
            )
            .unwrap();
        assert_eq!(
            review_comments.not_posted,
            vec![
                "- **gbk2.cpp**: 2 fixes are only in the patch file because the file is not UTF-8 encoded"
            ]
        );
    }

    /// A source file that is not UTF-8 (here: GBK) must not abort the run.
    /// Its fixes go into the patch file byte for byte, but not into review suggestions.
    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn non_utf8_file_patch() {
        // a warning is logged about the suggestions that are not posted
        try_init_logger();
        log::set_max_level(log::LevelFilter::Info);
        let repo_root = TempDir::new().unwrap();
        let file_name = PathBuf::from("gbk.cpp");
        // "// 中文" (GBK encoded) followed by a line that needs fixing
        let original: &[u8] = b"// \xd6\xd0\xce\xc4\nint  a;\n";
        let patched: &[u8] = b"// \xd6\xd0\xce\xc4\nint a;\n";
        fs::write(repo_root.path().join(&file_name), original).unwrap();
        let patched_file = NamedTempFile::new().unwrap();
        fs::write(patched_file.path(), patched).unwrap();

        let mut file_obj = FileObj::from(file_name, vec![2], vec![1..=2]);
        file_obj.patched_path = Some(patched_file.path().to_path_buf());

        let patch_path = repo_root.path().join("fixes.patch");
        let mut review_comments = ReviewComments::default();
        file_obj
            .make_suggestions_from_patch(&mut review_comments, false, repo_root.path(), &patch_path)
            .unwrap();
        // the fix is mentioned in the summary, but not posted as a suggestion
        assert!(review_comments.comments.is_empty());
        assert!(review_comments.full_patch.is_empty());
        assert_eq!(review_comments.tool_total, 0);
        assert_eq!(
            review_comments.not_posted,
            vec![
                "- **gbk.cpp**: 1 fix is only in the patch file because the file is not UTF-8 encoded"
            ]
        );

        // the patch keeps the original bytes
        let patch = fs::read(&patch_path).unwrap();
        let expected: &[u8] = b"--- a/gbk.cpp\n+++ b/gbk.cpp\n@@ -1,2 +1,2 @@\n \
            // \xd6\xd0\xce\xc4\n-int  a;\n+int a;\n";
        assert_eq!(patch, expected);

        // same patch without a PR review
        fs::remove_file(&patch_path).unwrap();
        file_obj
            .maybe_append_patch(repo_root.path(), &patch_path)
            .unwrap();
        assert_eq!(fs::read(&patch_path).unwrap(), expected);

        // nothing is mentioned when the file needs no fixes
        fs::write(patched_file.path(), original).unwrap();
        let mut review_comments = ReviewComments::default();
        file_obj
            .make_suggestions_from_patch(&mut review_comments, false, repo_root.path(), &patch_path)
            .unwrap();
        assert!(review_comments.not_posted.is_empty());
    }

    /// `--fix` writes the cached fixes to the file byte for byte (here: GBK),
    /// and leaves a file without fixes alone.
    #[test]
    fn apply_fixes() {
        let repo_root = TempDir::new().unwrap();
        let file_name = PathBuf::from("gbk.cpp");
        let original: &[u8] = b"// \xd6\xd0\xce\xc4\nint  a;\n";
        let patched: &[u8] = b"// \xd6\xd0\xce\xc4\nint a;\n";
        let file_path = repo_root.path().join(&file_name);
        fs::write(&file_path, original).unwrap();
        let mut file_obj = FileObj::new(file_name);

        // no cached fixes
        assert!(!file_obj.apply_fixes(repo_root.path()).unwrap());
        // the cached path is not a file
        file_obj.patched_path = Some(repo_root.path().to_path_buf());
        assert!(!file_obj.apply_fixes(repo_root.path()).unwrap());
        assert_eq!(fs::read(&file_path).unwrap(), original);

        let patched_file = NamedTempFile::new().unwrap();
        fs::write(patched_file.path(), original).unwrap();
        file_obj.patched_path = Some(patched_file.path().to_path_buf());
        // nothing to fix
        assert!(!file_obj.apply_fixes(repo_root.path()).unwrap());

        fs::write(patched_file.path(), patched).unwrap();
        assert!(file_obj.apply_fixes(repo_root.path()).unwrap());
        assert_eq!(fs::read(&file_path).unwrap(), patched);
        // applied once
        assert!(!file_obj.apply_fixes(repo_root.path()).unwrap());

        // the fixes are written only over the contents that were analyzed
        fs::write(&file_path, original).unwrap();
        file_obj.record_analyzed_contents(repo_root.path());
        fs::write(&file_path, b"int  b;\n").unwrap();
        let message = file_obj
            .apply_fixes(repo_root.path())
            .unwrap_err()
            .to_string();
        assert_eq!(
            message,
            "Failed to apply the fixes to gbk.cpp: the file changed after it was analyzed"
        );
        assert_eq!(fs::read(&file_path).unwrap(), b"int  b;\n");
        fs::write(&file_path, original).unwrap();
        assert!(file_obj.apply_fixes(repo_root.path()).unwrap());
        assert_eq!(fs::read(&file_path).unwrap(), patched);
        // a file that can't be read when the analysis starts is not checked
        file_obj.name = PathBuf::from("missing.cpp");
        file_obj.record_analyzed_contents(repo_root.path());
        assert!(file_obj.analyzed_digest.is_none());
        file_obj.name = PathBuf::from("gbk.cpp");

        // a read-only file is not replaced
        fs::write(&file_path, original).unwrap();
        let mut perms = fs::metadata(&file_path).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&file_path, perms.clone()).unwrap();
        let result = file_obj.apply_fixes(repo_root.path());
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(&file_path, perms).unwrap();
        let message = result.unwrap_err().to_string();
        assert!(
            message.starts_with("Failed to apply the fixes to gbk.cpp"),
            "{message}"
        );
        assert_eq!(fs::read(&file_path).unwrap(), original);

        // the new contents can't be written (the temporary file's path is a folder),
        // so the file is left as it was
        let tmp = repo_root
            .path()
            .join(format!("gbk.cpp.{}.cpp-linter.tmp", std::process::id()));
        fs::create_dir(&tmp).unwrap();
        assert!(file_obj.apply_fixes(repo_root.path()).is_err());
        assert_eq!(fs::read(&file_path).unwrap(), original);
        fs::remove_dir(&tmp).unwrap();

        // a file already at the temporary file's path is neither overwritten nor removed
        fs::write(&tmp, "not ours").unwrap();
        assert!(file_obj.apply_fixes(repo_root.path()).is_err());
        assert_eq!(fs::read(&file_path).unwrap(), original);
        assert_eq!(fs::read(&tmp).unwrap(), b"not ours");
        fs::remove_file(&tmp).unwrap();

        // a symlink at the temporary file's path is not followed
        #[cfg(unix)]
        {
            let other = repo_root.path().join("other.txt");
            fs::write(&other, "other").unwrap();
            std::os::unix::fs::symlink(&other, &tmp).unwrap();
            assert!(file_obj.apply_fixes(repo_root.path()).is_err());
            assert_eq!(fs::read(&other).unwrap(), b"other");
            assert_eq!(fs::read(&file_path).unwrap(), original);
            fs::remove_file(&tmp).unwrap();
        }

        // a symlink is kept, and the file it points to is fixed
        #[cfg(unix)]
        {
            let link_name = PathBuf::from("link.cpp");
            std::os::unix::fs::symlink(&file_path, repo_root.path().join(&link_name)).unwrap();
            let mut link_obj = FileObj::new(link_name.clone());
            link_obj.patched_path = file_obj.patched_path.clone();
            assert!(link_obj.apply_fixes(repo_root.path()).unwrap());
            let link_path = repo_root.path().join(&link_name);
            assert!(fs::symlink_metadata(&link_path).unwrap().is_symlink());
            assert_eq!(fs::read(&file_path).unwrap(), patched);
        }

        // the file is gone
        fs::remove_file(&file_path).unwrap();
        assert!(file_obj.apply_fixes(repo_root.path()).is_err());
    }

    /// Patches and suggestions for a file whose last line has no line break.
    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn no_final_newline() {
        let repo_root = TempDir::new().unwrap();
        let file_name = PathBuf::from("no_newline.cpp");
        let patched_file = NamedTempFile::new().unwrap();
        let patch_path = repo_root.path().join("fixes.patch");
        const HEADER: &str = "--- a/no_newline.cpp\n+++ b/no_newline.cpp\n";
        const LAST_LINE_CHANGED: &str = "@@ -1,2 +1,2 @@\n-int  a;\n-int  b;\n\
            \\ No newline at end of file\n+int a;\n+int b;\n\\ No newline at end of file\n";
        const NEWLINE_ADDED: &str =
            "@@ -1,1 +1,1 @@\n-int a;\n\\ No newline at end of file\n+int a;\n";
        // (original, patched, patch file, review patch without context lines)
        for (original, patched, expected, expected_review) in [
            (
                "int  a;\nint  b;",
                "int a;\nint b;",
                LAST_LINE_CHANGED,
                LAST_LINE_CHANGED,
            ),
            // the last line is context
            (
                "int  a;\nint b;",
                "int a;\nint b;",
                "@@ -1,2 +1,2 @@\n-int  a;\n+int a;\n int b;\n\\ No newline at end of file\n",
                "@@ -1,1 +1,1 @@\n-int  a;\n+int a;\n",
            ),
            ("int a;", "int a;\n", NEWLINE_ADDED, NEWLINE_ADDED),
        ] {
            fs::write(repo_root.path().join(&file_name), original).unwrap();
            fs::write(patched_file.path(), patched).unwrap();

            // the patch file (eg. for `git apply`)
            let mut file_obj = FileObj::new(file_name.clone());
            file_obj.patched_path = Some(patched_file.path().to_path_buf());
            let _ = fs::remove_file(&patch_path);
            file_obj
                .maybe_append_patch(repo_root.path(), &patch_path)
                .unwrap();
            assert_eq!(
                fs::read_to_string(&patch_path).unwrap(),
                format!("{HEADER}{expected}")
            );

            // the patch in a PR review's summary (for fixes outside the diff)
            let mut review_comments = ReviewComments::default();
            file_obj
                .make_suggestions_from_patch(
                    &mut review_comments,
                    false,
                    repo_root.path(),
                    &patch_path,
                )
                .unwrap();
            assert!(review_comments.comments.is_empty());
            assert_eq!(
                review_comments.full_patch,
                format!("{HEADER}{expected_review}")
            );
        }

        // a suggestion keeps the closing fence on its own line
        fs::write(repo_root.path().join(&file_name), "int  a;").unwrap();
        fs::write(patched_file.path(), "int a;").unwrap();
        let mut file_obj = FileObj::from(file_name, vec![1], vec![1..=1]);
        file_obj.patched_path = Some(patched_file.path().to_path_buf());
        let mut review_comments = ReviewComments::default();
        file_obj
            .make_suggestions_from_patch(&mut review_comments, false, repo_root.path(), &patch_path)
            .unwrap();
        assert_eq!(review_comments.comments.len(), 1);
        assert!(
            review_comments.comments[0]
                .suggestion
                .ends_with("```suggestion\nint a;\n```\n")
        );
    }
}
