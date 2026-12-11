# snapshot probe (code deleted)

Probe of option E, a shared memory-mapped snapshot read by 30 processes with one page-by-page writer, on the Mac, dlb2 and bic-msi. Its answer, per-run data and verdict are in
`__reports__/rdm_read_path_efficiency/leaves/snapshot_probe/01-report.md` and `data/`; its design is in `00-design.md` there. The code lived in this directory until the commit that deleted it (`chore(probes): add the snapshot probe` holds it).
