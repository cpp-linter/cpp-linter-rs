# cpp-linter
<!-- start -->
Checks the C and C++ lines you changed with clang-format and clang-tidy: on your machine,
in any CI and on pull requests.

[Website](https://cpp-linter.github.io/) |
[Documentation](https://cpp-linter.github.io/cpp-linter-rs/) |
[Get started](https://cpp-linter.github.io/getting-started/#locally-or-in-other-ci) |
[Discussions](https://github.com/orgs/cpp-linter/discussions)

[this]: https://github.com/cpp-linter/cpp-linter-rs
[maturin]: https://maturin.rs

## Quick start

```text
pip install cpp-linter
cpp-linter --style=file --tidy-checks='' --database=build --strict
```

It checks the lines `git diff` shows, with your `.clang-format` and `.clang-tidy`, and downloads
clang-format and clang-tidy when they are not installed. `--database` is the folder that holds
your `compile_commands.json`. `--strict` exits 1 when a check fails, and `--fix` writes the fixes
into the files.

`pip install "cpp-linter<2"` keeps the
[Python cpp-linter (v1.x)](https://github.com/cpp-linter/cpp-linter), which gets bug fixes only.

## Usage

For usage in a CI workflow, see
[the cpp-linter/cpp-linter-action repository](https://github.com/cpp-linter/cpp-linter-action).

For the description of supported Command Line Interface options, see
[the CLI documentation](https://cpp-linter.github.io/cpp-linter-rs/cli/).

## Development

This package is the Python binding for the [cpp-linter-rs][this] Rust project, built with
[pyo3](https://pyo3.rs) and [maturin]. Build it from the repository root folder:

```text
maturin dev
```

Then invoke the executable script as a normal CLI app:

```text
cpp-linter --help
```

### Folder structure

| Name | Description |
|-----:|:------------|
| `src` | The location for all rust sources related to binding the cpp-linter library. |
| `Cargo.toml` | Metadata about the binding's rust package (which _is not_ intended to be published to crates.io). |
| `../../cpp_linter.pyi` | The typing stubs for the package (located in repo root). |
| `../../pyproject.toml` | Metadata about the python package (located in repo root). |

Hidden files and folders are not described in the table above.
If they are not ignored by a gitignore specification, then they should be considered
important only for maintenance or distribution.
