Calls (RDM_BENCH_SHA=678516afd31f, RDM_BENCH_RUSTC=host rustc, RDM_BENCH_HOME=the host's shared ~/rdm-bench-home; release binary of -p rdm-bench --features profile built from feat 678516af):
mac:    rdm-bench matrix --host mac --cells grid_p1.csv --runs 3 --read-setting notify --origin real --filesystem apfs --av-state na --out <dir> --run-id p1mac
        then, for the one run that broke its signature: ... --cell diagnostics --runs 1 --run-id p1macre   (the two outputs are concatenated by header into mac/runs.csv and mac/stages.csv)
dlb2:   dlb2_job.sh (build then the same call with --filesystem ext4, run id p1dlb2)
bicmsi: bic_inner.ps1 (build then the same call with --filesystem ntfs --av-state off --accept-projection, run id p1bic)
Order of cells is the harness's seeded random order. Throughput.csv is empty for P1 cells and is not part of the datasets. shares.py (one directory up) reads the three manifests.
