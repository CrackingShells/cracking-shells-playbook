#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""P5: does any real actor rewrite an amendment or comment file under the same name?

Builds a campaign with `rdm-bench generate` (the store writes it), commits it to a temporary
repository, and for each actor creates the situation it acts on, hashes every file under
`_amendments/` and `_comments/` before and after, and prints the table as Markdown.

    probe.py [--bench PATH] [--work DIR] [--nodes N] [--history H] [--only ACTOR]... [--keep]

Probe code: no assertions, not in any suite, deleted once the answer is recorded.
Git runs with the user's and the system's configuration ignored, so a global `core.autocrlf`,
filter or rerere setting cannot leak in; the actors that need such a setting set it themselves.
"""

import argparse
import hashlib
import json
import os
import random
import shutil
import subprocess
import sys
from pathlib import Path

RECORD_DIRS = ("_amendments", "_comments")
CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"
ENV = {
    **os.environ,
    "GIT_CONFIG_GLOBAL": os.devnull,
    "GIT_CONFIG_NOSYSTEM": "1",
    "GIT_AUTHOR_NAME": "p5",
    "GIT_AUTHOR_EMAIL": "p5@example.invalid",
    "GIT_COMMITTER_NAME": "p5",
    "GIT_COMMITTER_EMAIL": "p5@example.invalid",
    "GIT_EDITOR": "true",
    "GIT_MERGE_AUTOEDIT": "no",
}


def git(repo, *args, check=True):
    """Runs git in `repo`, returning stdout; a non-zero exit raises unless `check` is off."""
    p = subprocess.run(["git", "-C", str(repo), *args], env=ENV, capture_output=True, text=True)
    if check and p.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)}: {p.stderr.strip()}")
    return p.stdout


def hash_records(repo):
    """Maps every record path (`_amendments/X.json`, `_comments/X.json`) to its SHA-256."""
    out = {}
    for d in RECORD_DIRS:
        for f in sorted((Path(repo) / d).glob("*.json")):
            out[f"{d}/{f.name}"] = hashlib.sha256(f.read_bytes()).hexdigest()
    return out


def manifest(hashes, names):
    """One SHA-256 over the sorted `name hash` lines of `names`."""
    body = "".join(f"{n} {hashes[n]}\n" for n in sorted(names))
    return hashlib.sha256(body.encode()).hexdigest()[:16]


def build_campaign(work, bench, nodes, history):
    """Generates a campaign through the store and commits it as `main` of a base repository."""
    camp = work / "campaign"
    env = {**os.environ, "RDM_BENCH_HOME": str(work / "home")}
    subprocess.run(
        [str(bench), "generate", "--nodes", str(nodes), "--history", str(history), "--dest", str(camp)],
        env=env, check=True, capture_output=True,
    )
    base = work / "base"
    shutil.copytree(camp, base)
    git(base, "init", "-q", "-b", "main")
    git(base, "add", "-A")
    git(base, "commit", "-q", "-m", "campaign")
    return base


def node_files(repo):
    return sorted((Path(repo) / "nodes").glob("n_*.json"))


def ulid(rng):
    return "01" + "".join(rng.choice(CROCKFORD) for _ in range(24))


def append_records(repo, tag, node_idx, rng, name=None):
    """What the store does for one amend plus one comment on a node: two new files, node rewritten."""
    nf = node_files(repo)[node_idx]
    node = json.loads(nf.read_text())
    aid, cid = name or ulid(rng), ulid(rng)
    old, new = node["goal"], f"{node['goal']} [{tag}]"
    node["goal"] = new
    nf.write_text(json.dumps(node, indent=2) + "\n")
    amend = {"schema_version": "0.1.0", "id": aid, "ts": "2026-12-04T09:00:00Z",
             "actor": {"kind": "agent", "name": tag}, "description": f"amend {tag}", "op_id": f"{tag}-a",
             "changes": [{"node_id": node["id"], "op": "set", "field": "/goal", "old": old, "new": new}]}
    comment = {"schema_version": "0.1.0", "id": cid, "node_id": node["id"], "ts": "2026-12-04T09:00:01Z",
               "actor": {"kind": "agent", "name": tag}, "text": [f"note {tag}"], "op_id": f"{tag}-c"}
    (Path(repo) / "_amendments" / f"{aid}.json").write_text(json.dumps(amend, indent=2) + "\n")
    (Path(repo) / "_comments" / f"{cid}.json").write_text(json.dumps(comment, indent=2) + "\n")
    return aid


def commit_all(repo, msg):
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", msg)


def two_branches(repo, rng, same_node=False, collide=False):
    """`main` and `side` both append; they touch different nodes unless `same_node`."""
    git(repo, "checkout", "-q", "-b", "side")
    shared = ulid(rng) if collide else None
    append_records(repo, "side", 0 if same_node else 1, rng, name=shared)
    if collide:  # the same name, different bytes
        p = Path(repo) / "_amendments" / f"{shared}.json"
        p.write_text(p.read_text().replace("amend side", "amend side (collision)"))
    commit_all(repo, "side appends")
    git(repo, "checkout", "-q", "main")
    append_records(repo, "main", 0 if same_node else 2, rng, name=shared)
    commit_all(repo, "main appends")


# Each actor is (name, condition, setup) and setup(repo, rng) returns the action to run.

def a_merge(repo, rng):
    two_branches(repo, rng)
    return lambda: git(repo, "merge", "--no-edit", "side")


def a_rebase(repo, rng):
    two_branches(repo, rng)
    git(repo, "checkout", "-q", "side")
    return lambda: git(repo, "rebase", "main")


def a_cherry_pick(repo, rng):
    two_branches(repo, rng)
    tip = git(repo, "rev-parse", "side").strip()
    return lambda: git(repo, "cherry-pick", tip)


def a_checkout(repo, rng):
    two_branches(repo, rng)
    git(repo, "checkout", "-q", "side")
    return lambda: (git(repo, "checkout", "-q", "main"), git(repo, "checkout", "-q", "HEAD~1"),
                    git(repo, "checkout", "-q", "side"))


def a_stash(repo, rng):
    append_records(repo, "dirty", 3, rng)  # untracked records and a modified node
    return lambda: (git(repo, "stash", "push", "-u", "-m", "p5-own"), git(repo, "stash", "pop"))


def an_amend_record(repo):
    """The first amendment whose description is `amend` (a create's differs)."""
    return next(f for f in sorted((Path(repo) / "_amendments").glob("*.json")) if '"amend"' in f.read_text())


def a_stash_edited(repo, rng):
    first = an_amend_record(repo)
    first.write_text(first.read_text().replace('"amend"', '"amend!"'))  # a tracked record, hand edited
    return lambda: (git(repo, "stash", "push", "-m", "p5-own"), git(repo, "stash", "pop"))


def resolve_node(repo):
    """What a person does with a node conflict: keep one side's text, mark the file resolved."""
    git(repo, "checkout", "--ours", "--", "nodes")
    git(repo, "add", "nodes")
    git(repo, "commit", "-q", "--no-edit")


def a_conflict_node(repo, rng):
    two_branches(repo, rng, same_node=True)

    def act():
        git(repo, "merge", "--no-edit", "side", check=False)
        resolve_node(repo)
    return act


def a_conflict_record(repo, rng):
    two_branches(repo, rng, collide=True)

    def act():
        git(repo, "merge", "--no-edit", "side", check=False)
        git(repo, "checkout", "--theirs", "--", "_amendments")
        git(repo, "checkout", "--ours", "--", "nodes")
        git(repo, "add", "-A")
        git(repo, "commit", "-q", "--no-edit")
    return act


def a_hand_edit(repo, rng):
    target = an_amend_record(repo)
    return lambda: target.write_text(target.read_text().replace('"amend"', '"fixed"'))


ACTORS = [
    ("merge", "two branches append to different nodes; `git merge side`", a_merge),
    ("rebase", "same branches; `git rebase main` on side", a_rebase),
    ("cherry-pick", "same branches; `git cherry-pick` of side's commit onto main", a_cherry_pick),
    ("checkout", "main, then a detached `HEAD~1`, then back to side", a_checkout),
    ("stash push/pop", "dirty tree (untracked records, edited node); `stash push -u` then `pop`", a_stash),
    ("stash push/pop, edited record", "tracked record hand edited; `stash push` then `pop`", a_stash_edited),
    ("conflict resolution, node", "both branches amend the same node; person keeps `--ours` for the node file", a_conflict_node),
    ("conflict resolution, same record name", "both branches add a record under one name, different bytes; person takes `--theirs`", a_conflict_record),
    ("hand edit (positive control)", "one amendment edited in place with a text editor's effect", a_hand_edit),
]


def run_actor(name, condition, setup, base, work, seed):
    """Clones the base repository, builds the situation, hashes records before and after the act."""
    repo = work / f"actor-{abs(hash(name)) % 10**8}"
    git(work, "clone", "-q", str(base), str(repo))
    rng = random.Random(f"{seed}/{name}")
    act = setup(repo, rng)
    before = hash_records(repo)
    act()
    after = hash_records(repo)
    common = before.keys() & after.keys()
    rewritten = sorted(n for n in common if before[n] != after[n])
    row = {
        "actor": name, "condition": condition, "n_before": len(before), "n_after": len(after),
        "rewritten": len(rewritten), "removed": len(before.keys() - after.keys()),
        "added": len(after.keys() - before.keys()),
        "before": manifest(before, common), "after": manifest(after, common),
        "files": [(n, before[n], after[n]) for n in rewritten],
    }
    shutil.rmtree(repo)
    return row


def render(rows):
    head = "| Actor | Condition | Records before | Records after | Rewritten | Removed | Added | SHA-256 before | SHA-256 after |"
    lines = [head, "|:--|:--|--:|--:|--:|--:|--:|:--|:--|"]
    for r in rows:
        lines.append(f"| {r['actor']} | {r['condition']} | {r['n_before']} | {r['n_after']} | {r['rewritten']} | "
                     f"{r['removed']} | {r['added']} | `{r['before']}` | `{r['after']}` |")
    files = [(r["actor"], *f) for r in rows for f in r["files"]]
    lines += ["", "Rewritten files, in full:", "",
              "| Actor | File | SHA-256 before | SHA-256 after |", "|:--|:--|:--|:--|"]
    lines += [f"| {a} | {n} | `{b}` | `{c}` |" for a, n, b, c in files] or ["| none | none | none | none |"]
    return "\n".join(lines)


def main():
    here = Path(__file__).resolve().parents[2]
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--bench", type=Path, default=here / "target/debug/rdm-bench", help="the rdm-bench binary")
    ap.add_argument("--work", type=Path, required=False, help="a fresh directory outside the repository")
    ap.add_argument("--nodes", type=int, default=160)
    ap.add_argument("--history", type=int, default=10)
    ap.add_argument("--seed", default="p5")
    ap.add_argument("--only", action="append", default=[], help="run only the actors whose name contains this")
    ap.add_argument("--keep", action="store_true", help="leave the work directory")
    args = ap.parse_args()
    if args.work is None:
        sys.exit("--work DIR is required (a fresh directory in the scratchpad)")
    work = args.work
    if work.exists() and any(work.iterdir()):
        sys.exit(f"{work} is not empty")
    work.mkdir(parents=True, exist_ok=True)
    try:
        base = build_campaign(work, args.bench, args.nodes, args.history)
        rows = [run_actor(n, c, s, base, work, args.seed) for n, c, s in ACTORS
                if not args.only or any(o in n for o in args.only)]
        print(f"git: {git(work, '--version').strip()}; records: {len(hash_records(base))}\n")
        print(render(rows))
    finally:
        if not args.keep:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
