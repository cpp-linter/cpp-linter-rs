# clang-tidy fix parity

Checks that cpp-linter reports what clang-tidy reports, and applies clang-tidy's
fixes like `clang-tidy -fix` does.

For each translation unit of the pinned projects in [projects.toml](./projects.toml),
[parity.py](./parity.py) applies the fixes once with `clang-tidy -fix` and once with
cpp-linter, then compiles both results. It also compares the diagnostics in
cpp-linter's SARIF log with the ones clang-tidy printed (line, column, check,
severity and message). The run fails when cpp-linter breaks code that
`clang-tidy -fix` does not, or reports other diagnostics. Other differences are
listed in the report.

The [workflow](../.github/workflows/tidy-fix-parity.yml) runs it weekly with several
LLVM versions, and with the newest one on PRs. To run it locally (Python 3.11+):

```sh
cargo build --bin cpp-linter --features bin --release
python3 -m venv /tmp/ct && /tmp/ct/bin/pip install clang-tidy
python3 tidy-fix-parity/parity.py --cpp-linter target/release/cpp-linter \
  --clang-tidy-dir /tmp/ct/bin --project zlib --project lua
```
