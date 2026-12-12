//! Applying clang-tidy fixes to files other than the analyzed one.
//!
//! A fix for a diagnostic in one file can also change another file
//! (eg. `readability-non-const-parameter` adds `const` to the definition in a source
//! file and to the declaration in a header). clang-tidy analyzes one file at a time,
//! so these fixes are collected while files are analyzed in parallel, and applied
//! once all files are analyzed. This way, no two threads write the same cached file.

use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use clang_tools_manager::utils::normalize_path;

use super::{
    ExportedReplacement, SkippedFix, TidyAdvice, TidyNotification, offset_to_line, patch_content,
    write_cache,
};
use crate::{cli::ClangParams, common_fs::FileObj, error::ClangCaptureError};

/// A text replacement in a file's original content.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Replacement {
    /// The byte offset where the replaced text starts.
    pub offset: usize,
    /// The length (in bytes) of the replaced text.
    pub length: usize,
    /// The replacement text.
    pub text: String,
}

impl From<&ExportedReplacement> for Replacement {
    fn from(value: &ExportedReplacement) -> Self {
        Self {
            offset: value.offset,
            length: value.length,
            text: value.replacement_text.clone(),
        }
    }
}

/// A clang-tidy fix for a file other than the analyzed one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherFileFix {
    /// The absolute, normalized path to the other file.
    pub path: PathBuf,
    /// The name of the diagnostic that suggested the fix.
    pub diagnostic: String,
    /// Identifies the diagnostic (in the analyzed file's [`TidyFixes`]) that suggested
    /// the fix. All parts of a diagnostic's fix are applied together, or not at all.
    pub id: usize,
    /// The replacement in the other file's original content.
    pub replacement: Replacement,
    /// The notification (parsed from clang-tidy's stdout) about the diagnostic,
    /// if one was found.
    ///
    /// Once the fix is applied, a copy (with the fixed line in the other file) is
    /// added to the other file's [`TidyAdvice`], so suggestions in a PR review can
    /// explain the fix.
    pub note: Option<TidyNotification>,
}

/// The fixes that clang-tidy suggested while analyzing a file.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TidyFixes {
    /// The replacements in the analyzed file (in clang-tidy's order),
    /// each with the [`OtherFileFix::id`] of the diagnostic that suggested it.
    pub own: Vec<(usize, Replacement)>,
    /// The replacements in other files.
    pub others: Vec<OtherFileFix>,
    /// The lines (in the analyzed file) recorded as fixed in the notes about diagnostics.
    ///
    /// If a diagnostic's fix is not applied after all, its lines are no longer fixed.
    pub fixed: Vec<FixedLine>,
}

/// A line (in the analyzed file) that a diagnostic's fix changes, as recorded in the
/// note about a diagnostic (see [`TidyNotification::fixed_lines`]).
///
/// The note can be about another diagnostic, whose fix is made by this diagnostic's fix
/// (see the misc-const-correctness fixes that are skipped in [`super::apply_fixes()`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixedLine {
    /// The [`OtherFileFix::id`] of the diagnostic whose fix changes the line.
    pub id: usize,
    /// The note's file name, line and diagnostic.
    note: (String, u32, String),
    /// The fixed line.
    pub line: u32,
}

impl TidyFixes {
    /// Drop the fixes of the diagnostics with the given `ids`, and the lines that only
    /// those fixes changed from the `notes`.
    pub(super) fn drop_diagnostics(&mut self, ids: &[usize], notes: &mut [TidyNotification]) {
        unfix_lines(notes, &self.fixed, ids);
        self.own.retain(|(id, _)| !ids.contains(id));
        self.others.retain(|fix| !ids.contains(&fix.id));
        self.fixed.retain(|line| !ids.contains(&line.id));
    }
}

/// Remove the lines from the `notes` that only the fixes of the diagnostics with the
/// given `ids` changed (according to the `fixed` lines).
fn unfix_lines(notes: &mut [TidyNotification], fixed: &[FixedLine], ids: &[usize]) {
    for note in notes {
        let credits = fixed
            .iter()
            .filter(|f| f.is_about(note))
            .collect::<Vec<_>>();
        note.fixed_lines.retain(|line| {
            let mut credits = credits.iter().filter(|f| f.line == *line).peekable();
            credits.peek().is_none() || credits.any(|f| !ids.contains(&f.id))
        });
    }
}

impl FixedLine {
    pub(super) fn new(id: usize, note: &TidyNotification, line: u32) -> Self {
        Self {
            id,
            note: (note.filename.clone(), note.line, note.diagnostic.clone()),
            line,
        }
    }

