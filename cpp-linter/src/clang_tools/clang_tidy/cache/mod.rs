//! A cache of clang-tidy results.
//!
//! clang-tidy is slow, and most runs check files that did not change since the last
//! run. So the results of each run are kept in the cache directory
//! ([`ClangParams::CACHE_DIR`]), one entry per checked file. The next run reuses an
//! entry if nothing that could change clang-tidy's results has changed. Like the
//! direct mode of ccache, this is checked in two steps:
//!
//! 1. The entry's key is a hash of the clang-tidy version, the clang-tidy arguments
//!    (including `--line-filter`), the compilation database, the `.clang-tidy` and
//!    `.clang-format` files that apply to the checked file, and the checked file
//!    itself.
//! 2. The entry also lists every header that the checked file opened in the last run
//!    (as printed by `--extra-arg=-H`). The entry is only used if none of these
//!    headers changed either.
//!
//! The cache is skipped (but clang-tidy still runs) when the clang-tidy version is
//! unknown, the compilation database uses the MSVC driver (which has no `-H`), or a
//! header is forced in with `-include` or `-imacros` without a precompiled header
//! (`-H` does not list the headers that such a header includes).
//!
//! Known limits: a new header that shadows another one in the include path (or that
//! `__has_include` looked for), and changes to environment variables, do not
//! invalidate an entry.

use std::{
    collections::{HashMap, HashSet},
    fs,
    hash::Hash,
    path::{Component, Path, PathBuf},
    process::Command,
    sync::{Arc, LazyLock, Mutex},
    time::SystemTime,
};

use clang_tools_manager::{ClangTool, utils::normalize_path};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::CompilationUnit;
use crate::{cli::ClangParams, common_fs::FileObj};

/// Bump this to discard every entry written by an older cpp-linter.
const FORMAT: u32 = 1;

/// The clang-tidy argument that lists the opened headers on stderr.
pub(super) const LIST_HEADERS_ARG: &str = "--extra-arg=-H";

/// The name of the folder (in [`ClangParams::CACHE_DIR`]) for clang-tidy results.
const TIDY_DIR: &str = "tidy";

/// The output of a clang-tidy run, fresh or from the cache.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct TidyRun {
    pub stdout: Vec<u8>,
    /// clang-tidy's stderr, without the list of headers.
    pub stderr: String,
    pub success: bool,
    /// The exported fixes (YAML), if clang-tidy exported any.
    pub fixes: Option<String>,
}

/// A cache entry, as stored in a JSON file.
#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    format: u32,
    key: String,
    headers: Vec<Header>,
    stdout: String,
    stderr: String,
    success: bool,
    fixes: Option<String>,
}

/// A header opened by the checked file, and the hash of its content.
#[derive(Debug, Serialize, Deserialize)]
struct Header {
    path: PathBuf,
    hash: String,
}

/// The cache entry for one checked file.
#[derive(Debug)]
pub(super) struct TidyCache {
    /// The entry's JSON file.
    path: PathBuf,
    /// The hash of everything (except headers) that the results depend on.
    key: String,
    /// The folders that relative header paths may be relative to.
    bases: Vec<PathBuf>,
    /// The absolute path of the checked file.
    target: PathBuf,
    /// The files (besides the checked file) whose content is in the key.
    inputs: Vec<PathBuf>,
}

