<!-- markdownlint-disable MD041 -->

[lines-changed-only]: cli.md#-l-lines-changed-only
[files-changed-only]: cli.md#-f-files-changed-only
[version]: cli.md#-v-version
[mod-sys]: cli.md#-mod-sys
[no-mod-sys]: cli.md#-no-mod-sys
[ignore]: cli.md#-i-ignore
[tidy-checks]: cli.md#-c-tidy-checks
[style]: cli.md#-s-style
[database]: cli.md#-p-database
[auto-database]: cli.md#-auto-database
[repo-root]: cli.md#-r-repo-root
[pr-review]: cli.md#-p-pr-review
[gen-patch]: cli.md#-gen-patch
[fix]: cli.md#-f-fix
[sarif-file]: cli.md#-sarif-file
[code-quality-file]: cli.md#-code-quality-file
[gen-patch-path]: cli.md#-gen-patch-path
[summary-output-file]: cli.md#-o-summary-output-file
[quick-start]: index.md#quick-start

# Migrating from v1

This page lists what changes when moving from cpp-linter v1 (the Python package) to v2 (this Rust
project). Most options keep their names, short flags and meaning, so many command lines work
unchanged. The sections below cover the differences.

## Installing v2

v2 keeps the package name and the command of v1. On PyPI it is still `cpp-linter`, and it still
installs a `cpp-linter` command, so `pip install --upgrade cpp-linter` moves to v2. v2 needs
Python 3.10 or later; on an older Python, pip keeps v1. To stay on v1, pin the version:

```shell
pip install "cpp-linter<2"
```

v2 can also be installed with cargo, as a pre-built binary, or from npm. See
[Quick start][quick-start] for these commands.

