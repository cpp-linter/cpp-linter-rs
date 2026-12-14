"""Compare the fixes cpp-linter applies with `clang-tidy -fix` on real projects.

For every translation unit (TU) of the projects in projects.toml:

1. run `clang-tidy -fix --format-style=none` on it;
2. run cpp-linter with `--gen-patch` on the same TU and take its patched files;
3. compile both results (`-fsyntax-only`) with the project's own compile command.

The run fails if cpp-linter breaks the build of a TU where `clang-tidy -fix`
does not. Other differences are only reported.

Only the TU is compared: cpp-linter analyzes only the TU here and never changes
a file it did not analyze, so header edits of `clang-tidy -fix` are left out.
"""

from __future__ import annotations

import argparse
import difflib
import glob
import hashlib
import json
import os
import queue
import shlex
import shutil
import subprocess
import sys
import threading
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

import tomllib

HERE = Path(__file__).resolve().parent
SRC_EXT = (".c", ".cc", ".cpp", ".cxx")
EXTENSIONS = "c,cc,cpp,cxx,h,hpp"
DEFAULT_CHECKS = (
    "-*,boost-*,bugprone-*,performance-*,readability-*,portability-*"
    ",modernize-*,cppcoreguidelines-*,misc-*"
)
CACHE = ".cpp-linter-cache"


def sh(
    cmd: list[str] | str, cwd: Path, timeout: int = 900
) -> subprocess.CompletedProcess:
    try:
        return subprocess.run(
            cmd,
            cwd=cwd,
            shell=isinstance(cmd, str),
            check=False,
            capture_output=True,
            text=True,
            errors="replace",
            timeout=timeout,
        )
    except subprocess.TimeoutExpired as exc:
        return subprocess.CompletedProcess(
            cmd, -1, "", f"timed out after {exc.timeout}s"
        )


def must(cmd: list[str] | str, cwd: Path) -> None:
    proc = sh(cmd, cwd)
    if proc.returncode:
        raise RuntimeError(f"`{cmd}` failed in {cwd}:\n{proc.stdout}\n{proc.stderr}")


# --- project setup ----------------------------------------------------------


def setup(name: str, cfg: dict, root: Path) -> None:
    """Check out the pinned commit and write build/compile_commands.json."""
    stamp = json.dumps(cfg, sort_keys=True)
    if setup_stamp(root) == stamp:
        return
    shutil.rmtree(root, ignore_errors=True)
    root.mkdir(parents=True)
    for cmd in (
        ["git", "init", "-q"],
        ["git", "fetch", "-q", "--depth=1", cfg["url"], cfg["commit"]],
        ["git", "checkout", "-q", "FETCH_HEAD"],
    ):
        must(cmd, root)
    if "configure" in cfg:
        must(cfg["configure"] + " -DCMAKE_EXPORT_COMPILE_COMMANDS=ON", root)
    else:
        files = sorted({f for g in cfg["sources"] for f in glob.glob(g, root_dir=root)})
        db = [
            {
                "directory": str(root),
                "file": f,
                "command": cfg["command"].format(file=f),
            }
            for f in files
        ]
        (root / "build").mkdir()
        (root / "build" / "compile_commands.json").write_text(json.dumps(db, indent=1))
    # Keep what the configure step changed in the source tree (zlib renames
    # one of its headers, for example), so that resetting a TU goes back to this state.
    with open(root / ".git" / "info" / "exclude", "a") as fh:
        fh.write(f"/build/\n/{CACHE}/\n")
    must(["git", "add", "-A"], root)
    must(
        [
            "git",
            "-c",
            "user.name=parity",
            "-c",
            "user.email=parity@localhost",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "configured",
        ],
        root,
    )
    # Written last, so that an unfinished setup (or a changed pin) is set up again.
    (root / ".git" / "parity-setup").write_text(stamp)