impl TidyCache {
    /// Prepare the cache entry for running `cmd` on `file`.
    ///
    /// `cmd` is the clang-tidy command, without [`LIST_HEADERS_ARG`].
    /// `content` is the content of the checked file.
    ///
    /// Returns [`None`] if the results of `cmd` should not be cached.
    pub(super) fn new(
        file: &FileObj,
        clang_params: &ClangParams,
        cmd: &Command,
        content: &[u8],
    ) -> Option<Self> {
        let version = tool_version(Path::new(cmd.get_program()))?;
        let working_dir = std::path::absolute(&clang_params.repo_root).ok()?;
        let target = normalize_path(&working_dir.join(&file.name));
        if clang_params
            .extra_args
            .iter()
            .any(|arg| is_msvc_arg(&arg.to_lowercase()))
        {
            return None;
        }

        let mut key = KeyHasher::default();
        key.add(FORMAT.to_string());
        key.add(env!("CARGO_PKG_VERSION"));
        key.add(&version);
        key.add(working_dir.as_os_str().as_encoded_bytes());
        let mut skip_next = false;
        for arg in cmd.get_args() {
            if std::mem::take(&mut skip_next) {
                continue;
            }
            if arg == "--export-fixes" {
                // The path of the exported fixes does not change the results.
                skip_next = true;
                continue;
            }
            key.add(arg.as_encoded_bytes());
        }
        key.add(file.name.as_os_str().as_encoded_bytes());
        key.add(content);

        // The compilation database, as clang-tidy would find it.
        let databases = match &clang_params.database {
            Some(db) => {
                let db = working_dir.join(db);
                if db.is_dir() {
                    vec![
                        db.join("compile_commands.json"),
                        db.join("compile_flags.txt"),
                    ]
                } else {
                    vec![db]
                }
            }
            None => target
                .ancestors()
                .skip(1)
                .flat_map(|dir| {
                    [
                        dir.join("compile_commands.json"),
                        dir.join("compile_flags.txt"),
                    ]
                })
                .collect(),
        };
        // Relative header paths are relative to the compilation unit's directory.
        let mut bases = units_of(&target, &clang_params.database_json);
        bases.push(working_dir.clone());

        // Files that the compile commands read, but `-H` does not list.
        let mut side_inputs = vec![];
        let mut inputs = vec![];
        for db in databases {
            if let Some(hash) = file_hash(&db) {
                if uses_msvc(&db, &hash) {
                    return None;
                }
                key.add(db.as_os_str().as_encoded_bytes());
                key.add(&hash);
                side_inputs.extend(db_side_inputs(&db, &hash, &target));
                inputs.push(db);
            }
        }
        for base in &bases {
            side_inputs.extend(side_inputs_of(&clang_params.extra_args, base));
        }
        let mut side_files = vec![];
        side_input_files(&side_inputs, 0, &mut side_files)?;
        for input in side_files {
            key.add(input.as_os_str().as_encoded_bytes());
            // An empty hash means that the file does not exist.
            key.add(file_hash(&input).unwrap_or_default());
            inputs.push(input);
        }
        // The config files that apply to the checked file.
        for dir in target.ancestors().skip(1) {
            for name in [".clang-tidy", ".clang-format", "_clang-format"] {
                let config = dir.join(name);
                if let Some(hash) = file_hash(&config) {
                    key.add(config.as_os_str().as_encoded_bytes());
                    key.add(hash);
                    inputs.push(config);
                }
            }
        }

        let path = clang_params
            .repo_root
            .join(ClangParams::CACHE_DIR)
            .join(TIDY_DIR)
            .join(format!(
                "{}.json",
                &hex(Sha256::digest(file.name.as_os_str().as_encoded_bytes()))[..32]
            ));
        Some(Self {
            path,
            key: key.finish(),
            bases,
            target,
            inputs,
        })
    }

    /// Get the cached results, if they are still valid.
    pub(super) fn load(&self) -> Option<TidyRun> {
        let json = fs::read(&self.path).ok()?;
        let entry: Entry = serde_json::from_slice(&json).ok()?;
        if entry.format != FORMAT || entry.key != self.key {
            return None;
        }
        for header in &entry.headers {
            // An empty hash means that the file did not exist.
            if file_hash(&header.path).unwrap_or_default() != header.hash {
                return None;
            }
        }
        Some(TidyRun {
            stdout: entry.stdout.into_bytes(),
            stderr: entry.stderr,
            success: entry.success,
            fixes: entry.fixes,
        })
    }

