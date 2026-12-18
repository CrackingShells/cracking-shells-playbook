#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Guard for hygiene.py: a clean diff passes, and every mutant turns the check it targets red.

    uv run crates/rdm-bench/study/test_hygiene.py

Each case builds a throwaway git repository (a one-crate cargo workspace with the leaf `demo`),
runs hygiene.py on it, and asserts the exit code and the check named in the failure. Exit code
only; the table printed is for the reader. Everything it creates is deleted when it ends.
"""

import os
import subprocess
import sys
import tempfile
from pathlib import Path

HYGIENE = Path(__file__).resolve().parent / "hygiene.py"
BASE = "feat/rdm-read-path"

OWNED = f"""\
[campaign]
base = "{BASE}"
roadmap = "roadmap"
shared = ["x/shared.rs"]

[owner.demo]
kind = "leaf"
level = 1
globs = ["crates/rdm-bench/src/**", "crates/rdm-bench/study/*.py"]
"""
WORKSPACE = '[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n'
CRATE = '[package]\nname = "rdm-bench"\nversion = "0.1.0"\nedition = "2024"\n\n[features]\nprofile = []\n'
# The stubs of a scaffold predate every leaf: only added lines may trip the markers.
LIB = "pub fn used() -> u32 {\n    1\n}\n\npub fn stub() {\n    unimplemented!()\n}\n"


def sh(cwd: Path, *cmd: str, env: dict | None = None) -> subprocess.CompletedProcess[str]:
    done = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, env=env)
    if done.returncode != 0 and cmd[0] != sys.executable:
        raise SystemExit(f"setup failed: {' '.join(cmd)}\n{done.stdout}{done.stderr}")
    return done


def write(root: Path, rel: str, text: str) -> None:
    path = root / rel
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def build_base(root: Path, env: dict) -> Path:
    base = root / "base"
    base.mkdir()
    sh(base, "git", "init", "-q", "-b", BASE)
    sh(base, "git", "config", "user.email", "t@example.org")
    sh(base, "git", "config", "user.name", "t")
    write(base, "Cargo.toml", WORKSPACE)
    write(base, "crates/rdm-bench/Cargo.toml", CRATE)
    write(base, "crates/rdm-bench/src/lib.rs", LIB)
    write(base, ".gitignore", "target/\n")
    sh(base, "cargo", "generate-lockfile", "--offline", env=env)
    sh(base, "git", "add", "-A")
    sh(base, "git", "commit", "-q", "-m", "base")
    write(root, "owned_paths.toml", OWNED)
    return base


def case_repo(root: Path, base: Path, name: str) -> Path:
    repo = root / name
    sh(root, "git", "clone", "-q", str(base), str(repo))
    sh(repo, "git", "config", "user.email", "t@example.org")
    sh(repo, "git", "config", "user.name", "t")
    sh(repo, "git", "checkout", "-q", "-b", "task/demo")
    return repo


def hygiene(repo: Path, owned: Path, env: dict, *base: str) -> subprocess.CompletedProcess[str]:
    """`base` is `("--base", BASE)` by default; empty, hygiene.py reads it from the header."""
    return sh(repo, sys.executable, str(HYGIENE), "demo", "--repo", str(repo), "--owned", str(owned), *(base or ("--base", BASE)), env=env)


def clean(repo: Path) -> None:
    write(repo, "crates/rdm-bench/src/extra.rs", "pub fn extra() -> u32 {\n    2\n}\n")
    lib = repo / "crates/rdm-bench/src/lib.rs"
    lib.write_text("pub mod extra;\n" + lib.read_text(encoding="utf-8"), encoding="utf-8")
    write(repo, "crates/rdm-bench/study/ok.py", "print('ok')\n")


def append(rel: str, text: str):
    def mutate(repo: Path) -> None:
        clean(repo)
        with open(repo / rel, "a", encoding="utf-8") as fh:
            fh.write(text)
    return mutate


def add(rel: str, text: str):
    def mutate(repo: Path) -> None:
        clean(repo)
        write(repo, rel, text)
    return mutate


# (name, mutation of a clean diff, the check that must name the failure, or None when it must pass)
CASES = [
    ("clean diff", clean, None),
    ("mutant: an unused function", append("crates/rdm-bench/src/lib.rs", "\nfn unused() {}\n"), "clippy"),
    ("mutant: a file outside the leaf's globs", add("docs/notes.txt", "x\n"), "ownership"),
    ("mutant: an added dependency", append("crates/rdm-bench/Cargo.toml", "\n[dependencies]\n"), "dependencies"),
    ("mutant: a stray scratch.py", add("crates/rdm-bench/study/scratch.py", "print('x')\n"), "filenames"),
    ("extra: an added todo!", append("crates/rdm-bench/src/lib.rs", "\npub fn later() {\n    todo!()\n}\n"), "markers"),
    ("extra: an added allow(dead_code)", append("crates/rdm-bench/src/lib.rs", "\n#[allow(dead_code)]\nfn quiet() {}\n"), "markers"),
    ("extra: allow(dead_code) inside cfg_attr", append("crates/rdm-bench/src/lib.rs", "\n#[cfg_attr(not(feature = \"profile\"), allow(dead_code))]\nfn quiet() {}\n"), "markers"),
    ("extra: an unused import in a changed .py", add("crates/rdm-bench/study/imp.py", "import os\n"), "python"),
]

OWNERSHIP_ROADMAP = ["a", "b"]
OWNERSHIP_CASES = [
    ("ownership: disjoint globs, every leaf present", {"a": (1, ["x/**"]), "b": (1, ["y/**"])}, ["a", "b"], False),
    ("ownership: overlapping globs in one level", {"a": (1, ["x/**"]), "b": (1, ["x/y.rs"])}, ["a", "b"], True),
    ("ownership: overlapping wildcards in one level", {"a": (1, ["x/*.py"]), "b": (1, ["x/t*.py"])}, ["a", "b"], True),
    ("ownership: the same glob in two levels", {"a": (1, ["x/**"]), "b": (2, ["x/**"])}, ["a", "b"], False),
    ("ownership: a leaf without an entry", {"a": (1, ["x/**"])}, ["a", "b"], True),
]


def ownership_case(root: Path, name: str, owners: dict, leaves: list[str]) -> subprocess.CompletedProcess[str]:
    case = root / ("own-" + str(abs(hash(name))))
    (case / "roadmap" / "sub").mkdir(parents=True)
    for leaf in leaves:
        write(case, f"roadmap/sub/{leaf}.md", "# leaf\n")
    write(case, "roadmap/README.md", "# not a leaf\n")
    toml = "".join(
        f'[owner.{n}]\nkind = "leaf"\nlevel = {lvl}\nglobs = {globs!r}\n'.replace("'", '"')
        for n, (lvl, globs) in owners.items()
    )
    write(case, "owned.toml", toml)
    return sh(case, sys.executable, str(HYGIENE), "--check-ownership", "--repo", str(case), "--owned",
              str(case / "owned.toml"), "--roadmap", str(case / "roadmap"))


def header_cases(root: Path, base: Path, owned: Path, env: dict) -> list[str]:
    """The campaign header serves the base and the roadmap, and a flag overrides it."""
    problems = []
    repo = case_repo(root, base, "case-header")
    clean(repo)
    runs = [
        ("base from the header", hygiene(repo, owned, env, "--skip", "clippy"), 0),
        ("--base overrides the header", hygiene(repo, owned, env, "--base", "no-such-branch"), 1),
        # Run from a leaf's checkout with another checkout's copy of the script, it checks the leaf.
        ("--repo defaults to the caller's checkout",
         sh(repo, sys.executable, str(HYGIENE), "demo", "--owned", str(owned), "--skip", "clippy,python,analysis", env=env), 0),
    ]
    case = root / "own-header"
    (case / "roadmap").mkdir(parents=True)
    write(case, "roadmap/a.md", "# leaf\n")
    write(case, "owned.toml", OWNED.replace("[owner.demo]", "[owner.a]"))
    ownership = sh(case, sys.executable, str(HYGIENE), "--check-ownership", "--repo", str(case), "--owned", str(case / "owned.toml"))
    runs.append(("roadmap from the header", ownership, 0))
    write(case, "other/b.md", "# a leaf the map does not know\n")
    mismatch = sh(case, sys.executable, str(HYGIENE), "--check-ownership", "--repo", str(case), "--owned", str(case / "owned.toml"), "--roadmap", str(case / "other"))
    runs.append(("--roadmap overrides the header", mismatch, 1))
    for file, want, label in [("x/shared.rs", 0, "a shared file the header allows"), ("x/other.rs", 1, "a shared file the header does not allow")]:
        write(case, "owned.toml", OWNED.replace("[owner.demo]", "[owner.a]").replace('globs = [', f'shared = ["{file}"]\nglobs = [', 1))
        done = sh(case, sys.executable, str(HYGIENE), "--check-ownership", "--repo", str(case), "--owned", str(case / "owned.toml"))
        runs.append((label, done, want))
    for name, done, want in runs:
        ok = done.returncode == want
        print(f"{'ok  ' if ok else 'FAIL'} {name} (exit {done.returncode})")
        if not ok:
            problems.append(f"{name}: exit {done.returncode}\n{done.stdout}{done.stderr}")
    return problems


def main() -> int:
    problems = []
    with tempfile.TemporaryDirectory(prefix="hygiene-test-") as tmp:
        root = Path(tmp)
        env = {**os.environ, "CARGO_TARGET_DIR": str(root / "target")}
        for name, owners, leaves, must_fail in OWNERSHIP_CASES:
            done = ownership_case(root, name, owners, leaves)
            ok = (done.returncode != 0) == must_fail and (not must_fail or "ownership" in done.stderr)
            print(f"{'ok  ' if ok else 'FAIL'} {name} (exit {done.returncode})")
            if not ok:
                problems.append(f"{name}: exit {done.returncode}\n{done.stdout}{done.stderr}")
        base = build_base(root, env)
        owned = root / "owned_paths.toml"
        for name, mutate, target in CASES:
            repo = case_repo(root, base, "case-" + str(abs(hash(name))))
            mutate(repo)
            done = hygiene(repo, owned, env)
            if target is None:
                ok = done.returncode == 0
            else:
                ok = done.returncode == 1 and f"HYGIENE FAIL {target}:" in done.stderr
            print(f"{'ok  ' if ok else 'FAIL'} {name} (exit {done.returncode}, expected {target or 'pass'})")
            if not ok:
                problems.append(f"{name}: exit {done.returncode}\n{done.stdout}{done.stderr}")
        problems += header_cases(root, base, owned, env)
    for problem in problems:
        sys.stderr.write(problem + "\n")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
