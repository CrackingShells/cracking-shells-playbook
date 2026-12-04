# Probe P5: does any real actor rewrite an amendment or comment file under the same name?

**Question.** The store's invariant I10 checks every stored record. If no real actor ever rewrites an existing amendment or
comment file in place under the same name, I10 may narrow to checking append-only records by name (option A of the
read-path redesign). The actors tried are git merge, rebase, cherry-pick, checkout, stash, conflict resolution and a hand
edit, each on a campaign written by `rdm-bench generate`, comparing the SHA-256 of every record before and after.

**Where.** Scripts only (`probe.py`, run with `uv run`), outside the Cargo workspace, owned by the `probe_amendment_rewrites`
leaf of `__roadmap__/rdm-read-path/`.

**Lifetime.** This is a probe: its code is deleted once the question is answered. The answer is recorded in
`__reports__/rdm_read_path_efficiency/leaves/probe_amendment_rewrites/01-report.md`, and this file is left behind as the pointer to it.

**Answer.** Recorded in `__reports__/rdm_read_path_efficiency/leaves/probe_amendment_rewrites/01-report.md` (probe_amendment_rewrites); the probe code was deleted after it, and stays in git history.
