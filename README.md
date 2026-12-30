<!-- markdownlint-disable MD041 -->

[file-annotations]: https://cpp-linter.github.io/cpp-linter-rs/cli#-a-file-annotations
[thread-comments]: https://cpp-linter.github.io/cpp-linter-rs/cli#-t-thread-comments
[step-summary]: https://cpp-linter.github.io/cpp-linter-rs/cli#-w-step-summary
[pr-review]: https://cpp-linter.github.io/cpp-linter-rs/cli#-p-pr-review
[other-licenses]: https://cpp-linter.github.io/cpp-linter-rs/other-licenses

[annotations-diff-light]: docs/docs/images/annotations-diff-light.png#gh-light-mode-only
[annotations-diff-dark]: docs/docs/images/annotations-diff-dark.png#gh-dark-mode-only
[annotations-summary-light]: docs/docs/images/annotations-summary-light.png#gh-light-mode-only
[annotations-summary-dark]: docs/docs/images/annotations-summary-dark.png#gh-dark-mode-only
[thread-comment-light]: docs/docs/images/thread-comment-light.png#gh-light-mode-only
[thread-comment-dark]: docs/docs/images/thread-comment-dark.png#gh-dark-mode-only
[pr-review-light]: docs/docs/images/pr-review-light.png#gh-light-mode-only
[pr-review-dark]: docs/docs/images/pr-review-dark.png#gh-dark-mode-only
[step-summary-light]: docs/docs/images/step-summary-light.png#gh-light-mode-only
[step-summary-dark]: docs/docs/images/step-summary-dark.png#gh-dark-mode-only

[cli-doc]: https://cpp-linter.github.io/cpp-linter-rs/cli

<!-- start -->
# cpp-linter

[![release](https://img.shields.io/pypi/v/cpp-linter?label=release&labelColor=454a63&color=007ec6)](https://github.com/cpp-linter/cpp-linter-rs/releases)
[![ci](https://img.shields.io/github/actions/workflow/status/cpp-linter/cpp-linter-rs/run-dev-tests.yml?branch=main&label=ci&labelColor=454a63)](https://github.com/cpp-linter/cpp-linter-rs/actions/workflows/run-dev-tests.yml)
[![coverage](https://img.shields.io/codecov/c/github/cpp-linter/cpp-linter-rs?labelColor=454a63)](https://codecov.io/gh/cpp-linter/cpp-linter-rs)
[![part of cpp-linter](https://img.shields.io/badge/part%20of-cpp--linter-ffc20a?labelColor=454a63)](https://cpp-linter.github.io/)

Checks the C and C++ lines you changed with clang-format and clang-tidy: on your machine,
in any CI and on pull requests, where it reports as [thread comments](#thread-comment), a
[step summary](#step-summary), [file annotations](#annotations) and
[pull request review](#pull-request-review) suggestions.

[Website](https://cpp-linter.github.io/) |
[Documentation](https://cpp-linter.github.io/cpp-linter-rs/) |
[Get started](https://cpp-linter.github.io/getting-started/#locally-or-in-other-ci) |
[AI coding agents](https://cpp-linter.github.io/ai-coding-agents/) |
[Discussions](https://github.com/orgs/cpp-linter/discussions)

> [!NOTE]
> cpp-linter v2 is a rewrite in Rust of the [Python cpp-linter](https://github.com/cpp-linter/cpp-linter)
> (v1), which gets bug fixes only. Moving from v1? See the
> [migration guide](https://cpp-linter.github.io/cpp-linter-rs/migration/).

## Quick start

Run it in a git repository after you change some C or C++ code:

```text
pip install cpp-linter
cpp-linter --style=file --tidy-checks='' --database=build --strict
```

```text
queue.cpp:9: note: Line 9 does not match the style in .clang-format. Run: clang-format -i --style=file --lines=9:9 queue.cpp [clang-format]
queue.cpp:8:29: warning: 'job' used after it was moved [bugprone-use-after-move]
Error: Some checks did not pass
```

- It checks the lines `git diff` shows, with your `.clang-format` and `.clang-tidy`, and
  downloads clang-format and clang-tidy when they are not installed.
- `--database` is the folder that holds your `compile_commands.json`.
- `--strict` exits 1 when a check fails. `--fix` writes the fixes into the files.

For pull requests on GitHub, use
[cpp-linter-action](https://github.com/cpp-linter/cpp-linter-action). For other CI systems, see
[Other CI](https://cpp-linter.github.io/other-ci/). Every option is in the
[CLI documentation][cli-doc].

## Install

### Python

[![PyPI - Version][pypi-badge]][pypi-pkg]

```text
pip install cpp-linter
```

`pip install "cpp-linter<2"` keeps the
[Python cpp-linter](https://github.com/cpp-linter/cpp-linter) (v1).

### Node.js

[![NPM Version][npm-badge]][npm-pkg]

```text
npm -g install @cpp-linter/cpp-linter
```

### Rust

[![Crates.io Version][crates-io-badge]][crates-io-pkg]

Install a pre-compiled binary with
[`cargo-binstall`](https://github.com/cargo-bins/cargo-binstall?tab=readme-ov-file#installation):

```text
cargo binstall cpp-linter
```

Or build it from the source on crates.io:

```text
cargo install cpp-linter --features bin --locked
```

## Example

### Annotations

Using [`--file-annotations`][file-annotations]:

#### In the pull request's changed files

![clang-tidy annotation][annotations-diff-light]
![clang-tidy annotation][annotations-diff-dark]

#### In the workflow run summary

![annotations in the workflow run summary][annotations-summary-light]
![annotations in the workflow run summary][annotations-summary-dark]

### Thread Comment

Using [`--thread-comments`][thread-comments]:

![sample thread-comment][thread-comment-light]
![sample thread-comment][thread-comment-dark]

### Step Summary

Using [`--step-summary`][step-summary]:

![step summary][step-summary-light]
![step summary][step-summary-dark]

### Pull Request Review

Using [`--pr-review`][pr-review]:

![sample pr-review][pr-review-light]
![sample pr-review][pr-review-dark]

## Sponsors

cpp-linter is maintained by two volunteers. [Sponsor the project](https://cpp-linter.github.io/sponsor/)
through [GitHub Sponsors](https://github.com/sponsors/cpp-linter) or [Open Collective](https://opencollective.com/cpp-linter). [Silver and Gold sponsors](https://cpp-linter.github.io/sponsor/#sponsor-tiers)
get their logo here.

## Contributing

To provide feedback (requesting a feature or reporting a bug) please post to
[issues](https://github.com/cpp-linter/cpp-linter-rs/issues).
For development setup, see [CONTRIBUTING.md](https://github.com/cpp-linter/cpp-linter-rs/blob/main/CONTRIBUTING.md).

## License

The scripts and documentation in this project are released under the [MIT] license.

As for dependencies (that are redistributed by us in binary form) and their
licenses, refer to [THIRD-PARTY LICENSES][other-licenses].

[MIT]: https://github.com/cpp-linter/cpp-linter-rs/blob/main/LICENSE
[crates-io-badge]: https://img.shields.io/crates/v/cpp-linter?labelColor=454a63&color=007ec6
[crates-io-pkg]: https://crates.io/crates/cpp-linter
[pypi-badge]: https://img.shields.io/pypi/v/cpp-linter?labelColor=454a63&color=007ec6
[pypi-pkg]: https://pypi.org/project/cpp-linter/
[npm-badge]: https://img.shields.io/npm/v/%40cpp-linter%2Fcpp-linter?labelColor=454a63&color=007ec6
[npm-pkg]: https://www.npmjs.com/package/@cpp-linter/cpp-linter