    /// Store the results of a fresh run.
    ///
    /// `raw_stderr` is clang-tidy's stderr, including the list of opened headers.
    /// `started` is a time before the checked file was read and clang-tidy started.
    pub(super) fn store(
        &self,
        run: &TidyRun,
        raw_stderr: &str,
        started: SystemTime,
    ) -> Result<(), String> {
        let stdout = String::from_utf8(run.stdout.clone())
            .map_err(|_| String::from("clang-tidy's output is not UTF-8"))?;
        // A file changed while clang-tidy ran would be stored with its new hash (or
        // key) but the results of its old content.
        let changed = |path: &Path| {
            fs::metadata(path)
                .and_then(|meta| meta.modified())
                .is_ok_and(|modified| modified >= started)
        };
        if changed(&self.target) {
            return Err(String::from("the file changed while clang-tidy ran"));
        }
        if let Some(input) = self.inputs.iter().find(|input| changed(input)) {
            return Err(format!("{} changed while clang-tidy ran", input.display()));
        }
        let mut headers: Vec<Header> = vec![];
        let mut seen = HashSet::new();
        for listed in listed_headers(raw_stderr) {
            let paths = self.resolve(listed);
            if paths.is_empty() {
                return Err(format!("could not find the header {listed}"));
            }
            for path in paths {
                if !seen.insert(fs::canonicalize(&path).unwrap_or_else(|_| path.clone())) {
                    continue;
                }
                let hash = (!changed(&path))
                    .then(|| file_hash(&path))
                    .flatten()
                    .filter(|_| !changed(&path))
                    .ok_or_else(|| format!("{listed} changed while clang-tidy ran"))?;
                headers.push(Header { path, hash });
            }
        }
        headers.extend(self.header_configs(&headers));
        let entry = Entry {
            format: FORMAT,
            key: self.key.clone(),
            headers,
            stdout,
            stderr: run.stderr.clone(),
            success: run.success,
            fixes: run.fixes.clone(),
        };
        let json = serde_json::to_vec(&entry).map_err(|e| e.to_string())?;
        let dir = self
            .path
            .parent()
            .ok_or_else(|| String::from("unknown cache folder"))?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        // Write a temporary file first, so a reader never sees a partial entry.
        let mut tmp = self.path.clone().into_os_string();
        tmp.push(format!(".{}.tmp", std::process::id()));
        fs::write(&tmp, json).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            e.to_string()
        })
    }

    /// Get the absolute paths that a header listed by clang-tidy may be.
    ///
    /// A relative path may be relative to any of the compilation units' folders (when
    /// the file has more than one unit), so every existing match is returned. Extra
    /// matches only make the entry stricter.
    ///
    /// `..` is left for the OS to resolve: a lexical `..` is wrong after a symbolic link,
    /// eg. `/../lib/gcc/x86_64-linux-gnu/13/../../../../include` is `/usr/include` if
    /// `/lib` links to `/usr/lib`. clang lists such paths when the compiler in the
    /// compilation database has no folder (like `c++` in Meson's databases).
    fn resolve(&self, listed: &str) -> Vec<PathBuf> {
        let listed = Path::new(listed);
        if listed.is_absolute() {
            let path = without_cur_dirs(listed);
            return if path.is_file() { vec![path] } else { vec![] };
        }
        let mut found: Vec<PathBuf> = vec![];
        for base in &self.bases {
            let path = without_cur_dirs(&base.join(listed));
            if path.is_file() && !found.contains(&path) {
                found.push(path);
            }
        }
        found
    }

    /// The `.clang-tidy` files that could apply to the headers in the repository.
    ///
    /// Some checks (eg. readability-identifier-naming) use the configuration of the
    /// header's folder for code in that header. Missing files are listed with an empty
    /// hash, so that adding one later is noticed. The folders that contain the checked
    /// file are left out, since their configuration is in the key.
    fn header_configs(&self, headers: &[Header]) -> Vec<Header> {
        let Some(working_dir) = self.bases.last() else {
            return vec![];
        };
        let mut seen = HashSet::new();
        let mut configs = vec![];
        for header in headers {
            if !header.path.starts_with(working_dir) {
                continue;
            }
            for dir in header.path.ancestors().skip(1) {
                if self.target.starts_with(dir) || !seen.insert(dir.to_path_buf()) {
                    break;
                }
                let path = dir.join(".clang-tidy");
                let hash = file_hash(&path).unwrap_or_default();
                configs.push(Header { path, hash });
            }
        }
        configs
    }
}

/// Remove the `.` components of a path (but not `..`, see [`TidyCache::resolve`]).
fn without_cur_dirs(path: &Path) -> PathBuf {
    path.components()
        .filter(|part| *part != Component::CurDir)
        .collect()
}