def setup_stamp(root: Path) -> str | None:
    """The project config that `root` was set up with, if its setup finished."""
    try:
        return (root / ".git" / "parity-setup").read_text()
    except OSError:
        return None


def copy_tree(src: Path, dst: Path) -> None:
    """A copy of a configured project, with the compile database moved along."""
    if dst.exists():
        if setup_stamp(dst) == setup_stamp(src):
            return
        shutil.rmtree(dst)
    # Prepared next to `dst` and renamed last, so an unfinished copy is never reused.
    tmp = dst.with_name(dst.name + ".partial")
    shutil.rmtree(tmp, ignore_errors=True)
    shutil.copytree(src, tmp, symlinks=True)
    db = tmp / "build" / "compile_commands.json"
    db.write_text(db.read_text().replace(str(src), str(dst)))
    tmp.rename(dst)


@dataclass
class Tu:
    project: str
    rel: str  # path of the TU from the project's root
    entry: dict  # compile database entry, with paths of the configured tree


def load_tus(project: str, root: Path) -> list[Tu]:
    db = json.loads((root / "build" / "compile_commands.json").read_text())
    seen: set[str] = set()
    out = []
    for e in db:
        f = Path(e["directory"], e["file"]).resolve()
        rel = os.path.relpath(f, root)
        if not rel.endswith(SRC_EXT) or rel.startswith(("..", "build/")) or rel in seen:
            continue
        seen.add(rel)
        out.append(Tu(project, rel, dict(e, file=str(f))))
    return out


def moved(entry: dict, src: Path, dst: Path) -> dict:
    return json.loads(json.dumps(entry).replace(str(src), str(dst)))


# --- one TU -----------------------------------------------------------------


def compile_args(entry: dict) -> list[str]:
    args = (
        list(entry["arguments"])
        if "arguments" in entry
        else shlex.split(entry["command"])
    )
    out: list[str] = []
    skip = False
    for a in args:
        if skip:
            skip = False
        elif a == "-o":
            skip = True
        elif a != "-c" and not a.startswith("-W") or a.startswith("-Wl,"):
            out.append(a)
    return out + ["-fsyntax-only", "-w"]


def compiles(entry: dict) -> tuple[bool, str]:
    proc = sh(compile_args(entry), Path(entry["directory"]), 300)
    errors = [ln for ln in proc.stderr.splitlines() if ": error: " in ln]
    return proc.returncode == 0, errors[0] if errors else proc.stderr.strip()[-300:]


def reset(root: Path) -> None:
    must(["git", "checkout", "-q", "--", "."], root)
    must(["git", "clean", "-qfd"], root)
    shutil.rmtree(root / CACHE, ignore_errors=True)


def digest(data: bytes) -> str:
    return hashlib.sha1(data).hexdigest()[:12]


