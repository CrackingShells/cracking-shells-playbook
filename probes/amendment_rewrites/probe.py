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
    return snapshot(repo)[0]


def snapshot(repo):
    """The records of the working tree: (SHA-256 by path, inode by path)."""
    hashes, inodes = {}, {}
    for d in RECORD_DIRS:
        for f in sorted((Path(repo) / d).glob("*.json")):
            hashes[f"{d}/{f.name}"] = hashlib.sha256(f.read_bytes()).hexdigest()
            inodes[f"{d}/{f.name}"] = f.stat().st_ino
    return hashes, inodes


def head_records(repo):
    """The records as HEAD holds them: SHA-256 of each blob listed by `git ls-tree -r HEAD`."""
    listing = git(repo, "ls-tree", "-r", "HEAD", "--", *RECORD_DIRS).splitlines()
    names = {l.split("\t", 1)[1]: l.split()[2] for l in listing}
    proc = subprocess.run(["git", "-C", str(repo), "cat-file", "--batch"], env=ENV, check=True,
                          input="".join(f"{o}\n" for o in names.values()).encode(), capture_output=True)
    data, pos, by_oid = proc.stdout, 0, {}
    for oid in names.values():
        nl = data.index(b"\n", pos)
        size = int(data[pos:nl].split()[2])
        by_oid[oid] = hashlib.sha256(data[nl + 1 : nl + 1 + size]).hexdigest()
        pos = nl + 1 + size + 1
    return {n: by_oid[o] for n, o in names.items()}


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

# Each actor is (name, condition, setup); setup(repo, rng) builds the situation and returns the act.
WORK = Path(".")  # set by main: where the helper scripts and patches live (outside every repository)


def all_json(repo):
    return sorted(p for d in (*RECORD_DIRS, "nodes") for p in (Path(repo) / d).glob("*.json"))


def an_amend_record(repo):
    """The first amendment whose description is `amend` (a create's differs)."""
    return next(f for f in sorted((Path(repo) / "_amendments").glob("*.json")) if '"amend"' in f.read_text())


def edit_record(repo):
    """The hand edit: one amendment's description changed in place, same length."""
    t = an_amend_record(repo)
    t.write_text(t.read_text().replace('"amend"', '"fixed"'))
    return t


def fix_branch(repo):
    """A branch `fix` holding one committed hand edit; leaves `main` checked out."""
    git(repo, "checkout", "-q", "-b", "fix")
    edit_record(repo)
    commit_all(repo, "hand fix")
    git(repo, "checkout", "-q", "main")


def conflict_setup(repo, rng, rerere=False):
    if rerere:
        git(repo, "config", "rerere.enabled", "true")
    two_branches(repo, rng, collide=True)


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


def a_stash_edited(repo, rng):
    edit_record(repo)  # a tracked record, hand edited
    return lambda: (git(repo, "stash", "push", "-m", "p5-own"), git(repo, "stash", "pop"))


def a_conflict_node(repo, rng):
    two_branches(repo, rng, same_node=True)

    def act():
        git(repo, "merge", "--no-edit", "side", check=False)
        git(repo, "checkout", "--ours", "--", "nodes")  # a person keeps one side of the node file
        git(repo, "add", "nodes")
        git(repo, "commit", "-q", "--no-edit")
    return act


def take_theirs_records(repo):
    git(repo, "checkout", "--theirs", "--", "_amendments")
    git(repo, "checkout", "--ours", "--", "nodes")
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "--no-edit")


def a_conflict_record(repo, rng):
    conflict_setup(repo, rng)

    def act():
        git(repo, "merge", "--no-edit", "side", check=False)
        take_theirs_records(repo)
    return act


def a_hand_edit(repo, rng):
    return lambda: edit_record(repo)


# --- autocrlf (the Windows Git default), attributes and filters ---

def a_autocrlf_checkout(repo, rng):
    two_branches(repo, rng)
    git(repo, "checkout", "-q", "side")
    git(repo, "config", "core.autocrlf", "true")
    return lambda: (git(repo, "checkout", "-q", "main"), git(repo, "checkout", "-q", "side"))