/// A file that a compile command reads, but `-H` does not list.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SideInput {
    /// A response file (`@file`) and the folder that its relative paths start from.
    Response(PathBuf, PathBuf),
    /// A forced include (`-include`, `-imacros` or `-include-pch`).
    Forced(PathBuf),
    /// A forced include (not a precompiled header) whose own includes are unknown:
    /// `-H` does not list them.
    Untracked,
}

/// Get the response files and forced includes in `args`.
///
/// Relative paths are resolved from `dir`, the folder that the command runs in.
fn side_inputs_of(args: &[String], dir: &Path) -> Vec<SideInput> {
    const FORCED: [&str; 3] = ["-include", "-imacros", "-include-pch"];
    // `--include` is the same as `-include`.
    let option = |opt: &str| {
        let opt = opt
            .strip_prefix('-')
            .filter(|o| o.starts_with('-'))
            .unwrap_or(opt);
        FORCED.iter().find(|forced| **forced == opt).copied()
    };
    let mut found = vec![];
    let (mut has_pch, mut has_header) = (false, false);
    // `-Xclang` passes the next argument to the compiler itself. CMake uses it for
    // precompiled headers: `-Xclang -include-pch -Xclang <file> -Xclang -include ...`.
    let mut args = args.iter().filter(|arg| *arg != "-Xclang");
    while let Some(arg) = args.next() {
        if let Some(file) = arg.strip_prefix('@') {
            found.push(SideInput::Response(dir.join(file), dir.to_path_buf()));
            continue;
        }
        let forced = if let Some(opt) = option(arg) {
            args.next().map(|file| (opt, file.as_str()))
        } else if let Some((opt, value)) = arg.split_once('=')
            && let Some(opt) = option(opt)
        {
            Some((opt, value))
        } else {
            FORCED.iter().find_map(|opt| {
                arg.strip_prefix(opt)
                    .filter(|rest| !rest.is_empty() && !rest.starts_with('-'))
                    .map(|rest| (*opt, rest))
            })
        };
        if let Some((opt, file)) = forced {
            if opt == "-include-pch" {
                has_pch = true;
            } else {
                has_header = true;
            }
            found.push(SideInput::Forced(dir.join(file)));
        }
    }
    // With a precompiled header (like CMake's), the forced header is the one that the
    // precompiled header was made from: its includes are in the precompiled header.
    if has_header && !has_pch {
        found.push(SideInput::Untracked);
    }
    found
}

/// Get the side inputs of the commands for `target` in a compilation database.
///
/// If no command is for `target`, clang-tidy borrows the command of a similar file, so
/// the side inputs of every command are returned. `hash` is the hash of the database's
/// content.
fn db_side_inputs(db: &Path, hash: &str, target: &Path) -> Vec<SideInput> {
    // The side inputs of each command, by the absolute path of the command's file.
    type Commands = Vec<(PathBuf, Vec<SideInput>)>;
    type Seen = HashMap<(PathBuf, String), Arc<Commands>>;
    static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(Mutex::default);
    let id = (db.to_path_buf(), hash.to_string());
    let cached = SEEN.lock().ok().and_then(|seen| seen.get(&id).cloned());
    let commands = cached.unwrap_or_else(|| {
        let commands = Arc::new(db_commands(db));
        remember(&SEEN, id, commands.clone());
        commands
    });
    let mut found = vec![];
    let mut add = |inputs: &[SideInput]| {
        for input in inputs {
            if !found.contains(input) {
                found.push(input.clone());
            }
        }
    };
    let mut matched = false;
    for (file, inputs) in commands.iter() {
        if file == target {
            matched = true;
            add(inputs);
        }
    }
    if !matched {
        for (_, inputs) in commands.iter() {
            add(inputs);
        }
    }
    found
}

/// Get the side inputs of each command in a compilation database, by the absolute path
/// of the command's file. The commands of `compile_flags.txt` are for any file.
fn db_commands(db: &Path) -> Vec<(PathBuf, Vec<SideInput>)> {
    let content = fs::read_to_string(db).unwrap_or_default();
    if db
        .file_name()
        .is_some_and(|name| name == "compile_flags.txt")
    {
        let args: Vec<String> = content.lines().map(String::from).collect();
        let dir = db.parent().unwrap_or(Path::new(""));
        return vec![(PathBuf::new(), side_inputs_of(&args, dir))];
    }
    let Ok(units) = serde_json::from_str::<Vec<serde_json::Value>>(&content) else {
        return vec![];
    };
    let mut commands = vec![];
    for unit in units {
        let text = |name: &str| {
            unit.get(name)
                .and_then(|value| value.as_str())
                .unwrap_or("")
        };
        let dir = Path::new(text("directory"));
        let args = match unit.get("arguments").and_then(|args| args.as_array()) {
            Some(args) => args
                .iter()
                .filter_map(|arg| arg.as_str().map(String::from))
                .collect(),
            None => split_command(text("command")),
        };
        let file = normalize_path(&dir.join(text("file")));
        commands.push((file, side_inputs_of(&args, dir)));
    }
    commands
}