def check_tu(tu: Tu, root: Path, args: argparse.Namespace) -> dict:
    entry = tu.entry
    path = root / tu.rel
    reset(root)
    orig = path.read_bytes()
    res: dict = {"project": tu.project, "file": tu.rel}

    # clang-tidy -fix
    tidy = sh(
        [
            str(args.clang_tidy_dir / "clang-tidy"),
            "-p",
            "build",
            f"--checks={args.checks}",
            "-fix",
            "--format-style=none",
            str(path),
        ],
        root,
    )
    if "NOT been applied" in tidy.stderr or tidy.returncode < 0:
        # clang-tidy refuses to fix a TU with compiler errors (`--quiet` hides that)
        res["outcome"] = "skipped"
        return res
    fixed = path.read_bytes()
    fixed_ok, fixed_err = compiles(entry)
    reset(root)

    # cpp-linter
    start = time.monotonic()
    run = sh(
        [
            str(args.cpp_linter),
            f"--version={args.clang_tidy_dir}",
            "--style=",
            "--lines-changed-only=false",
            "--files-changed-only=false",
            f"--ignore=|!{tu.rel}",
            "--database=build",
            f"--tidy-checks={args.checks}",
            f"--extensions={EXTENSIONS}",
            "--gen-patch",
        ],
        root,
    )
    res["cpp_linter_s"] = round(time.monotonic() - start, 1)
    patched_root = root / CACHE / "patched"
    if run.returncode != 0 or (not patched_root.is_dir() and fixed != orig):
        res["outcome"] = "cpp-linter failed"
        res["error"] = (run.stdout + run.stderr)[-1500:]
        return res
    for f in patched_root.rglob("*") if patched_root.is_dir() else []:
        if f.is_file() and not f.name.endswith(".yml"):
            shutil.copyfile(f, root / f.relative_to(patched_root))
    ours = path.read_bytes()
    ours_ok, ours_err = compiles(entry) if ours != orig else (True, "")

    if fixed == ours:
        res["outcome"] = "no fix" if fixed == orig else "same"
        if not fixed_ok:
            res["outcome"] = "same, both break"
    elif fixed_ok and not ours_ok:
        res["outcome"] = "cpp-linter breaks"
    elif ours_ok and not fixed_ok:
        res["outcome"] = "only -fix breaks"
    else:
        res["outcome"] = "differs" if ours_ok else "differs, both break"
    if res["outcome"] not in ("same", "no fix"):
        res["diff"] = "".join(
            difflib.unified_diff(
                fixed.decode(errors="replace").splitlines(keepends=True),
                ours.decode(errors="replace").splitlines(keepends=True),
                f"clang-tidy -fix/{tu.rel}",
                f"cpp-linter/{tu.rel}",
                n=1,
            )
        )
        res["error"] = ours_err if not ours_ok else fixed_err
    res["orig"], res["fixed"], res["ours"] = digest(orig), digest(fixed), digest(ours)
    return res


# --- report -----------------------------------------------------------------

COLUMNS = [
    "same",
    "no fix",
    "differs",
    "cpp-linter breaks",
    "only -fix breaks",
    "same, both break",
    "differs, both break",
    "cpp-linter failed",
    "skipped",
]


def report(results: list[dict], tidy_version: str) -> str:
    by_project: dict[str, Counter] = {}
    for r in results:
        by_project.setdefault(r["project"], Counter())[r["outcome"]] += 1
    total = sum(by_project.values(), Counter())
    bad = [
        r for r in results if r["outcome"] in ("cpp-linter breaks", "cpp-linter failed")
    ]
    lines = [
        f"## clang-tidy -fix parity, {tidy_version}",
        "",
        f"{len(results)} TUs. "
        + (
            f"**cpp-linter breaks or fails on {len(bad)} where `clang-tidy -fix` doesn't.**"
            if bad
            else "cpp-linter never breaks a TU that `clang-tidy -fix` keeps compiling."
        ),
        "",
        "| project | " + " | ".join(COLUMNS) + " |",
        "|---" * (len(COLUMNS) + 1) + "|",
    ]
    for name, c in [*sorted(by_project.items()), ("**all**", total)]:
        lines.append(
            f"| {name} | " + " | ".join(str(c[k] or "") for k in COLUMNS) + " |"
        )

    def details(title: str, rows: list[dict]) -> None:
        if not rows:
            return
        lines.extend(["", f"<details><summary>{title} ({len(rows)})</summary>", ""])
        for r in rows:
            lines.extend([f"#### {r['project']}/{r['file']}", ""])
            if r.get("error"):
                lines.extend(["```text", r["error"].strip(), "```", ""])
            lines.extend(
                [
                    "```diff",
                    (r.get("diff") or "")[:4000].rstrip(),
                    "```",
                    "",
                ]
            )
        lines.append("</details>")

    details("cpp-linter breaks or fails", bad)
    details("Differences that build", [r for r in results if r["outcome"] == "differs"])
    return "\n".join(lines) + "\n"