def a_autocrlf_stash(repo, rng):
    append_records(repo, "dirty", 3, rng)
    git(repo, "config", "core.autocrlf", "true")
    return lambda: (git(repo, "stash", "push", "-u", "-m", "p5-own"), git(repo, "stash", "pop"))


def renormalize_recipe(repo):
    git(repo, "rm", "--cached", "-r", "-q", ".")
    git(repo, "reset", "-q", "--hard")


def a_autocrlf_recipe(repo, rng):
    git(repo, "config", "core.autocrlf", "true")
    return lambda: renormalize_recipe(repo)


def a_crlf_renormalize(repo, rng):
    for f in all_json(repo):  # committed CRLF records, as a Windows checkout would have left them
        f.write_bytes(f.read_bytes().replace(b"\n", b"\r\n"))
    commit_all(repo, "crlf records")
    git(repo, "config", "core.autocrlf", "input")
    return lambda: (git(repo, "add", "--renormalize", "."), git(repo, "commit", "-q", "-m", "renormalize"))


FILTER = '''import json, sys
mode, doc = sys.argv[1], json.load(sys.stdin)
if mode == "mark":
    doc["smudged"] = True
elif mode == "unmark":
    doc.pop("smudged", None)
sys.stdout.write(json.dumps(doc, indent=4 if mode == "4" else 2, ensure_ascii=False) + "\\n")
'''


def install_filter(repo, smudge, clean):
    script = WORK / "pretty.py"
    script.write_text(FILTER)
    git(repo, "config", "filter.pretty.clean", f"{sys.executable} {script} {clean}")
    git(repo, "config", "filter.pretty.smudge", f"{sys.executable} {script} {smudge}")
    (Path(repo) / ".gitattributes").write_text("*.json filter=pretty\n")
    commit_all(repo, "attributes")


def a_filter_checkout(repo, rng):
    install_filter(repo, "4", "2")

    def act():
        shutil.rmtree(Path(repo) / "_amendments")
        git(repo, "checkout", "--", "_amendments")
    return act


def a_filter_recipe(repo, rng):
    install_filter(repo, "4", "2")
    return lambda: renormalize_recipe(repo)


def a_filter_values(repo, rng):
    install_filter(repo, "mark", "unmark")  # a smudge that adds a field: the decoded value changes
    return lambda: renormalize_recipe(repo)


# --- committed or hand edits carried, reverted, discarded ---

def a_edit_checkout(repo, rng):
    fix_branch(repo)
    return lambda: git(repo, "checkout", "-q", "fix")


def a_edit_merge(repo, rng):
    fix_branch(repo)
    append_records(repo, "main", 5, rng)
    commit_all(repo, "main appends")
    return lambda: git(repo, "merge", "--no-edit", "fix")


def a_edit_am(repo, rng):
    fix_branch(repo)
    patch = WORK / "fix.patch"
    patch.write_text(git(repo, "format-patch", "-1", "fix", "--stdout"))
    return lambda: git(repo, "am", str(patch))


def a_edit_revert(repo, rng):
    fix_branch(repo)
    git(repo, "checkout", "-q", "fix")
    return lambda: git(repo, "revert", "--no-edit", "HEAD")


def a_edit_reset_past(repo, rng):
    fix_branch(repo)
    git(repo, "checkout", "-q", "fix")
    return lambda: git(repo, "reset", "-q", "--hard", "HEAD~1")


def discard(*args):
    def setup(repo, rng):
        edit_record(repo)  # uncommitted
        return lambda: git(repo, *args)
    return setup


def a_merge_x(side):
    def setup(repo, rng):
        conflict_setup(repo, rng)
        return lambda: git(repo, "merge", "--no-edit", "-X", side, "side")
    return setup