    fn is_about(&self, note: &TidyNotification) -> bool {
        self.note.0 == note.filename && self.note.1 == note.line && self.note.2 == note.diagnostic
    }
}

/// Why a [`OtherFileFix`] was not applied.
enum Rejection {
    NotAnalyzed,
    IgnoredByTidy,
    /// The fix's byte offsets do not fit in the file.
    OutOfBounds {
        /// The byte offset where the fix starts.
        start: usize,
        /// The byte offset where the fix ends (exclusive).
        end: usize,
        /// The file's size (in bytes).
        size: usize,
    },
    OutsideChangedLines,
    /// The fix overlaps a different fix that is applied to the same file.
    Overlaps,
}

impl Rejection {
    fn reason(&self) -> String {
        match self {
            Self::NotAnalyzed => "that file is not one of the analyzed files".to_string(),
            Self::IgnoredByTidy => "that file is ignored by `--ignore-tidy`".to_string(),
            Self::OutOfBounds { start, end, size } => format!(
                "the change there seems malformed and is out of the file's bounds \
                (bytes {start} to {end} of a {size} byte file)"
            ),
            Self::OutsideChangedLines => {
                "the change there clashes with the `--lines-changed-only` constraint".to_string()
            }
            Self::Overlaps => "the change there overlaps another fix for that file".to_string(),
        }
    }
}

/// The analyzed files, looked up by their absolute path.
struct AnalyzedFiles<'a> {
    files: &'a [Arc<Mutex<FileObj>>],
    by_path: HashMap<PathBuf, usize>,
    contents: HashMap<usize, Vec<u8>>,
}

impl<'a> AnalyzedFiles<'a> {
    fn new(
        files: &'a [Arc<Mutex<FileObj>>],
        working_dir: &Path,
    ) -> Result<Self, ClangCaptureError> {
        let mut by_path = HashMap::new();
        for (index, file) in files.iter().enumerate() {
            let file = file.lock().map_err(|_| ClangCaptureError::MutexPoisoned)?;
            let path = normalize_path(&working_dir.join(&file.name));
            // also match paths that clang-tidy reports through symbolic links
            if let Ok(canonical) = fs::canonicalize(&path) {
                by_path.insert(canonical, index);
            }
            by_path.insert(path, index);
        }
        Ok(Self {
            files,
            by_path,
            contents: HashMap::new(),
        })
    }

    /// Get the index of the analyzed file at `path`.
    fn find(&self, path: &Path) -> Option<usize> {
        self.by_path.get(path).copied().or_else(|| {
            fs::canonicalize(path)
                .ok()
                .and_then(|canonical| self.by_path.get(&canonical).copied())
        })
    }

    /// Get (and cache) the original content of the analyzed file at `index`.
    fn content(
        &mut self,
        index: usize,
        clang_params: &ClangParams,
    ) -> Result<&[u8], ClangCaptureError> {
        if !self.contents.contains_key(&index) {
            let name = self.files[index]
                .lock()
                .map_err(|_| ClangCaptureError::MutexPoisoned)?
                .name
                .clone();
            let content = fs::read(clang_params.repo_root.join(&name)).map_err(|e| {
                ClangCaptureError::ReadFileFailed {
                    file_name: name.to_string_lossy().to_string(),
                    source: e,
                }
            })?;
            self.contents.insert(index, content);
        }
        Ok(self.contents[&index].as_slice())
    }

    /// Decide whether the `fix` may be applied to the analyzed file at `index`.
    ///
    /// Returns the line where the fix starts if it may be applied.
    fn check(
        &mut self,
        index: usize,
        fix: &OtherFileFix,
        clang_params: &ClangParams,
    ) -> Result<Result<u32, Rejection>, ClangCaptureError> {
        let content_len = self.content(index, clang_params)?.len();
        let replacement = &fix.replacement;
        let Some(end) = replacement
            .offset
            .checked_add(replacement.length)
            .filter(|end| *end <= content_len)
        else {
            return Ok(Err(Rejection::OutOfBounds {
                start: replacement.offset,
                end: replacement.offset.saturating_add(replacement.length),
                size: content_len,
            }));
        };
        let content = self.content(index, clang_params)?;
        // `end` is exclusive, so use the last replaced byte (if any) for the end line
        let last = if replacement.length > 0 { end - 1 } else { end };
        let (start_line, end_line) = (
            offset_to_line(content, replacement.offset),
            offset_to_line(content, last),
        );
        let file = self.files[index]
            .lock()
            .map_err(|_| ClangCaptureError::MutexPoisoned)?;
        if clang_params
            .tidy_filter
            .as_ref()
            .is_some_and(|f| !f.is_qualified(&file.name))
        {
            return Ok(Err(Rejection::IgnoredByTidy));
        }
        let ranges = file.get_ranges(&clang_params.lines_changed_only);
        if !ranges.is_empty()
            && !ranges
                .iter()
                .any(|r| r.contains(&start_line) && r.contains(&end_line))
        {
            return Ok(Err(Rejection::OutsideChangedLines));
        }
        Ok(Ok(start_line))
    }
}

