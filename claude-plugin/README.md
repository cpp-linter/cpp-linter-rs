# cpp-linter for Claude Code

When Claude finishes a turn that changed C or C++ code, this plugin runs clang-format and
clang-tidy on the changed lines. Claude gets the findings and fixes them before it stops.

```text
/plugin install cpp-linter --marketplace cpp-linter/cpp-linter-rs
```

- It needs `uv`, or cpp-linter 2.0 or newer on your `PATH`.
- It checks against your own rules only: clang-format runs if the repository has a `.clang-format`,
  clang-tidy if it has a `.clang-tidy` and a `compile_commands.json`.
- To choose the LLVM version or the build folder, set `CPP_LINTER_CLANG_VERSION` or
  `CPP_LINTER_DATABASE` in the `env` section of `.claude/settings.json`.