def a_rerere(repo, rng):
    conflict_setup(repo, rng, rerere=True)
    git(repo, "merge", "--no-edit", "side", check=False)
    take_theirs_records(repo)  # rerere records this resolution
    git(repo, "reset", "-q", "--hard", "HEAD^")
    return lambda: git(repo, "merge", "--no-edit", "side", check=False)


# --- the cases that should leave bytes alone ---

def set_then(config, *args):
    def setup(repo, rng):
        git(repo, "config", *config)  # set after an LF checkout: stat-clean files are skipped
        return lambda: git(repo, *args)
    return setup


def a_eol_attr(repo, rng):
    (Path(repo) / ".gitattributes").write_text("*.json eol=crlf\n")
    commit_all(repo, "eol attribute")
    return lambda: git(repo, "reset", "-q", "--hard")


def a_text_auto(repo, rng):
    (Path(repo) / ".gitattributes").write_text("* text=auto\n")
    commit_all(repo, "text auto")
    return lambda: (git(repo, "add", "--renormalize", "."), git(repo, "status", "--short"))


def a_revert_twice(repo, rng):
    append_records(repo, "main", 4, rng)
    commit_all(repo, "append")
    return lambda: (git(repo, "revert", "--no-edit", "HEAD"), git(repo, "revert", "--no-edit", "HEAD"))


def a_apply_3way(repo, rng):
    two_branches(repo, rng)
    patch = WORK / "side.patch"
    patch.write_text(git(repo, "format-patch", "-1", "side", "--stdout"))
    return lambda: git(repo, "apply", "--3way", str(patch))


def a_sparse(repo, rng):
    return lambda: (git(repo, "sparse-checkout", "set", "nodes"), git(repo, "sparse-checkout", "disable"))


def a_jq(repo, rng):
    def act():
        for f in all_json(repo):
            tmp = f.with_name(f.name + ".tmp")
            tmp.write_bytes(subprocess.run(["jq", "."], input=f.read_bytes(), capture_output=True, check=True).stdout)
            tmp.replace(f)
    return act


def a_gc(repo, rng):
    return lambda: git(repo, "gc", "--aggressive", "-q")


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
    ("autocrlf=true, checkout", "LF records committed on side; `core.autocrlf=true`; `checkout main` then `checkout side`", a_autocrlf_checkout),
    ("autocrlf=true, stash", "LF untracked records; `core.autocrlf=true`; `stash push -u` then `pop`", a_autocrlf_stash),
    ("autocrlf=true, renormalize recipe", "LF checkout; `core.autocrlf=true`; `git rm --cached -r . && git reset --hard`", a_autocrlf_recipe),
    ("autocrlf=input, add --renormalize", "committed CRLF records; `core.autocrlf=input`; `add --renormalize .` and commit", a_crlf_renormalize),
    ("filter (indent), checkout", "`*.json filter=pretty` (smudge 4 spaces, clean 2); `_amendments/` deleted, `checkout -- _amendments`", a_filter_checkout),
    ("filter (indent), renormalize recipe", "same filter; `git rm --cached -r . && git reset --hard`", a_filter_recipe),
    ("filter (adds a field), renormalize recipe", "smudge adds a `smudged` field (value-changing), clean removes it; renormalize recipe", a_filter_values),
    ("committed edit, checkout", "hand edit committed on `fix`; `checkout fix` from main", a_edit_checkout),
    ("committed edit, merge", "same; `merge fix` into a diverged main", a_edit_merge),
    ("committed edit, am", "same; `git am` of the format-patch onto main", a_edit_am),
    ("committed edit, revert", "on fix; `git revert HEAD` of the edit", a_edit_revert),
    ("committed edit, reset --hard past it", "on fix; `git reset --hard HEAD~1` past the edit", a_edit_reset_past),
    ("discard hand edit, reset --hard", "uncommitted hand edit; `git reset --hard`", discard("reset", "-q", "--hard")),
    ("discard hand edit, restore", "uncommitted hand edit; `git restore .`", discard("restore", ".")),
    ("discard hand edit, checkout --", "uncommitted hand edit; `git checkout -- .`", discard("checkout", "--", ".")),
    ("merge -X theirs", "same record name, different bytes on both branches; `merge -X theirs`", a_merge_x("theirs")),
    ("merge -X ours", "same; `merge -X ours`", a_merge_x("ours")),
    ("rerere", "a resolution (take theirs) recorded; the merge undone and redone, rerere replays it", a_rerere),
    ("autocrlf after LF checkout, checkout --", "`core.autocrlf=true` set after an LF checkout; `checkout -- .`", set_then(("core.autocrlf", "true"), "checkout", "--", ".")),
    ("autocrlf after LF checkout, restore", "same; `git restore .`", set_then(("core.autocrlf", "true"), "restore", ".")),
    ("autocrlf after LF checkout, reset --hard", "same; `git reset --hard`", set_then(("core.autocrlf", "true"), "reset", "-q", "--hard")),
    ("eol=crlf attribute, reset --hard", "`*.json eol=crlf` committed after an LF checkout; `git reset --hard`", a_eol_attr),
    ("text=auto, renormalize", "`* text=auto` committed; `git add --renormalize .`", a_text_auto),
    ("revert twice", "an append commit reverted, then the revert reverted", a_revert_twice),
    ("apply --3way", "a format-patch of side's append applied to main with `git apply --3way`", a_apply_3way),
    ("sparse-checkout", "`sparse-checkout set nodes` then `disable`", a_sparse),
    ("jq .", "every record piped through `jq .` into a temp file and renamed over it", a_jq),
    ("gc --aggressive", "`git gc --aggressive`", a_gc),
]


