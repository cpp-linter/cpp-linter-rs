#!/bin/sh
# Run cpp-linter on the C/C++ changes that are not pushed yet.
# Exit 2 sends the findings to Claude, which then keeps working.
# Exit 1 tells the user why the check did not run.

top=$(git rev-parse --show-toplevel 2>/dev/null) && cd "$top" || exit 0

# Check only against the project's own rules. clang-tidy also needs compiler flags.
style='' checks='-*' database=''
[ -f .clang-format ] && style='file'
for dir in "${CPP_LINTER_DATABASE:-.}" build */; do
  if [ -f .clang-tidy ] && [ -f "$dir/compile_commands.json" ]; then
    checks='' database=$dir
    break
  fi
done
[ -z "$style" ] && [ -z "$database" ] && exit 0

# In a copy of the index, unstage everything and list the new files,
# so that one diff has every change. The real index stays as it is.
seen=$(git rev-parse --git-path cpp-linter-seen)
tmp=$(mktemp -d) && trap 'rm -rf "$tmp"' EXIT || exit 1
cp "$(git rev-parse --git-path index)" "$tmp/index" 2>/dev/null
export GIT_INDEX_FILE="$tmp/index"
git read-tree --reset HEAD 2>/dev/null && git add -N . 2>/dev/null || exit 0
base=$(git merge-base HEAD '@{upstream}' 2>/dev/null ||
  git merge-base HEAD origin/HEAD 2>/dev/null || echo HEAD)

# Check each state of the code once. The state at session start is not Claude's work.
git diff "$base" -- '*.[ch]' '*.[ch]pp' '*.[ch]xx' '*.cc' '*.hh' >"$tmp/diff"
state=$(git hash-object "$tmp/diff")
[ "$state" = "$(cat "$seen" 2>/dev/null)" ] && exit 0
echo "$state" >"$seen"
[ "$1" = start ] || [ ! -s "$tmp/diff" ] && exit 0

if command -v cpp-linter >/dev/null; then
  set -- cpp-linter
else
  set -- uvx 'cpp-linter>=2'
fi
# Use the installed clang tools; without them, cpp-linter downloads the latest ones.
if ! { command -v clang-format && command -v clang-tidy; } >/dev/null; then
  export CPP_LINTER_CLANG_VERSION="${CPP_LINTER_CLANG_VERSION:-latest}"
fi
# clang tools that do not come from Xcode need to be told where its headers are.
if [ "$(uname)" = Darwin ]; then
  export SDKROOT="${SDKROOT:-$(xcrun --show-sdk-path 2>/dev/null)}"
fi
"$@" --strict --diff-base="$base" --style="$style" \
  --tidy-checks="$checks" --database="$database" >"$tmp/out" 2>"$tmp/err" && exit 0

exec >&2
# Keep the findings and leave the log lines out.
if grep -E ':[0-9]+: (note|warning|error): ' "$tmp/out" >"$tmp/findings"; then
  echo 'cpp-linter found problems in the changes that are not pushed yet:'
  cat "$tmp/findings"
  echo 'Fix the ones in code you changed and leave the rest, then give your full answer again.'
  exit 2
fi
echo "cpp-linter did not run: $(grep -im 1 error "$tmp/err")"
exit 1