/// Get the files to add to the key for `inputs`, following nested response files.
///
/// Returns [`None`] if a forced include does not exist where it is named: clang would
/// search the include path for it, so its changes could not be noticed.
fn side_input_files(inputs: &[SideInput], depth: u8, files: &mut Vec<PathBuf>) -> Option<()> {
    for input in inputs {
        match input {
            SideInput::Untracked => return None,
            SideInput::Forced(path) => {
                if !path.is_file() {
                    return None;
                }
                files.push(path.clone());
            }
            SideInput::Response(path, dir) => {
                files.push(path.clone());
                if depth < 8 {
                    side_input_files(&response_inputs(path, dir), depth + 1, files)?;
                }
            }
        }
    }
    Some(())
}

/// Get the side inputs of the arguments in a response file.
///
/// The result is remembered for the file's content, since many commands may use the
/// same response file.
fn response_inputs(path: &Path, dir: &Path) -> Arc<Vec<SideInput>> {
    type Seen = HashMap<(PathBuf, PathBuf, String), Arc<Vec<SideInput>>>;
    static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(Mutex::default);
    let Some(hash) = file_hash(path) else {
        return Arc::default();
    };
    let id = (path.to_path_buf(), dir.to_path_buf(), hash);
    if let Some(found) = SEEN.lock().ok().and_then(|seen| seen.get(&id).cloned()) {
        return found;
    }
    let content = fs::read_to_string(path).unwrap_or_default();
    let found = Arc::new(side_inputs_of(&split_command(&content), dir));
    remember(&SEEN, id, found.clone());
    found
}

/// Split a command line into arguments, like clang does for a compilation database.
///
/// Quotes group words. A backslash escapes the next character, except on Windows,
/// where it only escapes a quote (so `C:\path` stays as it is).
fn split_command(command: &str) -> Vec<String> {
    let mut args = vec![];
    let mut arg = String::new();
    let mut in_arg = false;
    let mut quote = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"') | None, '\\') if !cfg!(windows) || chars.peek() == Some(&'"') => {
                if let Some(next) = chars.next() {
                    arg.push(next);
                }
                in_arg = true;
            }
            (Some(_), c) => arg.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                in_arg = true;
            }
            (None, c) if c.is_whitespace() => {
                if in_arg {
                    args.push(std::mem::take(&mut arg));
                    in_arg = false;
                }
            }
            (None, c) => {
                arg.push(c);
                in_arg = true;
            }
        }
    }
    if in_arg {
        args.push(arg);
    }
    args
}

/// Remove the list of opened headers (from [`LIST_HEADERS_ARG`]) from clang-tidy's stderr.
pub(super) fn strip_header_list(stderr: &str) -> String {
    let mut out = String::with_capacity(stderr.len());
    for line in stderr.split_inclusive('\n') {
        if header_line(line).is_none() {
            out.push_str(line);
        }
    }
    out
}

/// Get the header path from a line of `-H` output (eg. `.. /usr/include/stdio.h`).
fn header_line(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches('.');
    if rest.len() == line.len() {
        return None;
    }
    let path = rest.strip_prefix(' ')?.trim_end_matches(['\r', '\n']);
    (!path.is_empty()).then_some(path)
}

/// Get the paths of the headers listed in clang-tidy's stderr.
fn listed_headers(stderr: &str) -> impl Iterator<Item = &str> {
    stderr.lines().filter_map(header_line)
}