# --- main -------------------------------------------------------------------


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument(
        "--cpp-linter", type=Path, required=True, help="the cpp-linter binary"
    )
    ap.add_argument(
        "--clang-tidy-dir", type=Path, required=True, help="folder with clang-tidy"
    )
    ap.add_argument(
        "--work", type=Path, default=Path("parity-work"), help="scratch folder"
    )
    ap.add_argument(
        "--project", action="append", help="only these projects (repeatable)"
    )
    ap.add_argument("--max-tus", type=int, default=0, help="TUs per project (0 = all)")
    ap.add_argument("--jobs", type=int, default=os.cpu_count() or 2)
    ap.add_argument("--checks", default=DEFAULT_CHECKS)
    ap.add_argument("--results", type=Path, default=Path("parity-results.jsonl"))
    ap.add_argument("--summary", type=Path, help="write the Markdown report here too")
    args = ap.parse_args()
    # So that exit code 1 from cpp-linter only means it stopped on an error.
    for var in ("CPP_LINTER_STRICT_EXIT", "PRE_COMMIT"):
        os.environ.pop(var, None)
    # In CI, cpp-linter writes its outputs there; many runs at once garble that file.
    if "GITHUB_OUTPUT" in os.environ:
        os.environ["GITHUB_OUTPUT"] = os.devnull
    args.cpp_linter = args.cpp_linter.resolve()
    args.clang_tidy_dir = args.clang_tidy_dir.resolve()
    work = args.work.resolve()

    projects = tomllib.loads((HERE / "projects.toml").read_text())
    names = args.project or list(projects)
    tidy_version = sh(
        [str(args.clang_tidy_dir / "clang-tidy"), "--version"], work.parent
    )
    tidy_version = next(
        (ln.strip() for ln in tidy_version.stdout.splitlines() if "version" in ln),
        "clang-tidy",
    )

    tus: list[Tu] = []
    for name in names:
        src = work / "src" / name
        print(f"setting up {name}", flush=True)
        setup(name, projects[name], src)
        found = load_tus(name, src)
        found.sort(key=lambda t: hashlib.sha1(f"{name}/{t.rel}".encode()).hexdigest())
        with ThreadPoolExecutor(args.jobs) as ex:
            ok = list(ex.map(lambda t: compiles(t.entry)[0], found))
        found = [t for t, good in zip(found, ok) if good]
        tus.extend(found[: args.max_tus or None])
        print(
            f"  {len(found)} TUs compile, checking {len(found[: args.max_tus or None])}"
        )

    todo: queue.Queue[Tu] = queue.Queue()
    for tu in tus:
        todo.put(tu)
    results: list[dict] = []
    lock = threading.Lock()

    def worker(wid: int) -> None:
        while True:
            try:
                tu = todo.get_nowait()
            except queue.Empty:
                return
            src = work / "src" / tu.project
            dst = work / f"w{wid}" / tu.project
            copy_tree(src, dst)
            tu_here = Tu(tu.project, tu.rel, moved(tu.entry, src, dst))
            try:
                r = check_tu(tu_here, dst, args)
            except (OSError, RuntimeError, ValueError) as exc:  # report it, keep going
                r = {
                    "project": tu.project,
                    "file": tu.rel,
                    "outcome": "cpp-linter failed",
                }
                r["error"] = repr(exc)
            with lock:
                results.append(r)
                print(
                    f"[{len(results)}/{len(tus)}] {tu.project}/{tu.rel}: {r['outcome']}",
                    flush=True,
                )

    with ThreadPoolExecutor(args.jobs) as ex:
        list(ex.map(worker, range(args.jobs)))

    results.sort(key=lambda r: (r["project"], r["file"]))
    args.results.write_text("".join(json.dumps(r) + "\n" for r in results))
    md = report(results, tidy_version)
    print(md)
    if args.summary:
        with open(args.summary, "a") as fh:
            fh.write(md)
    return (
        1
        if any(
            r["outcome"] in ("cpp-linter breaks", "cpp-linter failed") for r in results
        )
        else 0
    )


if __name__ == "__main__":
    sys.exit(main())
