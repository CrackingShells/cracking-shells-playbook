# M1w Incremental write path

**Goal**: A write to a campaign costs what it touches, not the campaign's size: phase A of the `rdm-write-path` campaign is built, measured on three hosts and closed.
**Pre-conditions**:
- [ ] `../m1_core_foundation.md` is `done`
- [ ] The read-path redesign (`__roadmap__/rdm-read-path/`) is merged into `main` (PR 8, `bca8dfa9`)
- [ ] `__reports__/rdm_write_path/01-design_write_path_v0.md` is approved (Eliott, 2026-12-17)
**Success Gates**:
- ⬜ `__roadmap__/rdm-write-path/` is `done` through `close_a/`: `findings_a` and `review_a` are `done` and Eliott has read them
- ⬜ C1, write cost against size: the upper bound of the 95 % interval of each write cell's log-log slope over 160 to 16k nodes, history 1 and 10, is under 0.1 on the Mac, dlb2 and bic-msi
- ⬜ C2, batch cost against op count: slope over k ∈ {1, 10, 100} at most 1, and a refusal or a dry run costs at most 1.10 × an accepted batch (non-inferiority, δ = 0.10)
- ⬜ C3 and C4, correctness: the guards O1 (maintained equals derived), O3 (scoped check equals whole check) and read-set validation pass on three hosts
**References**: [R01 rdm_write_path design](../../../../__reports__/rdm_write_path/01-design_write_path_v0.md) — the symbol table, deletion lists, test plan and measurement plan the campaign is cut from; [R02 consumer handle §2, §3, §5](../../../../__reports__/m2-graph-engine/02-architecture_consumer_handle_v1.md) — why the write path is fixed first, and contracts C1 to C8; [rdm-write-path campaign](../../../../__roadmap__/rdm-write-path/README.md) — the leaves

## Step 1: Execute phase A

**Goal**: The instruments, the baseline and the phase A leaves of `rdm-write-path` are merged on `feat/rdm-write-path`.
**Implementation Logic**:
Execute `__roadmap__/rdm-write-path/` by breadth-first traversal from `scaffold.md` through `close_a/`, as its README's execution model says. Every leaf builds only its rows of the design's symbol table and removes its deletion list. Git management follows the `writing-history` skill; nothing is pushed without Eliott's word.
**Deliverables**: the `rdm-write-path` leaves through `close_a/` marked `done`; `__reports__/rdm_write_path/` findings for the baseline and after A
**Consistency Checks**: `cargo test --workspace --locked` on `feat/rdm-write-path` (expected: PASS)
**Commit**: `feat(rdm-engine): make a write cost what it touches`

## Step 2: Close out

**Goal**: Phase A is recorded and phase B can start.
**Implementation Logic**:
Mark this leaf `done` once `findings_a` and `review_a` are `done` and Eliott has read them. Read `handle/m1h_consumer_handle.md` against `findings_a` and amend it if phase B's scope changed.
**Deliverables**: this leaf's status in `__roadmap__/roadmap-mcp-rework/core/engine/README.md`
**Consistency Checks**: `bash skills/managing-roadmaps/scripts/dirtree-rdm.sh validate __roadmap__/roadmap-mcp-rework/core/engine/` (expected: PASS)
**Commit**: `docs(roadmap): close phase A of the write path`