/// Get the build directories of the compilation units for `target`.
fn units_of(target: &Path, database_json: &Option<Vec<CompilationUnit>>) -> Vec<PathBuf> {
    let Some(units) = database_json else {
        return vec![];
    };
    let mut dirs = vec![];
    for unit in units {
        let dir = PathBuf::from(&unit.directory);
        if normalize_path(&dir.join(&unit.file)) == target && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    if dirs.is_empty() {
        // clang-tidy borrows the command of a similar unit for a file that is not in the
        // database (eg. a header), and runs it in that unit's folder. That folder is
        // only known for sure if every unit uses the same one.
        let mut all = units.iter().map(|unit| PathBuf::from(&unit.directory));
        if let Some(first) = all.next()
            && all.all(|dir| dir == first)
        {
            dirs.push(first);
        }
    }
    dirs
}

/// Does this (lower case) compiler argument select the MSVC driver?
fn is_msvc_arg(arg: &str) -> bool {
    arg.contains("--driver-mode=cl")
}

/// Does this compilation database use the MSVC driver (clang-cl or cl.exe)?
///
/// The MSVC driver has no `-H` option, so the opened headers could not be listed.
/// `hash` is the hash of the database's content.
fn uses_msvc(db: &Path, hash: &str) -> bool {
    static SEEN: LazyLock<Mutex<HashMap<(PathBuf, String), bool>>> = LazyLock::new(Mutex::default);
    let id = (db.to_path_buf(), hash.to_string());
    if let Some(found) = SEEN.lock().ok().and_then(|seen| seen.get(&id).copied()) {
        return found;
    }
    let found = fs::read(db).is_ok_and(|content| {
        let content = String::from_utf8_lossy(&content).to_lowercase();
        is_msvc_arg(&content) || content.contains("clang-cl") || content.contains("cl.exe")
    });
    remember(&SEEN, id, found);
    found
}

/// Get the output of `clang-tidy --version`, if it ran.
fn tool_version(program: &Path) -> Option<String> {
    static VERSIONS: LazyLock<Mutex<HashMap<PathBuf, Option<String>>>> =
        LazyLock::new(Mutex::default);
    if let Some(version) = VERSIONS
        .lock()
        .ok()
        .and_then(|versions| versions.get(program).cloned())
    {
        return version;
    }
    let version = ClangTool::ClangTidy
        .capture_version_output(program)
        .ok()
        .map(|output| output.trim().to_string())
        .filter(|output| !output.is_empty());
    remember(&VERSIONS, program.to_path_buf(), version.clone());
    version
}

/// Get the hash of a file's content, or [`None`] if it is not a readable file.
///
/// Many checked files open the same headers, so hashes are reused while the file's
/// size and modification time stay the same.
fn file_hash(path: &Path) -> Option<String> {
    type Stamp = (u64, Option<SystemTime>);
    static HASHES: LazyLock<Mutex<HashMap<PathBuf, (Stamp, String)>>> =
        LazyLock::new(Mutex::default);
    let meta = fs::metadata(path).ok().filter(|meta| meta.is_file())?;
    let stamp = (meta.len(), meta.modified().ok());
    if let Some(hash) = HASHES.lock().ok().and_then(|hashes| {
        hashes
            .get(path)
            .filter(|(known, _)| stamp.1.is_some() && *known == stamp)
            .map(|(_, hash)| hash.clone())
    }) {
        return Some(hash);
    }
    let hash = hex(Sha256::digest(fs::read(path).ok()?));
    remember(&HASHES, path.to_path_buf(), (stamp, hash.clone()));
    Some(hash)
}

/// Remember a value for later calls of the same function.
///
/// A poisoned lock is left alone: the value is just worked out again next time.
fn remember<K: Eq + Hash, V>(memo: &Mutex<HashMap<K, V>>, key: K, value: V) {
    if let Ok(mut memo) = memo.lock() {
        memo.insert(key, value);
    }
}

/// Format bytes as lower case hexadecimal.
fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Hashes a list of values, so that no two lists give the same input to the hash.
#[derive(Default)]
struct KeyHasher(Sha256);

impl KeyHasher {
    fn add(&mut self, value: impl AsRef<[u8]>) {
        let value = value.as_ref();
        self.0.update((value.len() as u64).to_le_bytes());
        self.0.update(value);
    }

    fn finish(self) -> String {
        hex(self.0.finalize())
    }
}

#[cfg(test)]
mod test;
