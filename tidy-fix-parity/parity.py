"""Compare what cpp-linter reports and fixes with clang-tidy itself on real projects.

For every translation unit (TU) of the projects in projects.toml:

1. run `clang-tidy -fix --format-style=none` on it;
2. run cpp-linter with `--gen-patch` and `--sarif-file` on the same TU and take
   its patched files and its diagnostics;
3. compile both results (`-fsyntax-only`) with the project's own compile command;
4. compare the diagnostics cpp-linter reports about the TU with the ones that
   clang-tidy printed (file, line, column, check, severity and message).

The run fails if cpp-linter breaks the build of a TU where `clang-tidy -fix`
does not, or reports other diagnostics than clang-tidy. Other differences are
only reported.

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
import re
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
from urllib.parse import unquote

import tomllib

HERE = Path(__file__).resolve().parent
SRC_EXT = (".c", ".cc", ".cpp", ".cxx")
EXTENSIONS = "c,cc,cpp,cxx,h,hpp"
DEFAULT_CHECKS = (
    "-*,boost-*,bugprone-*,performance-*,readability-*,portability-*"
    ",modernize-*,cppcoreguidelines-*,misc-*"
)
CACHE = ".cpp-linter-cache"
# A diagnostic as clang-tidy prints it: `<file>:<line>:<col>: <severity>: <message> [<check>]`
DIAG = re.compile(
    r"^(?P<file>.+?):(?P<line>\d+):(?P<col>\d+): (?P<severity>warning|error): "
    r"(?P<message>.*) \[(?P<check>[^\]\s]+)\]$"
)
# Projects can turn on colors in their .clang-tidy (`UseColor: true`).
ANSI = re.compile(r"\x1b\[[0-9;]*m")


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
    for f in cfg.get("remove", []):
        (root / f).unlink()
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


def tidy_diagnostics(stdout: str, path: Path, directory: str) -> Counter:
    """The diagnostics that clang-tidy printed about the TU at `path`.

    clang-tidy prints a path as the compile database has it, so a relative one
    is relative to the entry's `directory`.
    """
    found: Counter = Counter()
    for ln in ANSI.sub("", stdout).splitlines():
        m = DIAG.match(ln)
        if m and Path(os.path.normpath(Path(directory, m["file"]))) == path:
            # clang-tidy lists all enabled aliases of a check
            # (`[cppcoreguidelines-avoid-magic-numbers,readability-magic-numbers]`);
            # cpp-linter reports the first one.
            check = m["check"].split(",")[0]
            found[
                (
                    int(m["line"]),
                    int(m["col"]),
                    check,
                    m["severity"],
                    m["message"].strip(),
                )
            ] += 1
    return found


def sarif_diagnostics(sarif: Path, rel: str) -> Counter:
    """The diagnostics that cpp-linter wrote to its SARIF log about the TU `rel`."""
    found: Counter = Counter()
    for result in json.loads(sarif.read_text())["runs"][0]["results"]:
        loc = result["locations"][0]["physicalLocation"]
        if unquote(loc["artifactLocation"]["uri"]) != rel:
            continue
        region = loc["region"]
        found[
            (
                region["startLine"],
                region.get("startColumn", 0),
                result["ruleId"],
                result["level"],
                result["message"]["text"],
            )
        ] += 1
    return found


def show(diag: tuple) -> str:
    line, col, check, severity, message = diag
    return f"{line}:{col}: {severity}: {message} [{check}]"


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
    tidy_diags = tidy_diagnostics(tidy.stdout, path, entry["directory"])
    reset(root)

    # cpp-linter
    sarif = root.with_name(root.name + ".sarif")  # outside the project tree
    sarif.unlink(missing_ok=True)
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
            f"--sarif-file={sarif}",
        ],
        root,
    )
    res["cpp_linter_s"] = round(time.monotonic() - start, 1)
    patched_root = root / CACHE / "patched"
    if run.returncode != 0 or (not patched_root.is_dir() and fixed != orig):
        res["outcome"] = "cpp-linter failed"
        res["error"] = (run.stdout + run.stderr)[-1500:]
        return res
    if not sarif.is_file():
        res["outcome"] = "cpp-linter failed"
        res["error"] = "no SARIF log was written\n" + (run.stdout + run.stderr)[-1500:]
        return res
    ours_diags = sarif_diagnostics(sarif, tu.rel)
    res["diagnostics"] = sum(tidy_diags.values())
    missing = sorted((tidy_diags - ours_diags).elements())
    extra = sorted((ours_diags - tidy_diags).elements())
    if missing or extra:
        res["diagnostics_differ"] = [f"- {show(d)}" for d in missing] + [
            f"+ {show(d)}" for d in extra
        ]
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
    diag_bad = [r for r in results if r.get("diagnostics_differ")]
    diag_total = sum(r.get("diagnostics", 0) for r in results)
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
        (
            f"**cpp-linter reports other diagnostics than clang-tidy on {len(diag_bad)} TUs.**"
            if diag_bad
            else f"cpp-linter reports the same {diag_total} diagnostics as clang-tidy."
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
    if diag_bad:
        title = (
            "Diagnostics that differ (`-` clang-tidy only, `+` cpp-linter only)"
            f" ({len(diag_bad)})"
        )
        lines.extend(["", f"<details><summary>{title}</summary>", ""])
        for r in diag_bad:
            lines.extend(
                [
                    f"#### {r['project']}/{r['file']}",
                    "",
                    "```diff",
                    "\n".join(r["diagnostics_differ"][:50]),
                    "```",
                    "",
                ]
            )
        lines.append("</details>")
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
            r["outcome"] in ("cpp-linter breaks", "cpp-linter failed")
            or r.get("diagnostics_differ")
            for r in results
        )
        else 0
    )


if __name__ == "__main__":
    sys.exit(main())
