# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
<!-- markdownlint-disable MD024 -->

## [2.0.0] - 2026-12-16

### <!-- 1 --> 🚀 Added

- Prefix review comments with marker by @2bndy5 in [`9d2a9a3`](https://github.com/cpp-linter/cpp-linter-rs/commit/9d2a9a3e4c4f91ab778959396e4e153d7cbb6d56)
- Rationale to diagnostic comments in PR reviews by @2bndy5 in [`0923c6a`](https://github.com/cpp-linter/cpp-linter-rs/commit/0923c6a1c61617a09fd914a702959204fc41c26d)
- Delegate vendoring of OpenSSL to git2 dependency tree by @2bndy5 in [#200](https://github.com/cpp-linter/cpp-linter-rs/pull/200)
- Upgrade to rust edition 2024 by @2bndy5 in [#228](https://github.com/cpp-linter/cpp-linter-rs/pull/228)
- Allow specifying the base commit for local (non-CI) diffs by @2bndy5 in [#260](https://github.com/cpp-linter/cpp-linter-rs/pull/260)
- Use concrete error types by @2bndy5 in [#343](https://github.com/cpp-linter/cpp-linter-rs/pull/343)
- Make diff without libgit2 by @2bndy5 in [#344](https://github.com/cpp-linter/cpp-linter-rs/pull/344)
- Use diff instead of clang-format XML output by @2bndy5 in [#347](https://github.com/cpp-linter/cpp-linter-rs/pull/347)
- Get clang-tidy fixes regardless of tidy-review value by @2bndy5 in [#354](https://github.com/cpp-linter/cpp-linter-rs/pull/354)
- Merge review suggestions from both clang tools by @2bndy5 in [#358](https://github.com/cpp-linter/cpp-linter-rs/pull/358)
- Add logs about summarizing PR reviews by @2bndy5 in [#371](https://github.com/cpp-linter/cpp-linter-rs/pull/371)
- Allow explicit use of package managers by @2bndy5 in [#372](https://github.com/cpp-linter/cpp-linter-rs/pull/372)
- Add `fix-patch-path` output variable by @2bndy5 in [#378](https://github.com/cpp-linter/cpp-linter-rs/pull/378)
- Add option for custom path to summary comment output by @2bndy5 in [#388](https://github.com/cpp-linter/cpp-linter-rs/pull/388)
- Print patch to stdout if it exists by @2bndy5 in [#459](https://github.com/cpp-linter/cpp-linter-rs/pull/459)
- Redesign the comment footer with website, star and sponsor links by @shenxianpeng in [#473](https://github.com/cpp-linter/cpp-linter-rs/pull/473)
- Write clang-tidy diagnostics to a SARIF 2.1.0 file by @shenxianpeng in [#479](https://github.com/cpp-linter/cpp-linter-rs/pull/479)
- Apply clang-tidy fixes to other analyzed files by @2bndy5 in [`cc29a7e`](https://github.com/cpp-linter/cpp-linter-rs/commit/cc29a7e585c575ee12907fce3fc6529d824304dc)
- Report clang-tidy fixes that could not be applied to other files by @shenxianpeng in [#508](https://github.com/cpp-linter/cpp-linter-rs/pull/508)
- Add `--fix` as alias to new `--gen-patch/-F` arg by @2bndy5 in [#511](https://github.com/cpp-linter/cpp-linter-rs/pull/511)
- Add `--gen-patch-path` to choose where the patch is written by @shenxianpeng in [#538](https://github.com/cpp-linter/cpp-linter-rs/pull/538)
- Accept and ignore v1's `--jobs` with a deprecation warning by @shenxianpeng in [#536](https://github.com/cpp-linter/cpp-linter-rs/pull/536)
- Try system package managers before PyPI when allowed by @shenxianpeng in [#539](https://github.com/cpp-linter/cpp-linter-rs/pull/539)
- Skip posting thread or review comments on PRs from forks by @2bndy5 in [#557](https://github.com/cpp-linter/cpp-linter-rs/pull/557)
- Add `--strict` and `--sarif-file -` for local runs by @shenxianpeng in [#584](https://github.com/cpp-linter/cpp-linter-rs/pull/584)
- Log when GitHub will drop file annotations over its per-step cap by @shenxianpeng in [#583](https://github.com/cpp-linter/cpp-linter-rs/pull/583)
- Add --code-quality-file for GitLab Code Quality reports by @shenxianpeng in [#586](https://github.com/cpp-linter/cpp-linter-rs/pull/586)
- Make the comment, review and annotations read at a glance by @shenxianpeng in [#595](https://github.com/cpp-linter/cpp-linter-rs/pull/595)
- Accept `latest` for `--version` by @shenxianpeng in [#599](https://github.com/cpp-linter/cpp-linter-rs/pull/599)
- Warn without a compilation database and explain missing includes by @shenxianpeng in [#614](https://github.com/cpp-linter/cpp-linter-rs/pull/614)
- Point the missing-include hint at the given compilation database by @shenxianpeng in [#615](https://github.com/cpp-linter/cpp-linter-rs/pull/615)
- Set every option with a CPP_LINTER_* environment variable by @shenxianpeng in [#637](https://github.com/cpp-linter/cpp-linter-rs/pull/637)
- Apply the fixes to the files with `--fix` by @shenxianpeng in [#638](https://github.com/cpp-linter/cpp-linter-rs/pull/638)

### <!-- 2 --> 🚫 Deprecated

- Replace `--tidy-review`/`--format-review` with `--pr-review` by @2bndy5 in [#377](https://github.com/cpp-linter/cpp-linter-rs/pull/377)

### <!-- 4 --> 🛠️ Fixed

- Parse clang-tidy output when `WarningsAsErrors` is asserted by @2bndy5 in [#190](https://github.com/cpp-linter/cpp-linter-rs/pull/190)
- Properly parse xml with no replacements by @2bndy5 in [#230](https://github.com/cpp-linter/cpp-linter-rs/pull/230)
- Optimize use of `ClangParams` struct by @2bndy5 in [#231](https://github.com/cpp-linter/cpp-linter-rs/pull/231)
- Use diagnostic name by default by @2bndy5 in [#236](https://github.com/cpp-linter/cpp-linter-rs/pull/236)
- Skip parsing clang-tidy diagnostic rationale by @2bndy5 in [#237](https://github.com/cpp-linter/cpp-linter-rs/pull/237)
- Restore cargo binstall support by @2bndy5 in [#328](https://github.com/cpp-linter/cpp-linter-rs/pull/328)
- Show used clang tools' version in logs by @2bndy5 in [#336](https://github.com/cpp-linter/cpp-linter-rs/pull/336)
- Rename `clang-installer` to `clang-tools-manager` by @2bndy5 in [#337](https://github.com/cpp-linter/cpp-linter-rs/pull/337)
- Respect verbosity per GitHub Actions env var by @2bndy5 in [#346](https://github.com/cpp-linter/cpp-linter-rs/pull/346)
- Do not change directory to `repo-root` by @2bndy5 in [#349](https://github.com/cpp-linter/cpp-linter-rs/pull/349)
- Prevent PR review summary exceeding 65535 len by @2bndy5 in [#370](https://github.com/cpp-linter/cpp-linter-rs/pull/370)
- Pass `--extra-arg`s to clang-tidy properly by @2bndy5 in [#386](https://github.com/cpp-linter/cpp-linter-rs/pull/386)
- Make repo-root path absolute by @2bndy5 in [#387](https://github.com/cpp-linter/cpp-linter-rs/pull/387)
- Use correct output variable names by @2bndy5 in [`7ad731f`](https://github.com/cpp-linter/cpp-linter-rs/commit/7ad731fb5e81fbcd455713c9d2b41de7e78e32e8)
- Use diff line index as 1-based line numbers by @2bndy5 in [#389](https://github.com/cpp-linter/cpp-linter-rs/pull/389)
- Add context lines to generated patch by @2bndy5 in [#390](https://github.com/cpp-linter/cpp-linter-rs/pull/390)
- Updates for latest static binaries by @2bndy5 in [#398](https://github.com/cpp-linter/cpp-linter-rs/pull/398)
- Never let clang-tidy modify the worktree by @shenxianpeng in [#488](https://github.com/cpp-linter/cpp-linter-rs/pull/488)
- Shift changed lines past clang-tidy fixes above them by @shenxianpeng in [#491](https://github.com/cpp-linter/cpp-linter-rs/pull/491)
- Close behavior gaps with cpp-linter v1 by @shenxianpeng in [#492](https://github.com/cpp-linter/cpp-linter-rs/pull/492)
- Restore v1's `-t`/`-g` short flags by @2bndy5 in [`d8c28eb`](https://github.com/cpp-linter/cpp-linter-rs/commit/d8c28eb698d6275618ca58f5b21e70afd8aeb0ff)
- Bump git-bot-feedback and resolve file paths correctly by @2bndy5 in [#525](https://github.com/cpp-linter/cpp-linter-rs/pull/525)
- Count review suggestions merged into one comment as within the diff by @shenxianpeng in [#531](https://github.com/cpp-linter/cpp-linter-rs/pull/531)
- Resolve a relative `--database` against the working directory by @shenxianpeng in [#537](https://github.com/cpp-linter/cpp-linter-rs/pull/537)
- Resolve relative `--summary-output-file` and `--sarif-file` against the working directory by @shenxianpeng in [#541](https://github.com/cpp-linter/cpp-linter-rs/pull/541)
- Allow combining `--pr-review` and its v1 aliases by @shenxianpeng in [#547](https://github.com/cpp-linter/cpp-linter-rs/pull/547)
- Skip a file when clang-format fails to run by @shenxianpeng in [#550](https://github.com/cpp-linter/cpp-linter-rs/pull/550)
- Leave `clang-analyzer-*` out of the default `--tidy-checks` by @shenxianpeng in [#561](https://github.com/cpp-linter/cpp-linter-rs/pull/561)
- Don't drop clang-tidy diagnostics when colors are on by @shenxianpeng in [#563](https://github.com/cpp-linter/cpp-linter-rs/pull/563)
- Make clang tool install logs say what actually happened by @shenxianpeng in [#572](https://github.com/cpp-linter/cpp-linter-rs/pull/572)
- Don't abort the run on non-UTF-8 files or hide clang-format failures by @shenxianpeng in [#573](https://github.com/cpp-linter/cpp-linter-rs/pull/573)
- Blank `--ignore` ignores every file; patches break on a missing final newline by @shenxianpeng in [#574](https://github.com/cpp-linter/cpp-linter-rs/pull/574)
- List a clang-tidy note once per review suggestion by @shenxianpeng in [#582](https://github.com/cpp-linter/cpp-linter-rs/pull/582)
- Print errors without a traceback from the pip and npm `cpp-linter` commands by @shenxianpeng in [#587](https://github.com/cpp-linter/cpp-linter-rs/pull/587)
- Label review suggestions that only clang-format changes as clang-format by @shenxianpeng in [#588](https://github.com/cpp-linter/cpp-linter-rs/pull/588)
- Skip files that can't be read instead of stopping the run by @shenxianpeng in [#591](https://github.com/cpp-linter/cpp-linter-rs/pull/591)
- Report clang-format fixes that also change an unchanged line by @shenxianpeng in [#593](https://github.com/cpp-linter/cpp-linter-rs/pull/593)
- Write the Code Quality report to stdout with `--code-quality-file -` by @shenxianpeng in [#590](https://github.com/cpp-linter/cpp-linter-rs/pull/590)
- Drop the Star and Sponsor links from the comment footer by @shenxianpeng in [#594](https://github.com/cpp-linter/cpp-linter-rs/pull/594)
- Pass file names that start with `-` to clang-format and clang-tidy as `./-name` by @shenxianpeng in [#600](https://github.com/cpp-linter/cpp-linter-rs/pull/600)
- Write file names that start with `-` as `./-name` in the clang-format command hint by @shenxianpeng in [#601](https://github.com/cpp-linter/cpp-linter-rs/pull/601)
- Set the review action before culling when changes are requested by @shenxianpeng in [#607](https://github.com/cpp-linter/cpp-linter-rs/pull/607)
- Count files that clang-tidy did not analyze as failed checks by @shenxianpeng in [#619](https://github.com/cpp-linter/cpp-linter-rs/pull/619)
- Add `const` only once when two clang-tidy checks make a pointer parameter const by @shenxianpeng in [#620](https://github.com/cpp-linter/cpp-linter-rs/pull/620)
- Exit quietly when stdout is closed early by @shenxianpeng in [#631](https://github.com/cpp-linter/cpp-linter-rs/pull/631)
- Cache clang-tidy results by @shenxianpeng in [#626](https://github.com/cpp-linter/cpp-linter-rs/pull/626)
- Keep the anchor line in suggestions that only insert lines by @shenxianpeng in [#636](https://github.com/cpp-linter/cpp-linter-rs/pull/636)
- Bump git-bot-feedback to 0.12.6 by @shenxianpeng in [#639](https://github.com/cpp-linter/cpp-linter-rs/pull/639)
- Apply clang-tidy fixes the way `clang-tidy --fix` does by @shenxianpeng in [#621](https://github.com/cpp-linter/cpp-linter-rs/pull/621)
- Parse clang-tidy's fixes of a large TU by @shenxianpeng in [#646](https://github.com/cpp-linter/cpp-linter-rs/pull/646)
- Report clang-tidy diagnostics exactly as clang-tidy prints them by @shenxianpeng in [#652](https://github.com/cpp-linter/cpp-linter-rs/pull/652)

### <!-- 6 --> 📦 Dependency updates

- Migrate to napi-rs v3 by @2bndy5 in [#164](https://github.com/cpp-linter/cpp-linter-rs/pull/164)
- Update cargo dependencies by @2bndy5 in [`9663a04`](https://github.com/cpp-linter/cpp-linter-rs/commit/9663a04ffcc83c70d890c052ba7a4176ed3e69f1)
- Bump the cargo group across 1 directory with 6 updates by @dependabot[bot] in [#176](https://github.com/cpp-linter/cpp-linter-rs/pull/176)
- Bump the cargo group with 5 updates by @dependabot[bot] in [#180](https://github.com/cpp-linter/cpp-linter-rs/pull/180)
- Bump the cargo group with 4 updates by @dependabot[bot] in [#185](https://github.com/cpp-linter/cpp-linter-rs/pull/185)
- Bump the cargo group across 1 directory with 11 updates by @dependabot[bot] in [#202](https://github.com/cpp-linter/cpp-linter-rs/pull/202)
- Bump the cargo group across 1 directory with 6 updates by @dependabot[bot] in [#209](https://github.com/cpp-linter/cpp-linter-rs/pull/209)
- Bump the cargo group across 1 directory with 8 updates by @dependabot[bot] in [#223](https://github.com/cpp-linter/cpp-linter-rs/pull/223)
- Bump the cargo group with 8 updates by @dependabot[bot] in [#240](https://github.com/cpp-linter/cpp-linter-rs/pull/240)
- Bump git2 from 0.20.3 to 0.20.4 by @dependabot[bot] in [#258](https://github.com/cpp-linter/cpp-linter-rs/pull/258)
- Bump the cargo group across 1 directory with 12 updates by @dependabot[bot] in [#265](https://github.com/cpp-linter/cpp-linter-rs/pull/265)
- Bump the cargo group across 1 directory with 7 updates by @dependabot[bot] in [#276](https://github.com/cpp-linter/cpp-linter-rs/pull/276)
- Bump git-bot-feedback to v0.6.1 by @2bndy5 in [#363](https://github.com/cpp-linter/cpp-linter-rs/pull/363)
- Bump the cargo group across 1 directory with 7 updates by @dependabot[bot] in [#399](https://github.com/cpp-linter/cpp-linter-rs/pull/399)
- Bump the cargo group across 1 directory with 10 updates by @dependabot[bot] in [#443](https://github.com/cpp-linter/cpp-linter-rs/pull/443)
- Bump the cargo group with 6 updates by @dependabot[bot] in [#466](https://github.com/cpp-linter/cpp-linter-rs/pull/466)
- Bump the cargo group with 5 updates by @dependabot[bot] in [#504](https://github.com/cpp-linter/cpp-linter-rs/pull/504)
- Bump transitive dependencies by @2bndy5 in [`4cb2e2c`](https://github.com/cpp-linter/cpp-linter-rs/commit/4cb2e2c859fe460f0d5a241f5db7f681d5957d7b)
- Bump git-bot-feedback from v0.8.6 to v0.8.8 by @2bndy5 in [#515](https://github.com/cpp-linter/cpp-linter-rs/pull/515)
- Bump jsonschema from 0.58.6 to 0.59.0 in the cargo group by @dependabot[bot] in [#521](https://github.com/cpp-linter/cpp-linter-rs/pull/521)
- Bump the cargo group with 6 updates by @dependabot[bot] in [#543](https://github.com/cpp-linter/cpp-linter-rs/pull/543)
- Bump the cargo group with 6 updates by @dependabot[bot] in [#553](https://github.com/cpp-linter/cpp-linter-rs/pull/553)
- Bump the cargo group with 4 updates by @dependabot[bot] in [#576](https://github.com/cpp-linter/cpp-linter-rs/pull/576)
- Bump git-bot-feedback by @2bndy5 in [#580](https://github.com/cpp-linter/cpp-linter-rs/pull/580)
- Bump git-bot-feedback to 0.12.4 by @shenxianpeng in [#598](https://github.com/cpp-linter/cpp-linter-rs/pull/598)
- Bump git-bot-feedback to 0.12.5 by @shenxianpeng in [#608](https://github.com/cpp-linter/cpp-linter-rs/pull/608)
- Bump the cargo group with 7 updates by @dependabot[bot] in [#623](https://github.com/cpp-linter/cpp-linter-rs/pull/623)
- Bump the cargo group with 4 updates by @dependabot[bot] in [#643](https://github.com/cpp-linter/cpp-linter-rs/pull/643)

### <!-- 7 -->🚦 Tests

- Cover wheel-tag parsing and clang advice tallying by @shenxianpeng in [#465](https://github.com/cpp-linter/cpp-linter-rs/pull/465)
- Increase test coverage; fix `--mod-sys`/`--no-mod-sys` flags by @shenxianpeng in [#486](https://github.com/cpp-linter/cpp-linter-rs/pull/486)
- Cover platform-specific branches and Windows package managers by @shenxianpeng in [#519](https://github.com/cpp-linter/cpp-linter-rs/pull/519)
- Cover the rest of the clang-tidy cache by @shenxianpeng in [#633](https://github.com/cpp-linter/cpp-linter-rs/pull/633)

### <!-- 8 --> 📝 Documentation

- [rust API] update logo, favicon, and some links by @2bndy5 in [`31b7add`](https://github.com/cpp-linter/cpp-linter-rs/commit/31b7add5ea8b1938ea4f816f27a732f3ec8d5227)
- Fix typo in doc string comment by @2bndy5 in [`9463247`](https://github.com/cpp-linter/cpp-linter-rs/commit/9463247d5fc127a765243893f54c3745f940094d)
- Revise third-party license tables in docs by @2bndy5 in [#329](https://github.com/cpp-linter/cpp-linter-rs/pull/329)
- Expand clang-tools-manager/README by @2bndy5 in [#366](https://github.com/cpp-linter/cpp-linter-rs/pull/366)
- Rework the READMEs to the org layout and fix the install commands by @shenxianpeng in [#464](https://github.com/cpp-linter/cpp-linter-rs/pull/464)
- Add GitHub Sponsors as a funding channel by @shenxianpeng in [#571](https://github.com/cpp-linter/cpp-linter-rs/pull/571)
- Add a GitHub code scanning recipe for `--sarif-file` by @shenxianpeng in [#609](https://github.com/cpp-linter/cpp-linter-rs/pull/609)
- Refresh the README previews with the current status marks by @shenxianpeng in [#630](https://github.com/cpp-linter/cpp-linter-rs/pull/630)

### <!-- 9 --> 🗨️ Changed

- Better Benchmark by @2bndy5 in [#92](https://github.com/cpp-linter/cpp-linter-rs/pull/92)
- Switch to `quick_xml` library by @2bndy5 in [#101](https://github.com/cpp-linter/cpp-linter-rs/pull/101)
- Use `Client` instance by reference by @2bndy5 in [#141](https://github.com/cpp-linter/cpp-linter-rs/pull/141)
- Switch to uv and nox by @2bndy5 in [#145](https://github.com/cpp-linter/cpp-linter-rs/pull/145)
- Review CI by @2bndy5 in [#195](https://github.com/cpp-linter/cpp-linter-rs/pull/195)
- Use clap derive feature by @2bndy5 in [#204](https://github.com/cpp-linter/cpp-linter-rs/pull/204)
- Improve CLI value parsing/docs by @2bndy5 in [#208](https://github.com/cpp-linter/cpp-linter-rs/pull/208)
- Start phasing out `.unwrap()` calls by @2bndy5 in [#242](https://github.com/cpp-linter/cpp-linter-rs/pull/242)
- Adhere to new clippy lint warning by @2bndy5 in [#255](https://github.com/cpp-linter/cpp-linter-rs/pull/255)
- Install clang tools on demand by @2bndy5 in [#279](https://github.com/cpp-linter/cpp-linter-rs/pull/279)
- Prepare to release individual packages by @2bndy5 in [#302](https://github.com/cpp-linter/cpp-linter-rs/pull/302)
- Migrate to git-bot-feedback lib by @2bndy5 in [#304](https://github.com/cpp-linter/cpp-linter-rs/pull/304)
- Realign release candidate numbers by @2bndy5 in [`22dd0bb`](https://github.com/cpp-linter/cpp-linter-rs/commit/22dd0bb6bf0493d88ee20fed5acc8ffbf1d32f62)
- Use stricter linting rules by @2bndy5 in [#353](https://github.com/cpp-linter/cpp-linter-rs/pull/353)
- Add colors to `--help` output and uniform logging by @2bndy5 in [#374](https://github.com/cpp-linter/cpp-linter-rs/pull/374)
- Reword 'fix available' by @2bndy5 in [#458](https://github.com/cpp-linter/cpp-linter-rs/pull/458)
- Move module imports for unix only tests by @2bndy5 in [#487](https://github.com/cpp-linter/cpp-linter-rs/pull/487)
- Split the rest_client module into sub-modules by @shenxianpeng in [#597](https://github.com/cpp-linter/cpp-linter-rs/pull/597)

## [2.0.0-rc.31] - 2026-12-14

### <!-- 1 --> 🚀 Added

- Set every option with a CPP_LINTER_* environment variable by @shenxianpeng in [#637](https://github.com/cpp-linter/cpp-linter-rs/pull/637)
- Apply the fixes to the files with `--fix` by @shenxianpeng in [#638](https://github.com/cpp-linter/cpp-linter-rs/pull/638)

### <!-- 4 --> 🛠️ Fixed

- Keep the anchor line in suggestions that only insert lines by @shenxianpeng in [#636](https://github.com/cpp-linter/cpp-linter-rs/pull/636)
- Bump git-bot-feedback to 0.12.6 by @shenxianpeng in [#639](https://github.com/cpp-linter/cpp-linter-rs/pull/639)
- Apply clang-tidy fixes the way `clang-tidy --fix` does by @shenxianpeng in [#621](https://github.com/cpp-linter/cpp-linter-rs/pull/621)
- Parse clang-tidy's fixes of a large TU by @shenxianpeng in [#646](https://github.com/cpp-linter/cpp-linter-rs/pull/646)

[2.0.0-rc.31]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.30...cpp-linter/v2.0.0-rc.31

Full commit diff: [`cpp-linter/v2.0.0-rc.30...cpp-linter/v2.0.0-rc.31`][2.0.0-rc.31]

## [2.0.0-rc.30] - 2026-12-08

### <!-- 4 --> 🛠️ Fixed

- Count files that clang-tidy did not analyze as failed checks by @shenxianpeng in [#619](https://github.com/cpp-linter/cpp-linter-rs/pull/619)
- Add `const` only once when two clang-tidy checks make a pointer parameter const by @shenxianpeng in [#620](https://github.com/cpp-linter/cpp-linter-rs/pull/620)
- Exit quietly when stdout is closed early by @shenxianpeng in [#631](https://github.com/cpp-linter/cpp-linter-rs/pull/631)
- Cache clang-tidy results by @shenxianpeng in [#626](https://github.com/cpp-linter/cpp-linter-rs/pull/626)

### <!-- 6 --> 📦 Dependency updates

- Bump the cargo group with 7 updates by @dependabot[bot] in [#623](https://github.com/cpp-linter/cpp-linter-rs/pull/623)

### <!-- 7 -->🚦 Tests

- Cover the rest of the clang-tidy cache by @shenxianpeng in [#633](https://github.com/cpp-linter/cpp-linter-rs/pull/633)

### <!-- 8 --> 📝 Documentation

- Refresh the README previews with the current status marks by @shenxianpeng in [#630](https://github.com/cpp-linter/cpp-linter-rs/pull/630)

[2.0.0-rc.30]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.29...cpp-linter/v2.0.0-rc.30

Full commit diff: [`cpp-linter/v2.0.0-rc.29...cpp-linter/v2.0.0-rc.30`][2.0.0-rc.30]

## [2.0.0-rc.29] - 2026-11-28

### <!-- 1 --> 🚀 Added

- Warn without a compilation database and explain missing includes by @shenxianpeng in [#614](https://github.com/cpp-linter/cpp-linter-rs/pull/614)
- Point the missing-include hint at the given compilation database by @shenxianpeng in [#615](https://github.com/cpp-linter/cpp-linter-rs/pull/615)

[2.0.0-rc.29]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.28...cpp-linter/v2.0.0-rc.29

Full commit diff: [`cpp-linter/v2.0.0-rc.28...cpp-linter/v2.0.0-rc.29`][2.0.0-rc.29]

## [cpp-linter/v2.0.0-rc.28] - 2026-11-24

### <!-- 4 --> 🛠️ Fixed

- Write file names that start with `-` as `./-name` in the clang-format command hint by @shenxianpeng in [#601](https://github.com/cpp-linter/cpp-linter-rs/pull/601)
- Set the review action before culling when changes are requested by @shenxianpeng in [#607](https://github.com/cpp-linter/cpp-linter-rs/pull/607)

### <!-- 6 --> 📦 Dependency updates

- Bump git-bot-feedback to 0.12.5 by @shenxianpeng in [#608](https://github.com/cpp-linter/cpp-linter-rs/pull/608)

### <!-- 8 --> 📝 Documentation

- Add a GitHub code scanning recipe for `--sarif-file` by @shenxianpeng in [#609](https://github.com/cpp-linter/cpp-linter-rs/pull/609)

[cpp-linter/v2.0.0-rc.28]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.27...cpp-linter/v2.0.0-rc.28

Full commit diff: [`cpp-linter/v2.0.0-rc.27...cpp-linter/v2.0.0-rc.28`][cpp-linter/v2.0.0-rc.28]

## [cpp-linter/v2.0.0-rc.27] - 2026-11-22

### <!-- 1 --> 🚀 Added

- Add --code-quality-file for GitLab Code Quality reports by @shenxianpeng in [#586](https://github.com/cpp-linter/cpp-linter-rs/pull/586)
- Make the comment, review and annotations read at a glance by @shenxianpeng in [#595](https://github.com/cpp-linter/cpp-linter-rs/pull/595)
- Accept `latest` for `--version` by @shenxianpeng in [#599](https://github.com/cpp-linter/cpp-linter-rs/pull/599)

### <!-- 4 --> 🛠️ Fixed

- Print errors without a traceback from the pip and npm `cpp-linter` commands by @shenxianpeng in [#587](https://github.com/cpp-linter/cpp-linter-rs/pull/587)
- Label review suggestions that only clang-format changes as clang-format by @shenxianpeng in [#588](https://github.com/cpp-linter/cpp-linter-rs/pull/588)
- Skip files that can't be read instead of stopping the run by @shenxianpeng in [#591](https://github.com/cpp-linter/cpp-linter-rs/pull/591)
- Report clang-format fixes that also change an unchanged line by @shenxianpeng in [#593](https://github.com/cpp-linter/cpp-linter-rs/pull/593)
- Write the Code Quality report to stdout with `--code-quality-file -` by @shenxianpeng in [#590](https://github.com/cpp-linter/cpp-linter-rs/pull/590)
- Drop the Star and Sponsor links from the comment footer by @shenxianpeng in [#594](https://github.com/cpp-linter/cpp-linter-rs/pull/594)
- Pass file names that start with `-` to clang-format and clang-tidy as `./-name` by @shenxianpeng in [#600](https://github.com/cpp-linter/cpp-linter-rs/pull/600)

### <!-- 6 --> 📦 Dependency updates

- Bump git-bot-feedback to 0.12.4 by @shenxianpeng in [#598](https://github.com/cpp-linter/cpp-linter-rs/pull/598)
- Bump version to clang-tools-manager/v0.4.0 by @2bndy5 in [`0dff4fc`](https://github.com/cpp-linter/cpp-linter-rs/commit/0dff4fcd00e6034ab2eefd1a88441fdbd9b8a42e)
- Bump version to cpp-linter/v2.0.0-rc.27 by @2bndy5 in [`aadde2b`](https://github.com/cpp-linter/cpp-linter-rs/commit/aadde2ba070ee7fd33110ff8bb7a86fe294bcab3)

### <!-- 9 --> 🗨️ Changed

- Split the rest_client module into sub-modules by @shenxianpeng in [#597](https://github.com/cpp-linter/cpp-linter-rs/pull/597)

[cpp-linter/v2.0.0-rc.27]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.26...cpp-linter/v2.0.0-rc.27

Full commit diff: [`cpp-linter/v2.0.0-rc.26...cpp-linter/v2.0.0-rc.27`][cpp-linter/v2.0.0-rc.27]

## [cpp-linter/v2.0.0-rc.26] - 2026-11-17

### <!-- 1 --> 🚀 Added

- Skip posting thread or review comments on PRs from forks by @2bndy5 in [#557](https://github.com/cpp-linter/cpp-linter-rs/pull/557)
- Add `--strict` and `--sarif-file -` for local runs by @shenxianpeng in [#584](https://github.com/cpp-linter/cpp-linter-rs/pull/584)
- Log when GitHub will drop file annotations over its per-step cap by @shenxianpeng in [#583](https://github.com/cpp-linter/cpp-linter-rs/pull/583)

### <!-- 4 --> 🛠️ Fixed

- Skip a file when clang-format fails to run by @shenxianpeng in [#550](https://github.com/cpp-linter/cpp-linter-rs/pull/550)
- Leave `clang-analyzer-*` out of the default `--tidy-checks` by @shenxianpeng in [#561](https://github.com/cpp-linter/cpp-linter-rs/pull/561)
- Don't drop clang-tidy diagnostics when colors are on by @shenxianpeng in [#563](https://github.com/cpp-linter/cpp-linter-rs/pull/563)
- Make clang tool install logs say what actually happened by @shenxianpeng in [#572](https://github.com/cpp-linter/cpp-linter-rs/pull/572)
- Don't abort the run on non-UTF-8 files or hide clang-format failures by @shenxianpeng in [#573](https://github.com/cpp-linter/cpp-linter-rs/pull/573)
- Blank `--ignore` ignores every file; patches break on a missing final newline by @shenxianpeng in [#574](https://github.com/cpp-linter/cpp-linter-rs/pull/574)
- List a clang-tidy note once per review suggestion by @shenxianpeng in [#582](https://github.com/cpp-linter/cpp-linter-rs/pull/582)

### <!-- 6 --> 📦 Dependency updates

- Bump the cargo group with 6 updates by @dependabot[bot] in [#553](https://github.com/cpp-linter/cpp-linter-rs/pull/553)
- Bump the cargo group with 4 updates by @dependabot[bot] in [#576](https://github.com/cpp-linter/cpp-linter-rs/pull/576)
- Bump git-bot-feedback by @2bndy5 in [#580](https://github.com/cpp-linter/cpp-linter-rs/pull/580)
- Bump version to clang-tools-manager/v0.3.4 by @2bndy5 in [`d2b636d`](https://github.com/cpp-linter/cpp-linter-rs/commit/d2b636dd3afaa3fc5b10d37ae848b049b7e1c9ab)
- Bump version to cpp-linter/v2.0.0-rc.26 by @2bndy5 in [`3e08470`](https://github.com/cpp-linter/cpp-linter-rs/commit/3e084701e69600a575c85bbb08a5129f940d0ddb)

### <!-- 8 --> 📝 Documentation

- Add GitHub Sponsors as a funding channel by @shenxianpeng in [#571](https://github.com/cpp-linter/cpp-linter-rs/pull/571)

[cpp-linter/v2.0.0-rc.26]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.25...cpp-linter/v2.0.0-rc.26

Full commit diff: [`cpp-linter/v2.0.0-rc.25...cpp-linter/v2.0.0-rc.26`][cpp-linter/v2.0.0-rc.26]

## [cpp-linter/v2.0.0-rc.25] - 2026-11-02

### <!-- 1 --> 🚀 Added

- Add `--gen-patch-path` to choose where the patch is written by @shenxianpeng in [#538](https://github.com/cpp-linter/cpp-linter-rs/pull/538)
- Accept and ignore v1's `--jobs` with a deprecation warning by @shenxianpeng in [#536](https://github.com/cpp-linter/cpp-linter-rs/pull/536)
- Try system package managers before PyPI when allowed by @shenxianpeng in [#539](https://github.com/cpp-linter/cpp-linter-rs/pull/539)

### <!-- 4 --> 🛠️ Fixed

- Resolve a relative `--database` against the working directory by @shenxianpeng in [#537](https://github.com/cpp-linter/cpp-linter-rs/pull/537)
- Resolve relative `--summary-output-file` and `--sarif-file` against the working directory by @shenxianpeng in [#541](https://github.com/cpp-linter/cpp-linter-rs/pull/541)
- Allow combining `--pr-review` and its v1 aliases by @shenxianpeng in [#547](https://github.com/cpp-linter/cpp-linter-rs/pull/547)

### <!-- 6 --> 📦 Dependency updates

- Bump the cargo group with 6 updates by @dependabot[bot] in [#543](https://github.com/cpp-linter/cpp-linter-rs/pull/543)
- Bump version to clang-tools-manager/v0.3.3 by @2bndy5 in [`7a545d4`](https://github.com/cpp-linter/cpp-linter-rs/commit/7a545d412640d71dc50767e45f0adb8f9227fd96)
- Bump version to cpp-linter/v2.0.0-rc.25 by @2bndy5 in [`1918797`](https://github.com/cpp-linter/cpp-linter-rs/commit/1918797c3e7f4e82f8dbf1db9f8203419672f490)

[cpp-linter/v2.0.0-rc.25]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.24...cpp-linter/v2.0.0-rc.25

Full commit diff: [`cpp-linter/v2.0.0-rc.24...cpp-linter/v2.0.0-rc.25`][cpp-linter/v2.0.0-rc.25]

## [cpp-linter/v2.0.0-rc.24] - 2026-10-30

### <!-- 1 --> 🚀 Added

- Print patch to stdout if it exists by @2bndy5 in [#459](https://github.com/cpp-linter/cpp-linter-rs/pull/459)
- Redesign the comment footer with website, star and sponsor links by @shenxianpeng in [#473](https://github.com/cpp-linter/cpp-linter-rs/pull/473)
- Write clang-tidy diagnostics to a SARIF 2.1.0 file by @shenxianpeng in [#479](https://github.com/cpp-linter/cpp-linter-rs/pull/479)
- Apply clang-tidy fixes to other analyzed files by @2bndy5 in [`cc29a7e`](https://github.com/cpp-linter/cpp-linter-rs/commit/cc29a7e585c575ee12907fce3fc6529d824304dc)
- Report clang-tidy fixes that could not be applied to other files by @shenxianpeng in [#508](https://github.com/cpp-linter/cpp-linter-rs/pull/508)
- Add `--fix` as alias to new `--gen-patch/-F` arg by @2bndy5 in [#511](https://github.com/cpp-linter/cpp-linter-rs/pull/511)

### <!-- 4 --> 🛠️ Fixed

- Increase test coverage; fix `--mod-sys`/`--no-mod-sys` flags by @shenxianpeng in [#486](https://github.com/cpp-linter/cpp-linter-rs/pull/486)
- Never let clang-tidy modify the worktree by @shenxianpeng in [#488](https://github.com/cpp-linter/cpp-linter-rs/pull/488)
- Shift changed lines past clang-tidy fixes above them by @shenxianpeng in [#491](https://github.com/cpp-linter/cpp-linter-rs/pull/491)
- Close behavior gaps with cpp-linter v1 by @shenxianpeng in [#492](https://github.com/cpp-linter/cpp-linter-rs/pull/492)
- Restore v1's `-t`/`-g` short flags by @2bndy5 in [`d8c28eb`](https://github.com/cpp-linter/cpp-linter-rs/commit/d8c28eb698d6275618ca58f5b21e70afd8aeb0ff)
- Bump git-bot-feedback and resolve file paths correctly by @2bndy5 in [#525](https://github.com/cpp-linter/cpp-linter-rs/pull/525)
- Count review suggestions merged into one comment as within the diff by @shenxianpeng in [#531](https://github.com/cpp-linter/cpp-linter-rs/pull/531)

### <!-- 6 --> 📦 Dependency updates

- Bump the cargo group across 1 directory with 10 updates by @dependabot[bot] in [#443](https://github.com/cpp-linter/cpp-linter-rs/pull/443)
- Bump the cargo group with 6 updates by @dependabot[bot] in [#466](https://github.com/cpp-linter/cpp-linter-rs/pull/466)
- Bump the cargo group with 5 updates by @dependabot[bot] in [#504](https://github.com/cpp-linter/cpp-linter-rs/pull/504)
- Bump transitive dependencies by @2bndy5 in [`4cb2e2c`](https://github.com/cpp-linter/cpp-linter-rs/commit/4cb2e2c859fe460f0d5a241f5db7f681d5957d7b)
- Bump git-bot-feedback from v0.8.6 to v0.8.8 by @2bndy5 in [#515](https://github.com/cpp-linter/cpp-linter-rs/pull/515)
- Bump jsonschema from 0.58.6 to 0.59.0 in the cargo group by @dependabot[bot] in [#521](https://github.com/cpp-linter/cpp-linter-rs/pull/521)
- Bump version to clang-tools-manager/v0.3.2 by @2bndy5 in [`bd385e5`](https://github.com/cpp-linter/cpp-linter-rs/commit/bd385e5b4d918631fb7d740c600b7884aadc0144)
- Bump version to cpp-linter/v2.0.0-rc.24 by @2bndy5 in [`3ac3fac`](https://github.com/cpp-linter/cpp-linter-rs/commit/3ac3fac75fbe9d0761d0360dc6bb52e566199507)

### <!-- 7 -->🚦 Tests

- Cover wheel-tag parsing and clang advice tallying by @shenxianpeng in [#465](https://github.com/cpp-linter/cpp-linter-rs/pull/465)
- Cover platform-specific branches and Windows package managers by @shenxianpeng in [#519](https://github.com/cpp-linter/cpp-linter-rs/pull/519)

### <!-- 8 --> 📝 Documentation

- Rework the READMEs to the org layout and fix the install commands by @shenxianpeng in [#464](https://github.com/cpp-linter/cpp-linter-rs/pull/464)

### <!-- 9 --> 🗨️ Changed

- Reword 'fix available' by @2bndy5 in [#458](https://github.com/cpp-linter/cpp-linter-rs/pull/458)
- Move module imports for unix only tests by @2bndy5 in [#487](https://github.com/cpp-linter/cpp-linter-rs/pull/487)

[cpp-linter/v2.0.0-rc.24]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.23...cpp-linter/v2.0.0-rc.24

Full commit diff: [`cpp-linter/v2.0.0-rc.23...cpp-linter/v2.0.0-rc.24`][cpp-linter/v2.0.0-rc.24]

## [cpp-linter/v2.0.0-rc.23] - 2026-07-14

### <!-- 4 --> 🛠️ Fixed

- Updates for latest static binaries by @2bndy5 in [#398](https://github.com/cpp-linter/cpp-linter-rs/pull/398)

### <!-- 6 --> 📦 Dependency updates

- Bump the cargo group across 1 directory with 7 updates by @dependabot[bot] in [#399](https://github.com/cpp-linter/cpp-linter-rs/pull/399)
- Bump version to cpp-linter/v2.0.0-rc.23 by @2bndy5 in [`fbdcfa4`](https://github.com/cpp-linter/cpp-linter-rs/commit/fbdcfa468b2705d090b43e9198c4c928d8fcbe2d)

[cpp-linter/v2.0.0-rc.23]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.22...cpp-linter/v2.0.0-rc.23

Full commit diff: [`cpp-linter/v2.0.0-rc.22...cpp-linter/v2.0.0-rc.23`][cpp-linter/v2.0.0-rc.23]

## [cpp-linter/v2.0.0-rc.22] - 2026-06-28

### <!-- 1 --> 🚀 Added

- Add option for custom path to summary comment output by @2bndy5 in [#388](https://github.com/cpp-linter/cpp-linter-rs/pull/388)

### <!-- 4 --> 🛠️ Fixed

- Use correct output variable names by @2bndy5 in [`7ad731f`](https://github.com/cpp-linter/cpp-linter-rs/commit/7ad731fb5e81fbcd455713c9d2b41de7e78e32e8)
- Use diff line index as 1-based line numbers by @2bndy5 in [#389](https://github.com/cpp-linter/cpp-linter-rs/pull/389)
- Add context lines to generated patch by @2bndy5 in [#390](https://github.com/cpp-linter/cpp-linter-rs/pull/390)

### <!-- 6 --> 📦 Dependency updates

- Bump version to cpp-linter/v2.0.0-rc.22 by @2bndy5 in [`3f3647c`](https://github.com/cpp-linter/cpp-linter-rs/commit/3f3647c8860946dfc4e5a1cdf112822692136e7e)

[cpp-linter/v2.0.0-rc.22]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.21...cpp-linter/v2.0.0-rc.22

Full commit diff: [`cpp-linter/v2.0.0-rc.21...cpp-linter/v2.0.0-rc.22`][cpp-linter/v2.0.0-rc.22]

## [cpp-linter/v2.0.0-rc.21] - 2026-06-23

### <!-- 4 --> 🛠️ Fixed

- Pass `--extra-arg`s to clang-tidy properly by @2bndy5 in [#386](https://github.com/cpp-linter/cpp-linter-rs/pull/386)
- Make repo-root path absolute by @2bndy5 in [#387](https://github.com/cpp-linter/cpp-linter-rs/pull/387)

### <!-- 6 --> 📦 Dependency updates

- Bump version to cpp-linter/v2.0.0-rc.21 by @2bndy5 in [`9a9fe54`](https://github.com/cpp-linter/cpp-linter-rs/commit/9a9fe5432bdc279c0cd9f8ccce390caafcb27a34)

[cpp-linter/v2.0.0-rc.21]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.20...cpp-linter/v2.0.0-rc.21

Full commit diff: [`cpp-linter/v2.0.0-rc.20...cpp-linter/v2.0.0-rc.21`][cpp-linter/v2.0.0-rc.21]

## [cpp-linter/v2.0.0-rc.20] - 2026-06-21

### <!-- 6 --> 📦 Dependency updates

- Bump version to clang-tools-manager/v0.3.1 by @2bndy5 in [`7cc03b5`](https://github.com/cpp-linter/cpp-linter-rs/commit/7cc03b532394b03ec333de0aed292d72a71d1374)
- Bump version to cpp-linter/v2.0.0-rc.20 by @2bndy5 in [`9eb5f6c`](https://github.com/cpp-linter/cpp-linter-rs/commit/9eb5f6cf686d4278f56fb14a8ee4e4cf3a407164)

[cpp-linter/v2.0.0-rc.20]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.19...cpp-linter/v2.0.0-rc.20

Full commit diff: [`cpp-linter/v2.0.0-rc.19...cpp-linter/v2.0.0-rc.20`][cpp-linter/v2.0.0-rc.20]

## [cpp-linter/v2.0.0-rc.19] - 2026-06-21

### <!-- 1 --> 🚀 Added

- Use diff instead of clang-format XML output by @2bndy5 in [#347](https://github.com/cpp-linter/cpp-linter-rs/pull/347)
- Use stricter linting rules by @2bndy5 in [#353](https://github.com/cpp-linter/cpp-linter-rs/pull/353)
- Get clang-tidy fixes regardless of tidy-review value by @2bndy5 in [#354](https://github.com/cpp-linter/cpp-linter-rs/pull/354)
- Merge review suggestions from both clang tools by @2bndy5 in [#358](https://github.com/cpp-linter/cpp-linter-rs/pull/358)
- Add logs about summarizing PR reviews by @2bndy5 in [#371](https://github.com/cpp-linter/cpp-linter-rs/pull/371)
- Allow explicit use of package managers by @2bndy5 in [#372](https://github.com/cpp-linter/cpp-linter-rs/pull/372)
- Add colors to `--help` output and uniform logging by @2bndy5 in [#374](https://github.com/cpp-linter/cpp-linter-rs/pull/374)
- Add `fix-patch-path` output variable by @2bndy5 in [#378](https://github.com/cpp-linter/cpp-linter-rs/pull/378)

### <!-- 2 --> 🚫 Deprecated

- Replace `--tidy-review`/`--format-review` with `--pr-review` by @2bndy5 in [#377](https://github.com/cpp-linter/cpp-linter-rs/pull/377)

### <!-- 4 --> 🛠️ Fixed

- Respect verbosity per GitHub Actions env var by @2bndy5 in [#346](https://github.com/cpp-linter/cpp-linter-rs/pull/346)
- Do not change directory to `repo-root` by @2bndy5 in [#349](https://github.com/cpp-linter/cpp-linter-rs/pull/349)
- Bump git-bot-feedback to v0.6.1 by @2bndy5 in [#363](https://github.com/cpp-linter/cpp-linter-rs/pull/363)
- Prevent PR review summary exceeding 65535 len by @2bndy5 in [#370](https://github.com/cpp-linter/cpp-linter-rs/pull/370)

### <!-- 6 --> 📦 Dependency updates

- Bump version to clang-tools-manager/v0.3.0 by @2bndy5 in [`f7f7b25`](https://github.com/cpp-linter/cpp-linter-rs/commit/f7f7b254f037d5817574494481fd18ca652a42e3)
- Bump version to cpp-linter/v2.0.0-rc.19 by @2bndy5 in [`8f49650`](https://github.com/cpp-linter/cpp-linter-rs/commit/8f49650b709e0b6dbc347c30d79c1c224aebc798)

### <!-- 8 --> 📝 Documentation

- Expand clang-tools-manager/README by @2bndy5 in [#366](https://github.com/cpp-linter/cpp-linter-rs/pull/366)

[cpp-linter/v2.0.0-rc.19]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.18...cpp-linter/v2.0.0-rc.19

Full commit diff: [`cpp-linter/v2.0.0-rc.18...cpp-linter/v2.0.0-rc.19`][cpp-linter/v2.0.0-rc.19]

## [cpp-linter/v2.0.0-rc.18] - 2026-06-10

### <!-- 1 --> 🚀 Added

- Use concrete error types by @2bndy5 in [#343](https://github.com/cpp-linter/cpp-linter-rs/pull/343)
- Make diff without libgit2 by @2bndy5 in [#344](https://github.com/cpp-linter/cpp-linter-rs/pull/344)

### <!-- 6 --> 📦 Dependency updates

- Bump version to clang-tools-manager/v0.2.1 by @2bndy5 in [`f4033b5`](https://github.com/cpp-linter/cpp-linter-rs/commit/f4033b5c1807fb3889cbb3c396d0f292bac92d25)
- Bump version to cpp-linter/v2.0.0-rc.18 by @2bndy5 in [`83c1b4a`](https://github.com/cpp-linter/cpp-linter-rs/commit/83c1b4aa29c8e388372351724c395a6a3bad7769)

[cpp-linter/v2.0.0-rc.18]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.17...cpp-linter/v2.0.0-rc.18

Full commit diff: [`cpp-linter/v2.0.0-rc.17...cpp-linter/v2.0.0-rc.18`][cpp-linter/v2.0.0-rc.18]

## [cpp-linter/v2.0.0-rc.17] - 2026-06-08

### <!-- 4 --> 🛠️ Fixed

- Show used clang tools' version in logs by @2bndy5 in [#336](https://github.com/cpp-linter/cpp-linter-rs/pull/336)
- Rename `clang-installer` to `clang-tools-manager` by @2bndy5 in [#337](https://github.com/cpp-linter/cpp-linter-rs/pull/337)

### <!-- 6 --> 📦 Dependency updates

- Bump version to clang-tools-manager/v0.2.0 by @2bndy5 in [`2505553`](https://github.com/cpp-linter/cpp-linter-rs/commit/25055539eed2ca9f5aca7c65085b826787b52621)
- Bump version to cpp-linter/v2.0.0-rc.17 by @2bndy5 in [`9d83a7f`](https://github.com/cpp-linter/cpp-linter-rs/commit/9d83a7fdbf2ecde4bcc324c921a2d2ffa233e520)

### <!-- 8 --> 📝 Documentation

- Revise third-party license tables in docs by @2bndy5 in [#329](https://github.com/cpp-linter/cpp-linter-rs/pull/329)

[cpp-linter/v2.0.0-rc.17]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.16...cpp-linter/v2.0.0-rc.17

Full commit diff: [`cpp-linter/v2.0.0-rc.16...cpp-linter/v2.0.0-rc.17`][cpp-linter/v2.0.0-rc.17]

## [cpp-linter/v2.0.0-rc.16] - 2026-06-05

### <!-- 4 --> 🛠️ Fixed

- Restore cargo binstall support by @2bndy5 in [#328](https://github.com/cpp-linter/cpp-linter-rs/pull/328)

### <!-- 6 --> 📦 Dependency updates

- Bump version to clang-installer/v0.1.2 by @2bndy5 in [`2aea596`](https://github.com/cpp-linter/cpp-linter-rs/commit/2aea596824ca58387860b392e67e180630db258b)
- Bump version to cpp-linter/v2.0.0-rc.16 by @2bndy5 in [`85d6de5`](https://github.com/cpp-linter/cpp-linter-rs/commit/85d6de5fb3073ae66333d48c3d3275ac07baf02f)

### <!-- 9 --> 🗨️ Changed

- Realign release candidate numbers by @2bndy5 in [`22dd0bb`](https://github.com/cpp-linter/cpp-linter-rs/commit/22dd0bb6bf0493d88ee20fed5acc8ffbf1d32f62)

[cpp-linter/v2.0.0-rc.16]: https://github.com/cpp-linter/cpp-linter-rs/compare/cpp-linter/v2.0.0-rc.1...cpp-linter/v2.0.0-rc.16

Full commit diff: [`cpp-linter/v2.0.0-rc.1...cpp-linter/v2.0.0-rc.16`][cpp-linter/v2.0.0-rc.16]

## [cpp-linter/v2.0.0-rc.1] - 2026-06-04

### <!-- 1 --> 🚀 Added

- Add optional colored log output by @2bndy5 in [#52](https://github.com/cpp-linter/cpp-linter-rs/pull/52)
- Capture and output clang tool's version number by @2bndy5 in [#54](https://github.com/cpp-linter/cpp-linter-rs/pull/54)
- Prefix review comments with marker by @2bndy5 in [`9d2a9a3`](https://github.com/cpp-linter/cpp-linter-rs/commit/9d2a9a3e4c4f91ab778959396e4e153d7cbb6d56)
- Rationale to diagnostic comments in PR reviews by @2bndy5 in [`0923c6a`](https://github.com/cpp-linter/cpp-linter-rs/commit/0923c6a1c61617a09fd914a702959204fc41c26d)
- Switch to `quick_xml` library by @2bndy5 in [#101](https://github.com/cpp-linter/cpp-linter-rs/pull/101)
- Delegate vendoring of OpenSSL to git2 dependency tree by @2bndy5 in [#200](https://github.com/cpp-linter/cpp-linter-rs/pull/200)
- Improve CLI value parsing/docs by @2bndy5 in [#208](https://github.com/cpp-linter/cpp-linter-rs/pull/208)
- Upgrade to rust edition 2024 by @2bndy5 in [#228](https://github.com/cpp-linter/cpp-linter-rs/pull/228)
- Optimize use of `ClangParams` struct by @2bndy5 in [#231](https://github.com/cpp-linter/cpp-linter-rs/pull/231)
- Start phasing out `.unwrap()` calls by @2bndy5 in [#242](https://github.com/cpp-linter/cpp-linter-rs/pull/242)
- Allow specifying the base commit for local (non-CI) diffs by @2bndy5 in [#260](https://github.com/cpp-linter/cpp-linter-rs/pull/260)
- Install clang tools on demand by @2bndy5 in [#279](https://github.com/cpp-linter/cpp-linter-rs/pull/279)
- Migrate to git-bot-feedback lib by @2bndy5 in [#304](https://github.com/cpp-linter/cpp-linter-rs/pull/304)

### <!-- 4 --> 🛠️ Fixed

- Fix metadata and switch to pypa-publish action by @2bndy5 in [`092e0c2`](https://github.com/cpp-linter/cpp-linter-rs/commit/092e0c20cf66747b59bab4bdf60be29f7f02dcc6)
- Propagate errors by @2bndy5 in [#47](https://github.com/cpp-linter/cpp-linter-rs/pull/47)
- Fix python binding's entry point by @2bndy5 in [`bba2e68`](https://github.com/cpp-linter/cpp-linter-rs/commit/bba2e68f43fa2ee652cc67a18ea2cd1cfbfe537a)
- Clang tools' version output string in PR review summary by @2bndy5 in [`3333796`](https://github.com/cpp-linter/cpp-linter-rs/commit/33337965a240ff791d39d4e4cd6339855ea42fd8)
- Clang-tidy diagnostic comments in PR review by @2bndy5 in [#77](https://github.com/cpp-linter/cpp-linter-rs/pull/77)
- Parse clang-tidy output when `WarningsAsErrors` is asserted by @2bndy5 in [#190](https://github.com/cpp-linter/cpp-linter-rs/pull/190)
- Properly parse xml with no replacements by @2bndy5 in [#230](https://github.com/cpp-linter/cpp-linter-rs/pull/230)
- Use diagnostic name by default by @2bndy5 in [#236](https://github.com/cpp-linter/cpp-linter-rs/pull/236)
- Skip parsing clang-tidy diagnostic rationale by @2bndy5 in [#237](https://github.com/cpp-linter/cpp-linter-rs/pull/237)

### <!-- 6 --> 📦 Dependency updates

- Bump reqwest from 0.12.7 to 0.12.8 in the cargo group by @dependabot[bot] in [#51](https://github.com/cpp-linter/cpp-linter-rs/pull/51)
- Bump the cargo group across 1 directory with 4 updates by @dependabot[bot] in [#58](https://github.com/cpp-linter/cpp-linter-rs/pull/58)
- Bump the cargo group across 1 directory with 13 updates by @dependabot[bot] in [#73](https://github.com/cpp-linter/cpp-linter-rs/pull/73)
- Bump the cargo group across 1 directory with 7 updates by @dependabot[bot] in [#82](https://github.com/cpp-linter/cpp-linter-rs/pull/82)
- Bump the cargo group across 1 directory with 16 updates by @dependabot[bot] in [#98](https://github.com/cpp-linter/cpp-linter-rs/pull/98)
- Bump the cargo group across 1 directory with 14 updates by @dependabot[bot] in [#116](https://github.com/cpp-linter/cpp-linter-rs/pull/116)
- Bump the cargo group with 7 updates by @dependabot[bot] in [#120](https://github.com/cpp-linter/cpp-linter-rs/pull/120)
- Bump tokio from 1.44.0 to 1.44.2 by @dependabot[bot] in [#128](https://github.com/cpp-linter/cpp-linter-rs/pull/128)
- Bump the cargo group across 1 directory with 8 updates by @dependabot[bot] in [#129](https://github.com/cpp-linter/cpp-linter-rs/pull/129)
- Bump the cargo group across 1 directory with 9 updates by @dependabot[bot] in [#139](https://github.com/cpp-linter/cpp-linter-rs/pull/139)
- Switch to uv and nox by @2bndy5 in [#145](https://github.com/cpp-linter/cpp-linter-rs/pull/145)
- Migrate to napi-rs v3 by @2bndy5 in [#164](https://github.com/cpp-linter/cpp-linter-rs/pull/164)
- Update cargo dependencies by @2bndy5 in [`9663a04`](https://github.com/cpp-linter/cpp-linter-rs/commit/9663a04ffcc83c70d890c052ba7a4176ed3e69f1)
- Bump the cargo group across 1 directory with 6 updates by @dependabot[bot] in [#176](https://github.com/cpp-linter/cpp-linter-rs/pull/176)
- Bump the cargo group with 5 updates by @dependabot[bot] in [#180](https://github.com/cpp-linter/cpp-linter-rs/pull/180)
- Bump the cargo group with 4 updates by @dependabot[bot] in [#185](https://github.com/cpp-linter/cpp-linter-rs/pull/185)
- Bump the cargo group across 1 directory with 11 updates by @dependabot[bot] in [#202](https://github.com/cpp-linter/cpp-linter-rs/pull/202)
- Bump the cargo group across 1 directory with 6 updates by @dependabot[bot] in [#209](https://github.com/cpp-linter/cpp-linter-rs/pull/209)
- Bump the cargo group across 1 directory with 8 updates by @dependabot[bot] in [#223](https://github.com/cpp-linter/cpp-linter-rs/pull/223)
- Bump the cargo group with 8 updates by @dependabot[bot] in [#240](https://github.com/cpp-linter/cpp-linter-rs/pull/240)
- Bump git2 from 0.20.3 to 0.20.4 by @dependabot[bot] in [#258](https://github.com/cpp-linter/cpp-linter-rs/pull/258)
- Bump the cargo group across 1 directory with 12 updates by @dependabot[bot] in [#265](https://github.com/cpp-linter/cpp-linter-rs/pull/265)
- Bump the cargo group across 1 directory with 7 updates by @dependabot[bot] in [#276](https://github.com/cpp-linter/cpp-linter-rs/pull/276)
- Bump version to clang-installer/v0.1.1 by @2bndy5 in [`24ed0a4`](https://github.com/cpp-linter/cpp-linter-rs/commit/24ed0a4556bf5169b8da5c06eef29f5694caa2cd)
- Bump version to cpp-linter/v2.0.0-rc.1 by @2bndy5 in [`2c65f26`](https://github.com/cpp-linter/cpp-linter-rs/commit/2c65f26bc24060e5f80271ef315f54dced30b9cd)

### <!-- 8 --> 📝 Documentation

- Switch to mkdocs by @2bndy5 in [`da09e54`](https://github.com/cpp-linter/cpp-linter-rs/commit/da09e542488ace2c11b60d83963912ef57b4d754)
- [rust API] update logo, favicon, and some links by @2bndy5 in [`31b7add`](https://github.com/cpp-linter/cpp-linter-rs/commit/31b7add5ea8b1938ea4f816f27a732f3ec8d5227)
- Fix typo in doc string comment by @2bndy5 in [`9463247`](https://github.com/cpp-linter/cpp-linter-rs/commit/9463247d5fc127a765243893f54c3745f940094d)

### <!-- 9 --> 🗨️ Changed

- Refactor files by @2bndy5 in [#38](https://github.com/cpp-linter/cpp-linter-rs/pull/38)
- Metadata changes by @2bndy5 in [`f4237ae`](https://github.com/cpp-linter/cpp-linter-rs/commit/f4237ae593e468eca0e63169c9360e97bd6e1f26)
- Update READMEs by @2bndy5 in [`3e9c128`](https://github.com/cpp-linter/cpp-linter-rs/commit/3e9c12846c0eb96f8cdd68fc7435bd8965e7ce6a)
- Some cleanup from release trials by @2bndy5 in [`25c3951`](https://github.com/cpp-linter/cpp-linter-rs/commit/25c3951b0ecef9e078ea71932c9401ad8abc2a28)
- Rename repository by @2bndy5 in [`5e3d93f`](https://github.com/cpp-linter/cpp-linter-rs/commit/5e3d93f53e98bbfed56057d2f3984f65c7835550)
- Reorganize repo folders by @2bndy5 in [`d30125b`](https://github.com/cpp-linter/cpp-linter-rs/commit/d30125bbe9015d7ea070a3b8c20fcc9acc56dbc0)
- Better Benchmark by @2bndy5 in [#92](https://github.com/cpp-linter/cpp-linter-rs/pull/92)
- Use `Client` instance by reference by @2bndy5 in [#141](https://github.com/cpp-linter/cpp-linter-rs/pull/141)
- Review CI by @2bndy5 in [#195](https://github.com/cpp-linter/cpp-linter-rs/pull/195)
- Use clap derive feature by @2bndy5 in [#204](https://github.com/cpp-linter/cpp-linter-rs/pull/204)
- Adhere to new clippy lint warning by @2bndy5 in [#255](https://github.com/cpp-linter/cpp-linter-rs/pull/255)
- Prepare to release individual packages by @2bndy5 in [#302](https://github.com/cpp-linter/cpp-linter-rs/pull/302)

[cpp-linter/v2.0.0-rc.1]: https://github.com/cpp-linter/cpp-linter-rs/compare/2e25fec0a447df24d0bcc1b80f6624040bab755e...cpp-linter/v2.0.0-rc.1

Full commit diff: [`2e25fec...cpp-linter/v2.0.0-rc.1`][cpp-linter/v2.0.0-rc.1]

<!-- generated by git-cliff -->
