//! Finds a compilation database in the repository, or makes one with CMake,
//! for runs that are not given `--database`.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Instant, SystemTime},
};

use clang_tools_manager::utils::{lock_path, normalize_path};
use serde::Deserialize;

use crate::cli::ClangParams;

const DB_NAME: &str = "compile_commands.json";

/// How many lines of a CMake error are shown.
const MAX_ERROR_LINES: usize = 20;

/// An entry of a compilation database, with what clang-tidy needs to load it.
#[derive(Deserialize)]
struct Entry {
    directory: String,
    file: String,
    command: Option<String>,
    arguments: Option<Vec<String>>,
}

/// Returns the folder of a compilation database for the repository at `repo_root`.
///
/// A database that already exists is preferred, because it was made with the
/// user's own build options. Without one, a project that uses CMake is configured
/// (not built) with CMake's defaults in [`ClangParams::CACHE_DIR`].
pub fn find_or_make(repo_root: &Path) -> Option<PathBuf> {
    if let Some(found) = find(repo_root) {
        return Some(found);
    }
    if repo_root.join("CMakeLists.txt").is_file() {
        return make_with_cmake(repo_root);
    }
    None
}

/// Find the folder of a usable database in `repo_root`: the root itself, or else
/// the newest one in its visible folders, up to 2 levels deep (like `build/` or
/// `build/Release/`).
fn find(repo_root: &Path) -> Option<PathBuf> {
    let mut found: Vec<(SystemTime, PathBuf)> = vec![];
    for folder in visible_folders(repo_root) {
        for dir in visible_folders(&folder).into_iter().chain([folder]) {
            if let Ok(modified) = fs::metadata(dir.join(DB_NAME)).and_then(|m| m.modified()) {
                found.push((modified, dir));
            }
        }
    }
    found.sort();
    // The root first, then the newest first.
    let mut candidates = [repo_root.to_path_buf()]
        .into_iter()
        .chain(found.into_iter().rev().map(|(_, dir)| dir))
        .filter(|dir| dir.join(DB_NAME).is_file());
    let dir = candidates.by_ref().find(|dir| {
        let unusable = why_unusable(repo_root, dir);
        if let Some(reason) = &unusable {
            log::warn!(
                "Not using ./{}: {reason}.",
                relative_to(repo_root, &dir.join(DB_NAME))
            );
        }
        unusable.is_none()
    })?;
    let others = match candidates.count() {
        0 => String::new(),
        count => format!(" ({count} more found, pass --database to use another)"),
    };
    log::info!(
        "Using the compilation database in ./{}{others}",
        relative_to(repo_root, &dir)
    );
    Some(dir)
}

/// The folders in `dir` whose names do not start with a `.`
fn visible_folders(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| !entry.file_name().as_encoded_bytes().starts_with(b"."))
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}

/// Returns why clang-tidy cannot use the database in `dir` for this repository,
/// or [`None`] if it can.
///
/// clang-tidy loads a database only if every entry has a folder, a file and a
/// command. It then skips a file without an entry, and it crashes on a file whose
/// entry was made in a folder that no longer exists (eg. on another machine, or in
/// a checkout or a build folder that has moved). A database of another checkout
/// (eg. in a copy of its build folder) or of other code (eg. test data) describes
/// other files, so clang-tidy would use their options and headers.
fn why_unusable(repo_root: &Path, dir: &Path) -> Option<String> {
    let entries = fs::read_to_string(dir.join(DB_NAME))
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<Entry>>(&text).ok());
    let Some((entries, root)) = entries.zip(repo_root.canonicalize().ok()) else {
        return Some("it is not a valid compilation database".to_string());
    };
    let mut found = false;
    for entry in &entries {
        if entry.command.is_none() && entry.arguments.is_none() {
            return Some(format!(
                "its entry for {} has no \"command\" or \"arguments\"",
                entry.file
            ));
        }
        // clang-tidy runs in the repo root, so a relative folder is relative to it.
        let made_in = repo_root.join(&entry.directory);
        // An entry is for the file at its path without `..`, as clang-tidy reads it.
        let in_repo = normalize_path(&made_in.join(&entry.file))
            .canonicalize()
            .is_ok_and(|file| file.is_file() && file.starts_with(&root));
        if in_repo && !made_in.is_dir() {
            return Some(format!(
                "its entry for {} was made in {}, which no longer exists",
                entry.file, entry.directory
            ));
        }
        // clang-tidy finds an entry by the absolute path of its file as written.
        found |= in_repo && Path::new(&entry.directory).join(&entry.file).is_absolute();
    }
    (!found).then(|| "it has no entry for a file in this repository".to_string())
}