/// Apply the clang-tidy fixes for other files (see [`TidyFixes::others`]) to the
/// cached copies of those files.
///
/// `tidy_fixes` holds the fixes found while analyzing the file at the paired index of
/// `files` (in the order of `files`). A fix for another file is only applied if that
/// file is also analyzed, is not ignored by `--ignore-tidy`, the fix is within the
/// file's changed lines (according to `--lines-changed-only`), and it does not overlap
/// the file's own fixes or a different fix accepted before.
///
/// A diagnostic's fix is applied as a whole, or not at all: if any part of it cannot be
/// applied to another file, none of its parts are applied (not even to the analyzed
/// file). Half a fix often breaks the code, eg. a function's definition that differs
/// from its declaration in a header. The cached copy of the analyzed file is patched
/// again without that fix, and the reason is recorded in the diagnostic's note
/// (see [`TidyNotification::skipped_fixes`]).
///
/// A fix that is found while analyzing several files (eg. for a header that they
/// include) is applied once.
///
/// Messages about each fix are added to the `logs` of the analyzed file whose
/// diagnostic suggested it (at the paired index of `files`).
///
/// This must be called after all files are analyzed by clang-tidy and before any
/// file is analyzed by clang-format, because clang-format formats the fixes in the
/// cached copy.
pub fn apply_other_file_fixes(
    files: &[Arc<Mutex<FileObj>>],
    tidy_fixes: &[(usize, TidyFixes)],
    clang_params: &ClangParams,
    logs: &mut [Vec<(log::Level, String)>],
) -> Result<(), ClangCaptureError> {
    if tidy_fixes.iter().all(|(_, fixes)| fixes.others.is_empty()) {
        return Ok(());
    }
    let working_dir = std::path::absolute(&clang_params.repo_root)
        .map_err(ClangCaptureError::UnknownWorkingDirectory)?;
    let mut analyzed = AnalyzedFiles::new(files, &working_dir)?;
    // the diagnostics whose fixes are not applied (by their ids), keyed by the index of
    // the analyzed file that suggested them
    let mut dropped: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    // Most of them are known before overlapping fixes are checked, so their parts in
    // an analyzed file do not keep other fixes from that file.
    for (source_index, fixes) in tidy_fixes {
        for parts in fixes.others.chunk_by(|a, b| a.id == b.id) {
            for fix in parts {
                let allowed = match analyzed.find(&fix.path) {
                    None => false,
                    Some(index) => analyzed.check(index, fix, clang_params)?.is_ok(),
                };
                if !allowed {
                    dropped.entry(*source_index).or_default().push(fix.id);
                    break;
                }
            }
        }
    }
    let known_dropped = dropped.clone();
    // the accepted fixes, keyed by the index of the file they apply to
    let mut pending: BTreeMap<usize, Pending> = BTreeMap::new();
    for (source_index, fixes) in tidy_fixes {
        let source_name = file_name(&files[*source_index])?;
        // show a path relative to the repository root, if possible
        let relative = |fix: &OtherFileFix| {
            fix.path
                .strip_prefix(&working_dir)
                .unwrap_or(&fix.path)
                .to_string_lossy()
                .replace('\\', "/")
        };
        // the parts of one diagnostic's fix are next to each other
        for parts in fixes.others.chunk_by(|a, b| a.id == b.id) {
            let mut accepted: Vec<(usize, u32, &OtherFileFix)> = vec![];
            let mut rejected = None;
            for fix in parts {
                let verdict = match analyzed.find(&fix.path) {
                    None => Err(Rejection::NotAnalyzed),
                    Some(index) => analyzed.check(index, fix, clang_params)?.and_then(|line| {
                        let own = kept_own_fixes(tidy_fixes, &known_dropped, index);
                        // also check the parts of this fix accepted before
                        let staged = accepted
                            .iter()
                            .filter(|(i, ..)| *i == index)
                            .map(|(.., part)| &part.replacement)
                            .collect::<Vec<_>>();
                        if staged.iter().any(|r| overlaps(r, &fix.replacement)) {
                            return Err(Rejection::Overlaps);
                        }
                        pending
                            .get(&index)
                            .map_or_else(
                                || Pending::default().check(&own, fix),
                                |p| p.check(&own, fix),
                            )
                            .map(|()| (index, line))
                    }),
                };
                match verdict {
                    Ok((index, line)) => accepted.push((index, line, fix)),
                    Err(rejection) => {
                        rejected = Some((fix, rejection));
                        break;
                    }
                }
            }
            if let Some((fix, rejection)) = rejected {
                let skipped = SkippedFix {
                    file: relative(fix),
                    reason: rejection.reason(),
                };
                logs[*source_index].push((
                    log::Level::Info,
                    format!(
                        "Not applying the fix for {} (reported in {source_name}) because it \
                        also changes {}, and {}",
                        fix.diagnostic, skipped.file, skipped.reason,
                    ),
                ));
                record_skipped_fix(&files[*source_index], fix, skipped)?;
                let ids = dropped.entry(*source_index).or_default();
                if !ids.contains(&fix.id) {
                    ids.push(fix.id);
                }
                continue;
            }
            for (index, line, fix) in accepted {
                logs[*source_index].push((
                    log::Level::Info,
                    format!(
                        "Applying the fix for {} (reported in {source_name}) to {}",
                        fix.diagnostic,
                        relative(fix),
                    ),
                ));
                pending
                    .entry(index)
                    .or_default()
                    .add(*source_index, fix, line);
            }
        }
    }
    // a line is no longer fixed if only the fixes that are not applied changed it
    // (before the notes of accepted fixes from other files are merged)
    for (index, fixes) in tidy_fixes {
        let Some(ids) = dropped.get(index) else {
            continue;
        };
        let mut file = files[*index]
            .lock()
            .map_err(|_| ClangCaptureError::MutexPoisoned)?;
        let Some(advice) = file.tidy_advice.as_mut() else {
            continue;
        };
        unfix_lines(&mut advice.notes, &fixes.fixed, ids);
    }
    // patch the files that get fixes from other files, and the files that lose a fix
    let mut indices = pending.keys().copied().collect::<Vec<_>>();
    indices.extend(dropped.iter().filter_map(|(index, ids)| {
        own_fixes(tidy_fixes, *index)
            .iter()
            .any(|(id, _)| ids.contains(id))
            .then_some(*index)
    }));
    indices.sort_unstable();
    indices.dedup();
    for index in indices {
        let own = kept_own_fixes(tidy_fixes, &dropped, index);
        let Pending { others, notes } = pending.remove(&index).unwrap_or_default();
        let replacements = merge_fixes(&own, &others);
        let content = analyzed.content(index, clang_params)?;
        let mut file = files[index]
            .lock()
            .map_err(|_| ClangCaptureError::MutexPoisoned)?;
        if clang_params.gen_patch {
            let patched = patch_content(content, &replacements, &file.name, &mut logs[index]);
            file.patched_path = Some(write_cache(clang_params, &file.name, &patched)?);
        }
        let name = file.name.to_string_lossy().replace('\\', "/");
        let advice = file.tidy_advice.get_or_insert_with(TidyAdvice::default);
        for note in notes {
            merge_note(&mut advice.notes, note, &name);
        }
    }
    Ok(())
}

