#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""The machine check behind "no leaf is alone" (R01, Part 3, "Sane work").

    hygiene.py <leaf>             hold the branch's diff to that leaf's entry in owned_paths.toml
    hygiene.py <session-group>    the same for a detached session's hand-off file
    hygiene.py --check-ownership  assert the ownership map itself is sound

Exit code only: 0 when every check holds, 1 otherwise, each failure naming its check on stderr.

`<leaf>` checks, against the merge base with `--base` (default: `[campaign] base` of
owned_paths.toml), over the committed diff plus the working tree and untracked files:

  ownership     every changed path matches a glob of the leaf
  dependencies  the root workspace's Cargo.lock and every Cargo.toml under it are unchanged
                (`probes/**` has its own workspaces and is exempt)
  clippy        `cargo clippy --workspace --all-targets --locked -- -D warnings`, without and with
                `--features rdm-bench/profile`
  markers       no added allow or expect of dead_code or unused.. (cfg_attr included), todo!(,
                unimplemented!(, dbg!(, TODO
                or FIXME in added lines of source files (a stub of the scaffold predates every
                leaf, so only added lines count)
  python        `uvx ruff check --select F` on the changed .py files, with no config file
  filenames     no added file named like an attempt or scratch, outside `__reports__/**`
  analysis      when the diff touches the analysis package or the study's scripts, grids or
                dictionaries (not `study/data/**`): `uv run pytest -q` in crates/rdm-bench/analysis and
                each crates/rdm-bench/study/test_*.py (a script header runs it, else pytest), since a cell added to a grid without its
                planted values turns the simulator red and nothing else runs that suite

`--check-ownership` checks that the globs of owned_paths.toml are pairwise disjoint within each
level, that every leaf of the roadmap directory (`--roadmap`, default: `[campaign] roadmap`) has an
entry, and that the only files an entry lists as `shared` are those of `[campaign] shared`.

owned_paths.toml starts with the campaign header, `[campaign]` with `base`, `roadmap` and `shared`,
so one script serves every campaign. Its `[owner.*]` entries are checked; the `[history.*]` entries
of an earlier campaign are kept for the record and never read. A leaf lists in `shared` the files
that several leaves of its level add to by design (a span registry): they are exempt from the
disjointness check, and the coordinator resolves their conflicts at rebase.
"""

import argparse
import fnmatch
import re
import subprocess
import sys
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
MARKERS = [
    # Also inside cfg_attr and as expect: a lint silenced only in one build is still silenced.
    r"\b(?:allow|expect)\(\s*dead_code\b",
    r"\b(?:allow|expect)\(\s*unused",
    r"\btodo!\(",
    r"\bunimplemented!\(",
    r"\bdbg!\(",
    r"\bTODO\b",
    r"\bFIXME\b",
]
SOURCE_SUFFIXES = {".rs", ".py", ".toml", ".yml", ".yaml", ".sh"}
SCRATCH_NAMES = ["*_old*", "*_v[0-9]*", "*backup*", "scratch*", "tmp*", "*.orig"]
CHECKS = ["ownership", "dependencies", "clippy", "markers", "python", "filenames", "analysis"]


# --- globs --------------------------------------------------------------------------------------

def glob_regex(pattern: str) -> re.Pattern[str]:
    """`*` stays inside a directory, `**` crosses them, `?` is one character of a name."""
    out, i = "", 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            out, i = out + "(?:.*/)?", i + 3
        elif pattern.startswith("**", i):
            out, i = out + ".*", i + 2
        elif pattern[i] == "*":
            out, i = out + "[^/]*", i + 1
        elif pattern[i] == "?":
            out, i = out + "[^/]", i + 1
        else:
            out, i = out + re.escape(pattern[i]), i + 1
    return re.compile(out + r"\Z")


def matches(pattern: str, path: str) -> bool:
    return glob_regex(pattern).match(path) is not None


def witnesses(pattern: str) -> list[str]:
    """Concrete paths the glob matches: its wildcards filled in two ways."""
    return [
        pattern.replace("**", "w/w").replace("*", fill).replace("?", "w")
        for fill in ("w", "")
    ]


def overlap(a: str, b: str, files: list[str]) -> str | None:
    """A path that both globs match, from their witnesses and the repository's files."""
    for path in witnesses(a) + witnesses(b) + files:
        if matches(a, path) and matches(b, path):
            return path
    return None


# --- the ownership map --------------------------------------------------------------------------

def load_toml(owned: Path) -> dict:
    return tomllib.loads(owned.read_text(encoding="utf-8"))


def load_owned(owned: Path) -> dict[str, dict]:
    return load_toml(owned)["owner"]


def campaign_header(owned: Path) -> dict:
    """The `[campaign]` header: `base`, `roadmap` and `shared`."""
    return load_toml(owned).get("campaign", {})


def roadmap_leaves(roadmap: Path) -> list[str]:
    return sorted(p.stem for p in roadmap.rglob("*.md") if p.name != "README.md")


def tracked_files(repo: Path) -> list[str]:
    done = subprocess.run(["git", "ls-files"], cwd=repo, capture_output=True, text=True)
    return done.stdout.splitlines() if done.returncode == 0 else []


def check_ownership(owned: Path, roadmap: Path, repo: Path) -> list[str]:
    """Problems of the ownership map: a leaf without an entry, or two overlapping globs in a level."""
    entries = load_owned(owned)
    allowed = set(campaign_header(owned).get("shared", []))
    problems = [
        f"ownership: leaf {leaf} of {roadmap.name} has no entry in {owned.name}"
        for leaf in roadmap_leaves(roadmap)
        if entries.get(leaf, {}).get("kind") != "leaf"
    ]
    problems += [
        f"ownership: {name} lists `{glob}` as shared, which [campaign] shared does not allow"
        for name, entry in entries.items()
        for glob in entry.get("shared", [])
        if glob not in allowed
    ]
    files = tracked_files(repo)
    by_level: dict[int, list[tuple[str, str]]] = {}
    for name, entry in entries.items():
        for glob in entry["globs"]:
            by_level.setdefault(entry["level"], []).append((name, glob))
    for level, pairs in sorted(by_level.items()):
        for i, (name_a, glob_a) in enumerate(pairs):
            for name_b, glob_b in pairs[i + 1:]:
                if name_a == name_b:
                    continue
                common = overlap(glob_a, glob_b, files)
                if common:
                    problems.append(
                        f"ownership: level {level}: {name_a} `{glob_a}` and {name_b} `{glob_b}` "
                        f"both match {common}"
                    )
    return problems


# --- the diff -----------------------------------------------------------------------------------

def git(repo: Path, *args: str) -> str:
    done = subprocess.run(["git", *args], cwd=repo, capture_output=True, text=True)
    if done.returncode != 0:
        raise SystemExit(f"hygiene: `git {' '.join(args)}` failed: {done.stderr.strip()}")
    return done.stdout


class Diff:
    """What a branch changed against its merge base with `base`: committed, staged or untracked."""

    def __init__(self, repo: Path, base: str):
        merge_base = git(repo, "merge-base", base, "HEAD").strip()
        self.status: dict[str, str] = {}
        for line in git(repo, "diff", "--name-status", "--no-renames", merge_base).splitlines():
            code, path = line.split("\t", 1)
            self.status[path] = code[0]
        untracked = git(repo, "ls-files", "--others", "--exclude-standard").splitlines()
        for path in untracked:
            self.status[path] = "A"
        self.added_lines: dict[str, list[str]] = {}
        current = None
        for line in git(repo, "diff", "-U0", "--no-renames", merge_base).splitlines():
            if line.startswith("+++ b/"):
                current = line[6:]
                self.added_lines.setdefault(current, [])
            elif line.startswith("+") and not line.startswith("+++") and current:
                self.added_lines[current].append(line[1:])
        for path in untracked:
            try:
                self.added_lines[path] = (repo / path).read_text(encoding="utf-8").splitlines()
            except (UnicodeDecodeError, OSError):
                self.added_lines[path] = []

    def added_files(self) -> list[str]:
        return [p for p, code in self.status.items() if code == "A"]

    def existing_python(self, repo: Path) -> list[str]:
        return [p for p, code in self.status.items() if p.endswith(".py") and code != "D" and (repo / p).is_file()]


# --- the checks ---------------------------------------------------------------------------------

def run(repo: Path, *cmd: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(cmd, cwd=repo, capture_output=True, text=True)


def check_leaf(name: str, owned: Path, repo: Path, base: str, skip: set[str]) -> list[str]:
    """Failures of `name`'s diff, each starting with the check that failed."""
    diff = Diff(repo, base)
    failures: list[str] = []

    if "ownership" not in skip:
        entry = load_owned(owned).get(name)
        if entry is None:
            return [f"ownership: {name} has no entry in {owned.name}"]
        failures += [
            f"ownership: {path} is outside the globs of {name}"
            for path in sorted(diff.status)
            if not any(matches(glob, path) for glob in entry["globs"] + entry.get("shared", []))
        ]
    if "dependencies" not in skip:
        failures += [
            f"dependencies: {path} changed; a new dependency goes through the coordinator"
            for path in sorted(diff.status)
            if path.rsplit("/", 1)[-1] in ("Cargo.lock", "Cargo.toml") and not path.startswith("probes/")
        ]
    if "clippy" not in skip:
        for extra in ([], ["--features", "rdm-bench/profile"]):
            done = run(repo, "cargo", "clippy", "--workspace", "--all-targets", "--locked", *extra, "--", "-D", "warnings")
            if done.returncode != 0:
                failures.append(f"clippy: `{' '.join(extra) or 'default features'}` failed:\n{done.stderr.strip()}")
    if "markers" not in skip:
        for path, lines in sorted(diff.added_lines.items()):
            if Path(path).suffix not in SOURCE_SUFFIXES:
                continue
            for number, text in enumerate(lines, 1):
                hit = next((m for m in MARKERS if re.search(m, text)), None)
                if hit:
                    failures.append(f"markers: {path}: added line {number} matches {hit}: {text.strip()}")
    if "python" not in skip:
        python = diff.existing_python(repo)
        if python:
            done = run(repo, "uvx", "ruff", "check", "--select", "F", "--isolated", "--no-cache", *python)
            if done.returncode != 0:
                failures.append(f"python: ruff F failed:\n{(done.stdout + done.stderr).strip()}")
    if "filenames" not in skip:
        for path in diff.added_files():
            if path.startswith("__reports__/"):
                continue
            base_name = path.rsplit("/", 1)[-1]
            if any(fnmatch.fnmatchcase(base_name, pattern) for pattern in SCRATCH_NAMES):
                failures.append(f"filenames: {path} is named like an attempt or scratch")
    if "analysis" not in skip and (repo / ANALYSIS).is_dir() and any(touches_analysis(p) for p in diff.status):
        done = subprocess.run(["uv", "run", "pytest", "-q"], cwd=repo / ANALYSIS, capture_output=True, text=True)
        if done.returncode != 0:
            failures.append(f"analysis: pytest in {ANALYSIS} failed:\n{done.stdout.strip()[-4000:]}")
        for test in sorted((repo / STUDY).glob("test_*.py")):
            rel = str(test.relative_to(repo))
            # A file with an inline script header runs itself; the others are pytest modules.
            script = "# /// script" in test.read_text(encoding="utf-8")
            done = run(repo, "uv", "run", rel) if script else run(repo, "uv", "run", "--with", "pytest", "pytest", "-q", rel)
            if done.returncode != 0:
                failures.append(f"analysis: {rel} failed:\n{(done.stdout + done.stderr).strip()[-4000:]}")
    return failures


ANALYSIS = "crates/rdm-bench/analysis"
STUDY = "crates/rdm-bench/study"


def touches_analysis(path: str) -> bool:
    """Whether a changed path can change what the analysis suite or the study's tests see."""
    if path.startswith(ANALYSIS + "/"):
        return True
    if not path.startswith(STUDY + "/") or path.startswith(STUDY + "/data/"):
        return False
    return Path(path).suffix in (".py", ".csv", ".json", ".toml")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("leaf", nargs="?", help="a leaf or session group of owned_paths.toml")
    parser.add_argument("--check-ownership", action="store_true")
    parser.add_argument("--base", help="branch the leaf was cut from (default: [campaign] base)")
    parser.add_argument("--repo", type=Path, help="the checkout to check (default: the one the current directory is in)")
    parser.add_argument("--owned", type=Path, help="default: <repo>/crates/rdm-bench/study/owned_paths.toml")
    parser.add_argument("--roadmap", type=Path, help="default: <repo>/[campaign] roadmap")
    parser.add_argument("--skip", default="", help=f"comma-separated checks to skip, from: {', '.join(CHECKS)}")
    args = parser.parse_args(argv)
    # The checkout under check is the caller's, not the one this script was read from: run from a leaf's
    # worktree with another worktree's copy of the script, it would otherwise check that other tree.
    if args.repo is None:
        here = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True)
        args.repo = Path(here.stdout.strip()) if here.returncode == 0 else REPO
    if args.owned is None:
        args.owned = args.repo / HERE.relative_to(REPO) / "owned_paths.toml"
    skip = {s for s in args.skip.split(",") if s}
    if skip - set(CHECKS):
        parser.error(f"unknown check in --skip: {sorted(skip - set(CHECKS))}")
    if args.check_ownership == bool(args.leaf):
        parser.error("give either a leaf or --check-ownership")
    header = campaign_header(args.owned)
    if args.check_ownership:
        roadmap = args.roadmap or (args.repo / header["roadmap"] if "roadmap" in header else None)
        if roadmap is None:
            parser.error(f"give --roadmap, or a [campaign] roadmap in {args.owned.name}")
        failures = check_ownership(args.owned, roadmap, args.repo)
    else:
        base = args.base or header.get("base")
        if base is None:
            parser.error(f"give --base, or a [campaign] base in {args.owned.name}")
        failures = check_leaf(args.leaf, args.owned, args.repo, base, skip)
    for failure in failures:
        sys.stderr.write(f"HYGIENE FAIL {failure}\n")
    if not failures:
        sys.stdout.write("hygiene ok\n")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