/// Configure the project with CMake to get a database that matches the sources.
///
/// This runs each time (a repeat is fast), so new files and options are picked up.
fn make_with_cmake(repo_root: &Path) -> Option<PathBuf> {
    let build = repo_root.join(ClangParams::CACHE_DIR).join("db");
    log::info!(
        "No compilation database found. Making one with CMake in ./{} (pass --auto-database=false to skip this).",
        relative_to(repo_root, &build)
    );
    // One run at a time: two CMake runs in the same folder break each other.
    let _lock = lock_path(&build);
    // The last database stays in place, because the clang-tidy of another run may be
    // reading it, and CMake replaces it in one step. CMake leaves it as it is when the
    // project no longer has entries, so its time is set back first to tell that apart.
    let database = build.join(DB_NAME);
    if let Ok(file) = fs::File::options().write(true).open(&database) {
        let _ = file.set_modified(SystemTime::UNIX_EPOCH);
    }
    let left_as_it_was = || {
        fs::metadata(&database)
            .and_then(|m| m.modified())
            .is_ok_and(|time| time == SystemTime::UNIX_EPOCH)
    };
    let start = Instant::now();
    let cmake = || {
        Command::new("cmake")
            .arg("-S")
            .arg(repo_root)
            .arg("-B")
            .arg(&build)
            .arg("-DCMAKE_EXPORT_COMPILE_COMMANDS=ON")
            .stdin(Stdio::null())
            .output()
    };
    let mut output = cmake();
    // CMake refuses the cache of a checkout that was moved or copied, so start again.
    if output.as_ref().is_ok_and(|output| {
        String::from_utf8_lossy(&output.stderr).contains("CMakeCache.txt directory")
    }) {
        let _ = fs::remove_dir_all(&build);
        output = cmake();
    }
    let reason = match output {
        Err(e) => format!("cmake did not start ({e})"),
        Ok(output) if !output.status.success() => {
            let log = String::from_utf8_lossy(&output.stderr);
            log::debug!("{log}");
            // CMake's error message starts at the first "CMake Error" line.
            let error = log.find("CMake Error").map_or(&*log, |at| &log[at..]);
            let mut lines = error.trim_end().lines();
            let shown = lines.by_ref().take(MAX_ERROR_LINES).collect::<Vec<_>>();
            let more = match lines.count() {
                0 => String::new(),
                count => format!("\n... ({count} more lines, shown with --verbosity=debug)"),
            };
            format!("cmake failed.\n{}{more}", shown.join("\n"))
        }
        Ok(_) if left_as_it_was() || why_unusable(repo_root, &build).is_some() => {
            "CMake did not write one with entries for this repository's files (only its Makefile and Ninja generators write one)."
                .to_string()
        }
        Ok(_) => {
            log::info!(
                "Made the compilation database in {:.1} s.",
                start.elapsed().as_secs_f32()
            );
            return Some(build);
        }
    };
    log::warn!("Could not make a compilation database: {reason}");
    None
}