/// Get the fixes that clang-tidy suggested for the analyzed file at `index` while
/// analyzing that file, except the fixes of the `dropped` diagnostics.
fn kept_own_fixes<'a>(
    tidy_fixes: &'a [(usize, TidyFixes)],
    dropped: &BTreeMap<usize, Vec<usize>>,
    index: usize,
) -> Vec<&'a Replacement> {
    let dropped = dropped.get(&index).map(Vec::as_slice).unwrap_or_default();
    own_fixes(tidy_fixes, index)
        .iter()
        .filter(|(id, _)| !dropped.contains(id))
        .map(|(_, r)| r)
        .collect()
}

/// Get the fixes that clang-tidy suggested for the analyzed file at `index`
/// while analyzing that file.
fn own_fixes(tidy_fixes: &[(usize, TidyFixes)], index: usize) -> &[(usize, Replacement)] {
    tidy_fixes
        .iter()
        .find(|(i, _)| *i == index)
        .map(|(_, fixes)| fixes.own.as_slice())
        .unwrap_or_default()
}

/// Combine a file's `own` fixes with the accepted fixes from `others`
/// (paired with the index of the analyzed file that suggested them).
///
/// A fix (eg. of a header) is found once for each analyzed file that includes it,
/// so an identical replacement is only applied as often as one analyzed file
/// suggested it.
fn merge_fixes(own: &[&Replacement], others: &[(usize, Replacement)]) -> Vec<Replacement> {
    let mut included: HashMap<&Replacement, usize> = HashMap::new();
    for replacement in own {
        *included.entry(replacement).or_default() += 1;
    }
    let mut seen: HashMap<(usize, &Replacement), usize> = HashMap::new();
    let mut extra = vec![];
    for (source, replacement) in others {
        let seen = seen.entry((*source, replacement)).or_default();
        *seen += 1;
        let included = included.entry(replacement).or_default();
        if *seen > *included {
            *included += 1;
            extra.push(replacement);
        }
    }
    own.iter().copied().chain(extra).cloned().collect()
}