def run_actor(name, condition, setup, base, work, seed):
    """Clones the base repository, builds the situation, hashes records before and after the act."""
    repo = work / f"actor-{hashlib.sha256(name.encode()).hexdigest()[:8]}"
    git(work, "clone", "-q", str(base), str(repo))
    rng = random.Random(f"{seed}/{name}")
    act = setup(repo, rng)
    (b_hash, b_ino), b_head = snapshot(repo), head_records(repo)
    act()
    (a_hash, a_ino), a_head = snapshot(repo), head_records(repo)
    common, hcommon = b_hash.keys() & a_hash.keys(), b_head.keys() & a_head.keys()
    rewritten = sorted(n for n in common if b_hash[n] != a_hash[n])
    row = {
        "actor": name, "condition": condition, "n_before": len(b_hash), "n_after": len(a_hash),
        "rewritten": len(rewritten), "removed": len(b_hash.keys() - a_hash.keys()),
        "added": len(a_hash.keys() - b_hash.keys()),
        "head_rewritten": sum(b_head[n] != a_head[n] for n in hcommon),
        "reinode": sum(b_hash[n] == a_hash[n] and b_ino[n] != a_ino[n] for n in common),
        "before": manifest(b_hash, common), "after": manifest(a_hash, common),
        "hbefore": manifest(b_head, hcommon), "hafter": manifest(a_head, hcommon),
        "files": [(n, b_hash[n], a_hash[n]) for n in rewritten[:5]],
    }
    shutil.rmtree(repo)
    return row


def render(rows):
    head = ("| Actor | Condition | Records before | Records after | Rewritten (working tree) | Rewritten (HEAD blobs) "
            "| Same bytes, new inode | SHA-256 before (tree) | SHA-256 after (tree) | SHA-256 before (HEAD) | SHA-256 after (HEAD) |")
    lines = [head, "|:--|:--|--:|--:|--:|--:|--:|:--|:--|:--|:--|"]
    for r in rows:
        lines.append(f"| {r['actor']} | {r['condition']} | {r['n_before']} | {r['n_after']} | {r['rewritten']} | "
                     f"{r['head_rewritten']} | {r['reinode']} | `{r['before']}` | `{r['after']}` | `{r['hbefore']}` | `{r['hafter']}` |")
    files = [(r["actor"], *f) for r in rows for f in r["files"]]
    lines += ["", "Rewritten files (the first five of each actor), in full:", "",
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
    global WORK
    work = WORK = args.work.resolve()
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