/// The `path` in `repo_root` as shown in logs.
fn relative_to(repo_root: &Path, path: &Path) -> String {
    path.strip_prefix(repo_root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

#[cfg(test)]
mod test {
    #![allow(clippy::unwrap_used)]

    use std::{
        fs,
        path::Path,
        time::{Duration, SystemTime},
    };

    use clang_tools_manager::logger::try_init_logger;
    use tempfile::TempDir;

    use super::{DB_NAME, find, find_or_make};

    /// Write a database in `dir` that is `age` seconds old.
    fn write_db(dir: &Path, content: &str, age: u64) {
        fs::create_dir_all(dir).unwrap();
        let path = dir.join(DB_NAME);
        fs::write(&path, content).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age))
            .unwrap();
    }

    /// A database with an entry for `a.cpp` in the given `dir` of `root`, which is made.
    fn db_made_in(root: &Path, dir: &str) -> String {
        let dir = root.join(dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.cpp"), "").unwrap();
        serde_json::json!([{"directory": dir, "file": "a.cpp", "command": "c++ -c a.cpp"}])
            .to_string()
    }

    #[test]
    fn root_database_first() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        write_db(root, &db_made_in(root, "."), 60);
        write_db(&root.join("build"), &db_made_in(root, "."), 0);
        assert_eq!(find(root).unwrap(), root);
    }

    #[test]
    fn newest_database_in_folders() {
        try_init_logger();
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        assert!(find(root).is_none());
        write_db(&root.join("build"), &db_made_in(root, "."), 60);
        assert_eq!(find_or_make(root).unwrap(), root.join("build"));
        // a relative folder is relative to the repo root
        let relative = serde_json::json!([
            {"directory": ".", "file": root.join("a.cpp"), "arguments": ["c++", "-c", "a.cpp"]},
            // an entry for a file that is gone is not used, so its folder can be gone too
            {"directory": "gone", "file": "old.cpp", "command": "c++ -c old.cpp"},
        ]);
        write_db(&root.join("out/Release"), &relative.to_string(), 30);
        assert_eq!(find(root).unwrap(), root.join("out/Release"));
        // hidden folders and deeper folders are not searched
        write_db(&root.join(".cache"), &db_made_in(root, "."), 0);
        write_db(&root.join("build/.hidden"), &db_made_in(root, "."), 0);
        write_db(&root.join("a/b/c"), &db_made_in(root, "."), 0);
        assert_eq!(find(root).unwrap(), root.join("out/Release"));
    }

    #[test]
    fn unusable_databases_are_skipped() {
        try_init_logger();
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("repo");
        let root = root.as_path();
        fs::create_dir(root).unwrap();
        write_db(&root.join("build"), &db_made_in(root, "."), 60);
        let command = "c++ -c a.cpp";
        // newer, but empty or not a database
        write_db(&root.join("empty"), "[]", 30);
        write_db(&root.join("broken"), "{", 25);
        // an entry made in a folder that is gone, next to one that clang-tidy can use
        let a_cpp = root.join("a.cpp");
        let usable = serde_json::json!({"directory": root, "file": &a_cpp, "command": command});
        let gone = serde_json::json!([
            usable,
            {"directory": "gone", "file": &a_cpp, "command": command},
        ]);
        write_db(&root.join("moved"), &gone.to_string(), 20);
        let gone = serde_json::json!([
            usable,
            {"directory": root.join("gone"), "file": "../a.cpp", "command": command},
        ]);
        write_db(&root.join("moved-build"), &gone.to_string(), 15);
        // an entry without a command, with which clang-tidy does not load the others
        let no_command = serde_json::json!([usable, {"directory": root, "file": "b.c"}]);
        write_db(&root.join("no-command"), &no_command.to_string(), 10);
        // a relative path, which clang-tidy does not find
        write_db(
            &root.join("relative"),
            r#"[{"directory": ".", "file": "a.cpp", "command": "c++ -c a.cpp"}]"#,
            6,
        );
        // for a file that is not there (eg. test data), or of another checkout
        let missing =
            serde_json::json!([{"directory": root, "file": "b.c", "command": "cc -c b.c"}]);
        write_db(&root.join("tests"), &missing.to_string(), 5);
        let other = tmp.path().join("other");
        write_db(
            &root.join("copied"),
            &db_made_in(&other, other.to_str().unwrap()),
            4,
        );
        assert_eq!(find(root).unwrap(), root.join("build"));
        write_db(root, "[]", 0);
        assert_eq!(find(root).unwrap(), root.join("build"));
        fs::remove_dir_all(root.join("build")).unwrap();
        assert!(find_or_make(root).is_none());
    }

    // CMake's default generator on Windows (Visual Studio) does not write a database.
    #[cfg(not(windows))]
    #[test]
    fn cmake_makes_database() {
        try_init_logger();
        let tmp = TempDir::new().unwrap();
        // The real path, because CMake writes it in the database.
        let root = tmp.path().canonicalize().unwrap().join("repo");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("a.cpp"), "int a;\n").unwrap();
        fs::write(
            root.join("CMakeLists.txt"),
            "cmake_minimum_required(VERSION 3.10)\nproject(demo CXX)\nadd_library(demo a.cpp)\n",
        )
        .unwrap();
        assert_eq!(
            find_or_make(&root).unwrap(),
            root.join(".cpp-linter-cache/db")
        );
        // It is made again on the next run, not found.
        assert!(find(&root).is_none());
        // CMake refuses the cache of a checkout that has moved, so it is cleared.
        let moved = root.with_file_name("moved");
        fs::rename(&root, &moved).unwrap();
        let root = moved;
        assert_eq!(
            find_or_make(&root).unwrap(),
            root.join(".cpp-linter-cache/db")
        );
        // A project without a compiled language gets no database entries.
        fs::write(root.join("CMakeLists.txt"), "project(demo NONE)\n").unwrap();
        assert!(find_or_make(&root).is_none());
    }

    // Runs at the same time wait for each other, and all get the database.
    #[cfg(not(windows))]
    #[test]
    fn cmake_runs_at_once() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        fs::write(root.join("a.cpp"), "int a;\n").unwrap();
        fs::write(
            root.join("CMakeLists.txt"),
            "cmake_minimum_required(VERSION 3.10)\nproject(demo CXX)\nadd_library(demo a.cpp)\n",
        )
        .unwrap();
        std::thread::scope(|scope| {
            let runs = [(); 4].map(|_| scope.spawn(|| find_or_make(&root)));
            for run in runs {
                assert!(run.join().unwrap().is_some());
            }
        });
    }

    #[test]
    fn cmake_fails() {
        try_init_logger();
        let tmp = TempDir::new().unwrap();
        let cmake_lists = tmp.path().join("CMakeLists.txt");
        fs::write(&cmake_lists, "message(FATAL_ERROR \"no luck\")\n").unwrap();
        assert!(find_or_make(tmp.path()).is_none());
        // more errors than are shown
        fs::write(&cmake_lists, "message(SEND_ERROR \"no luck\")\n".repeat(30)).unwrap();
        assert!(find_or_make(tmp.path()).is_none());
        // cmake is not installed
        unsafe {
            std::env::set_var("PATH", "");
        }
        assert!(find_or_make(tmp.path()).is_none());
    }
}
