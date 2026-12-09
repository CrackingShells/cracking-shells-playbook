# Probe P6: do the file-change notifications report every change?

**Question.** Can option B of the read-path redesign replace the per-file `stat` walk with change notifications? Do
FSEvents (macOS), inotify (Linux) and ReadDirectoryChangesW (Windows) each report every change in these cases:
`git checkout` bursts of 10, 1 000 and 16 000 files, rename-over, in-place edits and same-tick edits? What must the
fallback cover?

**Where.** A crate with its own `[workspace]` and its own `Cargo.lock`, so that `notify` never enters the root
`Cargo.lock`. The root workspace does not list it. It is owned by the `probe_notifications` leaf of
`__roadmap__/rdm-read-path/` and run over ssh on the three hosts.

**Lifetime.** This is a probe: its code (`src/main.rs`, `Cargo.toml`, `Cargo.lock`) is deleted once the question is answered.
The answer is recorded in `__reports__/rdm_read_path_efficiency/leaves/probe_notifications/01-report.md`, and this file is
left behind as the pointer to it.

Answered: see `__reports__/rdm_read_path_efficiency/leaves/probe_notifications/01-report.md` (leaf `probe_notifications`); the probe code was deleted.

Rerun for the Linux fix and the Windows overflow (leaf `probe_notifications_linux_fix`): see
`__reports__/rdm_read_path_efficiency/leaves/probe_notifications_linux_fix/01-report.md`; its code was deleted too.