/// Do two replacements overlap, so only one of them can be applied?
///
/// Identical replacements do not overlap, because they are applied once.
fn overlaps(a: &Replacement, b: &Replacement) -> bool {
    let (first, second) = if (a.offset, a.length) <= (b.offset, b.length) {
        (a, b)
    } else {
        (b, a)
    };
    first != second && second.offset < first.offset + first.length
}

/// Record why a `fix` was `skipped` on the note about the fix's diagnostic in the
/// analyzed `source` file, so the thread comment and PR review can mention it.
///
/// Nothing is recorded if no note about the diagnostic was found.
fn record_skipped_fix(
    source: &Arc<Mutex<FileObj>>,
    fix: &OtherFileFix,
    skipped: SkippedFix,
) -> Result<(), ClangCaptureError> {
    let Some(fix_note) = &fix.note else {
        return Ok(());
    };
    let mut source = source
        .lock()
        .map_err(|_| ClangCaptureError::MutexPoisoned)?;
    let note = source
        .tidy_advice
        .as_mut()
        .and_then(|advice| advice.notes.iter_mut().find(|n| is_same_note(n, fix_note)));
    if let Some(note) = note
        && !note.skipped_fixes.contains(&skipped)
    {
        note.skipped_fixes.push(skipped);
    }
    Ok(())
}

/// The accepted fixes from other files for one analyzed file.
#[derive(Default)]
struct Pending {
    /// The accepted fixes from other files, paired with the index of the analyzed
    /// file that suggested them.
    others: Vec<(usize, Replacement)>,
    /// Copies of the notes about the diagnostics that suggested the fixes,
    /// with the fixed lines in the analyzed file.
    notes: Vec<TidyNotification>,
}

impl Pending {
    /// Check that a `fix` does not overlap the file's `own` fixes (which take precedence)
    /// or a fix accepted before.
    fn check(&self, own: &[&Replacement], fix: &OtherFileFix) -> Result<(), Rejection> {
        if own
            .iter()
            .copied()
            .chain(self.others.iter().map(|(_, r)| r))
            .any(|r| overlaps(r, &fix.replacement))
        {
            return Err(Rejection::Overlaps);
        }
        Ok(())
    }

    /// Accept a `fix` (suggested while analyzing the file at `source`) that starts at `line`.
    fn add(&mut self, source: usize, fix: &OtherFileFix, line: u32) {
        self.others.push((source, fix.replacement.clone()));
        let Some(note) = &fix.note else {
            return;
        };
        let note = TidyNotification {
            fixed_lines: vec![line],
            skipped_fixes: vec![],
            ..note.clone()
        };
        if let Some(existing) = self.notes.iter_mut().find(|n| is_same_note(n, &note)) {
            if !existing.fixed_lines.contains(&line) {
                existing.fixed_lines.push(line);
            }
        } else {
            self.notes.push(note);
        }
    }
}

fn is_same_note(a: &TidyNotification, b: &TidyNotification) -> bool {
    a.filename == b.filename && a.line == b.line && a.diagnostic == b.diagnostic
}

/// Add the fixed lines of a `note` to the `notes` of the analyzed file named `file_name`.
///
/// A note about another file (eg. the source file that suggested the fix) is added,
/// so suggestions in a PR review can explain the fix; notes about other files are not
/// counted as this file's diagnostics. A note about this file is only merged into the
/// same note found by analyzing this file, so it is not counted twice.
fn merge_note(notes: &mut Vec<TidyNotification>, note: TidyNotification, file_name: &str) {
    if let Some(existing) = notes.iter_mut().find(|n| is_same_note(n, &note)) {
        for line in note.fixed_lines {
            if !existing.fixed_lines.contains(&line) {
                existing.fixed_lines.push(line);
            }
        }
    } else if note.filename != file_name {
        notes.push(note);
    }
}

fn file_name(file: &Arc<Mutex<FileObj>>) -> Result<String, ClangCaptureError> {
    Ok(file
        .lock()
        .map_err(|_| ClangCaptureError::MutexPoisoned)?
        .name
        .to_string_lossy()
        .to_string())
}

#[cfg(test)]
mod test;
