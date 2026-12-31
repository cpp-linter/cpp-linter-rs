//! Finds a compilation database in the repository, or makes one with CMake,
//! for runs that are not given `--database`.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Instant, SystemTime},
};

use super::CompilationUnit;
use crate::cli::ClangParams;

const DB_NAME: &str = "compile_commands.json";

/// Returns the folder of a compilation database for the repository at `repo_root`.
///
/// A database that already exists is preferred, because it was made with the
/// user's own build options. Without one, a project that uses CMake is configured
/// (not built) with CMake's defaults in [`ClangParams::CACHE_DIR`].
pub fn find_or_make(repo_root: &Path) -> Option<PathBuf> {
    if let Some(found) = find(repo_root) {
        log::info!(
            "Using the compilation database in ./{}",
            relative_to(repo_root, &found)
        );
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
    if is_usable(repo_root, repo_root) {
        return Some(repo_root.to_path_buf());
    }
    let mut found: Vec<(SystemTime, PathBuf)> = vec![];
    for folder in visible_folders(repo_root) {
        for dir in visible_folders(&folder).into_iter().chain([folder]) {
            if let Ok(modified) = fs::metadata(dir.join(DB_NAME)).and_then(|m| m.modified()) {
                found.push((modified, dir));
            }
        }
    }
    found.sort();
    found.into_iter().rev().map(|(_, dir)| dir).find(|dir| {
        let usable = is_usable(repo_root, dir);
        if !usable {
            log::warn!(
                "Not using ./{}/{DB_NAME}: it has no entries, or it was made in a folder that no longer exists.",
                relative_to(repo_root, dir)
            );
        }
        usable
    })
}

/// The folders in `dir` whose names do not start with a `.`
fn visible_folders(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return vec![];
    };
    entries
        .flatten()
        .filter(|entry| !entry.file_name().as_encoded_bytes().starts_with(b"."))
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}

/// Does `dir` have a database with entries, made for a folder that still exists?
///
/// clang-tidy does not analyze any file with an empty database, or with one from
/// another machine or from a checkout that has moved.
fn is_usable(repo_root: &Path, dir: &Path) -> bool {
    fs::read_to_string(dir.join(DB_NAME))
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<CompilationUnit>>(&text).ok())
        .and_then(|units| units.into_iter().next())
        // clang-tidy runs in the repo root, so a relative folder is relative to it.
        .is_some_and(|unit| repo_root.join(unit.directory).is_dir())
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
    // CMake leaves the last database as it is when the project no longer has entries.
    let _ = fs::remove_file(build.join(DB_NAME));
    let start = Instant::now();
    let output = Command::new("cmake")
        .arg("-S")
        .arg(repo_root)
        .arg("-B")
        .arg(&build)
        .arg("-DCMAKE_EXPORT_COMPILE_COMMANDS=ON")
        .stdin(Stdio::null())
        .output();
    let reason = match output {
        Err(e) => format!("cmake did not start ({e})"),
        Ok(output) if !output.status.success() => {
            let log = String::from_utf8_lossy(&output.stderr);
            log::debug!("{log}");
            // CMake's error message starts at the first "CMake Error" line.
            let error = log.find("CMake Error").map_or(&*log, |at| &log[at..]);
            format!("cmake failed.\n{}", error.trim_end())
        }
        Ok(_) if !is_usable(repo_root, &build) => {
            "CMake did not write one with entries (only its Makefile and Ninja generators do)."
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

    /// A database with an entry that was made in the given `dir`.
    fn db_made_in(dir: &Path) -> String {
        serde_json::json!([{"directory": dir, "file": "a.cpp"}]).to_string()
    }

    #[test]
    fn root_database_first() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        write_db(root, &db_made_in(root), 60);
        write_db(&root.join("build"), &db_made_in(root), 0);
        assert_eq!(find(root).unwrap(), root);
    }

    #[test]
    fn newest_database_in_folders() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        assert!(find(root).is_none());
        write_db(&root.join("build"), &db_made_in(root), 60);
        assert_eq!(find_or_make(root).unwrap(), root.join("build"));
        // a relative folder is relative to the repo root
        write_db(&root.join("out/Release"), &db_made_in(Path::new("out")), 30);
        assert_eq!(find(root).unwrap(), root.join("out/Release"));
        // hidden folders and deeper folders are not searched
        write_db(&root.join(".cache"), &db_made_in(root), 0);
        write_db(&root.join("build/.hidden"), &db_made_in(root), 0);
        write_db(&root.join("a/b/c"), &db_made_in(root), 0);
        assert_eq!(find(root).unwrap(), root.join("out/Release"));
    }

    #[test]
    fn unusable_databases_are_skipped() {
        try_init_logger();
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        write_db(&root.join("build"), &db_made_in(root), 60);
        // newer, but empty, made in another folder, or not a database
        write_db(&root.join("empty"), "[]", 30);
        write_db(&root.join("moved"), &db_made_in(&root.join("gone")), 20);
        write_db(&root.join("broken"), "{", 10);
        assert_eq!(find(root).unwrap(), root.join("build"));
        write_db(root, "[]", 0);
        assert_eq!(find(root).unwrap(), root.join("build"));
        fs::remove_dir_all(root.join("build")).unwrap();
        assert!(find_or_make(root).is_none());
    }

    #[test]
    fn cmake_makes_database() {
        try_init_logger();
        let tmp = TempDir::new().unwrap();
        // The real path, because CMake writes it in the database.
        let root = tmp.path().canonicalize().unwrap();
        fs::write(root.join("a.cpp"), "int a;\n").unwrap();
        fs::write(
            root.join("CMakeLists.txt"),
            "cmake_minimum_required(VERSION 3.10)\nproject(demo CXX)\nadd_library(demo a.cpp)\n",
        )
        .unwrap();
        let made = find_or_make(&root);
        if cfg!(windows) {
            // CMake's default generator on Windows (Visual Studio) does not write a database.
            return;
        }
        assert_eq!(made.unwrap(), root.join(".cpp-linter-cache/db"));
        // It is made again on the next run, not found.
        assert!(find(&root).is_none());
        // A project without a compiled language gets no database entries.
        fs::write(root.join("CMakeLists.txt"), "project(demo NONE)\n").unwrap();
        assert!(find_or_make(&root).is_none());
    }

    #[test]
    fn cmake_fails() {
        try_init_logger();
        let tmp = TempDir::new().unwrap();
        fs::write(
            tmp.path().join("CMakeLists.txt"),
            "message(FATAL_ERROR \"no luck\")\n",
        )
        .unwrap();
        assert!(find_or_make(tmp.path()).is_none());
        // cmake is not installed
        unsafe {
            std::env::set_var("PATH", "");
        }
        assert!(find_or_make(tmp.path()).is_none());
    }
}