cpp-linter-action v2 keeps using cpp-linter v1, and cpp-linter-action v3 uses v2. See the action's
[Migrating to v3](https://cpp-linter.github.io/cpp-linter-action/migration/) guide.

### Python API

v1 is a Python package, so some scripts import its modules, such as `cpp_linter.rest_api`. The v2
Python package only provides `cpp_linter.main()`. Scripts that import other v1 modules need to run
cpp-linter as a command or call `main()` instead. `main()` takes an optional list of strings that
starts with the program name, like `sys.argv`:

```python
import cpp_linter

cpp_linter.main(["cpp-linter", "--style=file", "src/main.cpp"])
```

If cpp-linter fails, `main()` raises an `OSError`. Invalid arguments and `--help` exit the Python
process, as they exit the command.

## Deprecated options

| v1 option | v2 behavior | What to do |
|---|---|---|
| `-j`, `--jobs` | Files are always analyzed in parallel. The value is still parsed as an integer, then ignored with a deprecation warning. | Remove the option. |

## Renamed or merged options

| v1 option | v2 option | Notes |
|---|---|---|
| `-d`, `--tidy-review` | [`-P`, `--pr-review`][pr-review] | v2 posts one review with suggestions from both clang-tidy and clang-format. The old names still work as aliases of `--pr-review`, so `-d true` now also enables clang-format suggestions. |
| `-m`, `--format-review` | [`-P`, `--pr-review`][pr-review] | Same as above. `-m true` now also enables clang-tidy suggestions. |

The old names can still be given together, as in v1 (for example
`--tidy-review=true --format-review=false`). Reviews are enabled if any of the given values is
`true`.

## Changed defaults

| Option | v1 default | v2 default |
|---|---|---|
| [`-l`, `--lines-changed-only`][lines-changed-only] | `false` | `true` |
| [`-i`, `--ignore`][ignore] | `.github` | `.github` and `target` |
| [`-c`, `--tidy-checks`][tidy-checks] | includes `clang-analyzer-*` | no `clang-analyzer-*` |

Because `--lines-changed-only` is `true` by default and implies
[`--files-changed-only`][files-changed-only], v2 analyzes only the added lines of changed files
unless told otherwise. To keep the v1 behavior of analyzing every line of every source file,
including files under `target`, pass:

```shell
cpp-linter --lines-changed-only=false --files-changed-only=false --ignore=.github
```

The default [`--tidy-checks`][tidy-checks] no longer adds the Clang Static Analyzer checks
(`clang-analyzer-*`), because they can make clang-tidy many times slower. clang-tidy 22 and newer
also leave them out of their own defaults, so with those versions they only run if a `.clang-tidy`
file or `--tidy-checks` enables them. clang-tidy 21 and older still enable them by default; add
`-clang-analyzer-*` to `--tidy-checks` to turn them off there. To keep them with any version, add
them back:

```shell
cpp-linter --tidy-checks="boost-*,bugprone-*,performance-*,readability-*,portability-*,modernize-*,clang-analyzer-*,cppcoreguidelines-*"
```

## Invalid option values stop the run

v1 accepted any value for [`--lines-changed-only`][lines-changed-only] and treated an unknown one
as `false`. It also kept going when [`--version`][version] was not a version or a path.

v2 checks these values before it starts. `--lines-changed-only` takes `true`, `false` or `diff`, and
`--version` takes a version requirement or a path. Any other value prints an error and exits with
code 2, so a typo in a workflow input fails the job instead of being ignored.

## Fixes also include clang-tidy

In v1, [`-F`, `--fix`][fix] applied clang-format fixes in place, editing the files in the working
tree. In v2, it also applies the clang-tidy fixes, like `clang-tidy --fix`. Nothing is staged or
committed, and the changed files are listed in the log.

To get the fixes as a patch instead, without changing the files, use [`--gen-patch`][gen-patch].
It writes one patch file that combines the clang-format and clang-tidy fixes. Its path is printed
in the log and, in CI, set as the `fix-patch-path` output. By default the patch is written to
`.cpp-linter-cache/auto-fix.patch` in the [`--repo-root`][repo-root] folder.
[`--gen-patch-path`][gen-patch-path] (or the `GEN_PATCH_PATH` environment variable) chooses another
path and implies `--gen-patch`.

A clang-tidy fix can also change a file that was not analyzed. Those parts are left out of the
patch (and not applied by `--fix`), and listed as skipped in the log and in the comments,
so apply them by hand.

## Clang tools are installed for you

v1 expects clang-format and clang-tidy to be installed already, for example with
[clang-tools-pip](https://github.com/cpp-linter/clang-tools-pip). `--version` only selects which
installed version to use.

In v2, [`-V`, `--version`][version] also accepts a version requirement (for example `16` or
`>=10, <13`). If no matching tools are found on the `PATH` or in the cache, v2 installs them.
It tries the system package manager first when allowed (on by default in CI, see
[`--mod-sys`][mod-sys] and [`--no-mod-sys`][no-mod-sys]), then PyPI wheels, then static binaries
built by cpp-linter. A path to an install location works as in v1. With a blank string (the
default), v2 uses the installed tools. If they are missing, it uses its own copy of the `latest`
version, which it downloads without a system package manager.

Running `-V` without a value prints the cpp-linter version, like the `version` subcommand.

## When clang-format fails

In v1, when clang-format exited with an error for a file (for example because of a bad
[`--style`][style] value, or a `.clang-format` key that the installed version does not know), the
error was only logged at debug level and the file passed as formatted.

In v2, such a file is logged as a warning and counted in the `clang-format-checks-failed` output.
If clang-format fails on every file it runs on, the configuration is most likely wrong, so
cpp-linter exits with an error.

## Relative paths

In v2, a relative path given to [`--database`][database], [`--gen-patch-path`][gen-patch-path],
[`--summary-output-file`][summary-output-file] or [`--sarif-file`][sarif-file] is resolved against
the current working directory, not against [`--repo-root`][repo-root].

- `--database` behaves as in v1 1.15 and later.
- `--summary-output-file` was resolved against `--repo-root` in v1. If you set `--repo-root` to a
  sub-folder and pass a relative summary path, prefix it with that sub-folder or use an absolute
  path.

With the default `--repo-root` of `.`, nothing changes.

## clang-tidy results are cached

v2 keeps each file's clang-tidy results in `.cpp-linter-cache/tidy/`, in the
[`--repo-root`][repo-root] folder. The next run reuses them if nothing that could change them has
changed: the clang-tidy version, its arguments (including the changed lines), the compilation
database, the `.clang-tidy` and `.clang-format` files, the file itself and every header it
includes. Only the other files run clang-tidy again, so a second run is much faster.

To reuse the results in CI, keep the `.cpp-linter-cache` folder between runs, for example with
the CI's cache feature. Delete the folder to start over.

The cache is not used if the compilation database uses the MSVC driver (`clang-cl` or `cl.exe`),
or forces a header in with `-include` or `-imacros` without a precompiled header.
A new header that hides another one on the include path or that `__has_include` looked for, and
changed environment variables, are not noticed.

## New in v2

- [`--sarif-file`][sarif-file] writes clang-tidy diagnostics as a SARIF 2.1.0 file, for example to
  upload to GitHub code scanning.
- [`--code-quality-file`][code-quality-file] writes clang-format and clang-tidy findings as a GitLab
  Code Quality report, to show them in GitLab merge requests.
- clang-tidy results are cached, described above.
- On a local run without [`--database`][database], cpp-linter uses a compile_commands.json that it
  finds in the repository, or makes one with CMake. See [`--auto-database`][auto-database].
- [`--fix`][fix] applies clang-tidy fixes too, and [`--gen-patch`][gen-patch] and
  [`--gen-patch-path`][gen-patch-path] produce one patch of the clang-format and clang-tidy fixes,
  described above.
- [`--mod-sys`][mod-sys] and [`--no-mod-sys`][no-mod-sys] control whether system package managers
  may be used to install the clang tools.
