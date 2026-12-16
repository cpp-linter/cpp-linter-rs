# Agent Guide

## Layout

- `cpp-linter/`: library, CLI and integration tests.
- `clang-tools-manager/`: installs clang-format and clang-tidy.
- `bindings/python/`, `bindings/node/`: Python and Node.js bindings.
- `docs/`: MkDocs site.

Keep changes in the owning package. Update the bindings and docs when a public API changes.

## Setup

Install Rust, `uv`, `nur`, Yarn, `cargo-nextest` and `cargo-llvm-cov`, then run `uv sync`.

## Test

**Do not run `cargo test`.** Tests set environment variables and collide when they share a process. Use nextest:

```sh
nur test                 # default profile; others in .config/nextest.toml, e.g. --profile all
yarn install && yarn build:debug && yarn lint && yarn test   # Node binding
```

## Lint

```sh
nur lint --check         # clippy -D warnings + rustfmt; without --check it fixes
nur pre-commit --all     # pre-commit hooks
```

## Docs

`nur docs --build` builds the MkDocs site; `nur docs rs` builds the Rust API docs.

## Releases

release-plz sets the versions and writes `CHANGELOG.md` from conventional commit titles, so do not edit them by hand. To choose a version yourself, follow `CONTRIBUTING.md`.
