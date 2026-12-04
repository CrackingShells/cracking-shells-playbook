# Probe P5: does any real actor rewrite an amendment or comment file under the same name? (observation)

Date: 2026-12-04

---
type: observation
topic: rdm_read_path_efficiency/leaves/probe_amendment_rewrites
spotted-during: probe P5 of the rdm-read-path measurement campaign (leaf `probe_amendment_rewrites`), run on the Mac
date: 2026-12-04
domain: code
confidence: confirmed for the actors listed; the verifier's added actors are pending
urgency: medium
deferred-because: n/a, this is the leaf's own deliverable; it feeds `architecture_report`, which decides whether I10 narrows to checking append-only records by name (option A)
---

## Answer

**No git actor rewrote an existing amendment or comment file under its name: merge, rebase, cherry-pick, checkout, stash (push and pop) and conflict resolution on node files left every pre-existing record byte-identical. A record changed under its name only when a person edited it (the hand edit) or when two branches created one name with different bytes and the person resolved the conflict by taking one side.**

What it decides: I10 may narrow to "every change a real actor makes" for append-only records, so option A is not blocked by P5. The narrowed wording must still name the two conditions above (an in-place hand fix, and a same-name collision resolved by a person) as the changes it no longer sees, and record them as accepted. Both contradict the store's own rule that a write adds a new file (`__design__/rdm/store.md` §Layout), so neither is a path the store takes. The verifier's added actors are listed at the end and may change this answer.

## Results

Probe: `probes/amendment_rewrites/probe.py` at commit `b64d55f` of this branch (deleted in Step 3, recoverable from that commit). Campaign: `rdm-bench generate --nodes 160 --history 10` (written through the store; 1 600 amendments and 320 comments, 1 920 records), committed to a temporary repository, one fresh clone per actor. Git ran with the user and system configuration ignored (`GIT_CONFIG_GLOBAL=/dev/null`, `GIT_CONFIG_NOSYSTEM=1`), so no `core.autocrlf`, filter or rerere setting was in force. The records each branch appends (a new amendment and a new comment per node, and the node file rewritten, as the store does) are written by the probe in the store's layout, not by the store: the store has no command line, so the base campaign is store-written and the appended records are imitations of its format.

| item | value |
|:--|:--|
| machine | Mac15,7, Apple M3 Pro, macOS 26.6.2 (Darwin 25.6.0), APFS |
| git | 2.50.1 (Apple Git-155) |

"Records" are the files under `_amendments/` and `_comments/`. Rewritten is a name present before and after with different bytes. The two SHA-256 columns are the first 16 hex digits of one SHA-256 over the sorted `name hash` lines of the records present both before and after, so equal values mean every such file is byte-identical and each file's own digest went into it. Before is the state just before the actor acts, after is the state just after.

| Actor | Condition | Records before | Records after | Rewritten | Removed | Added | SHA-256 before | SHA-256 after |
|:--|:--|--:|--:|--:|--:|--:|:--|:--|
| merge | two branches append to different nodes; `git merge side` | 1922 | 1924 | 0 | 0 | 2 | `3fcd2c6a41c3c617` | `3fcd2c6a41c3c617` |
| rebase | same branches; `git rebase main` on side | 1922 | 1924 | 0 | 0 | 2 | `9bdb9da89a07b925` | `9bdb9da89a07b925` |
| cherry-pick | same branches; `git cherry-pick` of side's commit onto main | 1922 | 1924 | 0 | 0 | 2 | `d381a68d390ca93e` | `d381a68d390ca93e` |
| checkout | main, then a detached `HEAD~1`, then back to side | 1922 | 1922 | 0 | 0 | 0 | `6b9f5e643eea523f` | `6b9f5e643eea523f` |
| stash push/pop | dirty tree (untracked records, edited node); `stash push -u` then `pop` | 1922 | 1922 | 0 | 0 | 0 | `a271ad8d00775e91` | `a271ad8d00775e91` |
| stash push/pop, edited record | tracked record hand edited; `stash push` then `pop` | 1920 | 1920 | 0 | 0 | 0 | `367581ff5c7c3a7e` | `367581ff5c7c3a7e` |
| conflict resolution, node | both branches amend the same node; person keeps `--ours` for the node file | 1922 | 1924 | 0 | 0 | 2 | `2a7cf0dd4554f2b3` | `2a7cf0dd4554f2b3` |
| conflict resolution, same record name | both branches add a record under one name, different bytes; person takes `--theirs` | 1922 | 1923 | 1 | 0 | 1 | `8951b56244103eff` | `1208e2c86ae42a9a` |
| hand edit (positive control) | one amendment edited in place with a text editor's effect | 1920 | 1920 | 1 | 0 | 0 | `2f4b33f2c4904055` | `b66a01a29faaa825` |

Files rewritten, with their full digests:

| Actor | File | SHA-256 before | SHA-256 after |
|:--|:--|:--|:--|
| conflict resolution, same record name | _amendments/01W63FZJXB0Y7KBRP2PP0E2E9F.json | `c6604cc3c4992cee0c59126aaa517238e8ff81dd3cad0de492e088e3be6c646b` | `6e71620e7bd695940f69b62cd16a17d8a5b388109358dfe337d0dd253a834599` |
| hand edit (positive control) | _amendments/01M8Z5KPVGB974GAMB6HJJ79CS.json | `94e62c50cd9a260e8193824073f526b795b581db02091f67aecc6c20ad0b1e54` | `add657c260eddc7022e850470bf2ab69d9b07f076e565374bebdb1caa3014bd6` |


## Reading the table

- Seven rows of nine show equal before and after digests, zero rewritten and zero removed: git moves records in and out of the tree by name and never touches the bytes of one it keeps. The conflict on node files (row 7) rewrote node files, which are not append-only records, and no record.
- The hand edit is the positive control: the probe does see a rewrite when one happens.
- The same-name collision is synthetic (two ULIDs equal by construction, different bytes). It is shown because it is the only way found for git's conflict machinery to rewrite a record: git itself wrote nothing; the person's `--theirs` replaced the bytes of a record that existed on one side.
- Not covered: the actors in the next section, and any tool that rewrites files in bulk without git (formatters, line-ending conversion).

## Actors added by the verifier

None yet. The verifier's list (R01 verifier table: `core.autocrlf`, revert, `reset --hard`, restore, rerere, `merge -X`, `.gitattributes` filters, formatters) is rerun with the same script and appended here, each as a row, before the verdict.
