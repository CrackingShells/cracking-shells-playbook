//! Guards of `atomic_replace`: a reader in another process, and a target held open.

mod common;

use common::{LIMIT, child_role, env_u64, say, spawn_child};
use rdm_engine::fs::{Durability, Effect, FileStat, Fs, RealFs, RecordingFs, atomic_replace};
use std::path::Path;
use std::time::Duration;

/// Version `i` of the file: one repeated byte, with a length that depends on the byte, so a
/// truncated, empty or mixed read is recognisable whatever the point it was torn at.
fn version(i: usize) -> Vec<u8> {
    let k = i % 7;
    vec![b'a' + k as u8; 1000 + k * 50_000]
}

fn is_whole_version(bytes: &[u8]) -> bool {
    match bytes.first() {
        Some(&c) if (b'a'..b'a' + 7).contains(&c) => {
            let k = (c - b'a') as usize;
            bytes.len() == 1000 + k * 50_000 && bytes.iter().all(|&b| b == c)
        }
        _ => false,
    }
}

/// Wall-clock microseconds, comparable between this process and a child.
fn micros() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    u64::try_from(since.unwrap_or_default().as_micros()).unwrap_or(u64::MAX)
}

/// What one reader thread saw.
#[derive(Default)]
struct Seen {
    reads: u64,
    bad: u64,
    runs: u64,
    first_bad: String,
    gaps: String,
}

/// One reader thread: read the target in a loop until `stop` exists. Besides counting bad reads
/// it logs each run of consecutive bad reads (what the read failed with, when the run began and
/// when a good read ended it), so a failure says whether the file was missing for one long
/// stretch or briefly at every replace. `ticker` makes this thread report progress.
fn read_loop(dir: &Path, ticker: bool) -> Seen {
    let target = dir.join("node.json");
    let stop = dir.join("stop");
    let mut seen = Seen::default();
    // The open run of bad reads: its kind and the time of its first bad read.
    let mut open: Option<(String, u64)> = None;
    let deadline = std::time::Instant::now() + Duration::from_secs(50);
    loop {
        let at = micros();
        let kind = match std::fs::read(&target) {
            Ok(bytes) if is_whole_version(&bytes) => None,
            Ok(bytes) => {
                if seen.first_bad.is_empty() {
                    seen.first_bad = format!("a read of {} bytes", bytes.len());
                }
                Some("torn".to_string())
            }
            Err(e) => {
                if seen.first_bad.is_empty() {
                    seen.first_bad = format!("a failed read: {e}");
                }
                Some(match (e.kind(), e.raw_os_error()) {
                    (std::io::ErrorKind::NotFound, _) => "missing".to_string(),
                    (_, Some(code)) => format!("error{code}"),
                    _ => "error".to_string(),
                })
            }
        };
        match (&kind, open.take()) {
            (Some(k), None) => open = Some((k.clone(), at)),
            (Some(_), run) => open = run,
            (None, Some((k, began))) => {
                seen.runs += 1;
                if seen.runs <= 40 {
                    seen.gaps.push_str(&format!("{k}:{began}-{at};"));
                }
            }
            (None, None) => {}
        }
        seen.bad += u64::from(kind.is_some());
        seen.reads += 1;
        if seen.reads % 25 == 0 {
            if ticker {
                say("tick");
            }
            if stop.exists() || std::time::Instant::now() > deadline {
                break;
            }
        }
    }
    seen
}

/// The reader child: `RDM_READERS` threads (default 1) reading the target, then one result line.
fn reader_child(dir: &Path) {
    let threads = env_u64("RDM_READERS", 1).max(1);
    let handles: Vec<_> = (0..threads)
        .map(|n| {
            let dir = dir.to_path_buf();
            std::thread::spawn(move || read_loop(&dir, n == 0))
        })
        .collect();
    let mut all = Seen::default();
    for seen in handles.into_iter().map(|h| h.join().unwrap()) {
        all.reads += seen.reads;
        all.bad += seen.bad;
        all.runs += seen.runs;
        if all.first_bad.is_empty() {
            all.first_bad = seen.first_bad;
        }
        all.gaps.push_str(&seen.gaps);
    }
    say(&format!(
        "result reads={} bad={} first={} runs={} gaps={}",
        all.reads, all.bad, all.first_bad, all.runs, all.gaps
    ));
}

/// The real file system with a replaceable publish step (`rename`), logging when each publish
/// started and ended.
struct Spy {
    publish: fn(&Path, &Path) -> std::io::Result<()>,
    renames: std::sync::Mutex<Vec<(u64, u64)>>,
}

impl Spy {
    fn real() -> Self {
        Self::with(|from, to| RealFs.rename(from, to))
    }

    fn with(publish: fn(&Path, &Path) -> std::io::Result<()>) -> Self {
        Spy {
            publish,
            renames: std::sync::Mutex::new(Vec::new()),
        }
    }
}

impl Fs for Spy {
    fn create_dir_all(&self, path: &Path) -> std::io::Result<()> {
        RealFs.create_dir_all(path)
    }
    fn write_new(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        RealFs.write_new(path, bytes)
    }
    fn sync_file(&self, path: &Path, tier: Durability) -> std::io::Result<()> {
        RealFs.sync_file(path, tier)
    }
    fn sync_dir(&self, path: &Path, tier: Durability) -> std::io::Result<()> {
        RealFs.sync_dir(path, tier)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        let began = micros();
        let result = (self.publish)(from, to);
        let mut log = self.renames.lock().unwrap_or_else(|e| e.into_inner());
        log.push((began, micros()));
        result
    }
    fn hard_link(&self, original: &Path, link: &Path) -> std::io::Result<()> {
        RealFs.hard_link(original, link)
    }
    fn remove_file(&self, path: &Path) -> std::io::Result<()> {
        RealFs.remove_file(path)
    }
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        RealFs.read(path)
    }
    fn list_dir(&self, path: &Path) -> std::io::Result<Vec<String>> {
        RealFs.list_dir(path)
    }
    fn stat(&self, path: &Path) -> std::io::Result<FileStat> {
        RealFs.stat(path)
    }
}

/// How a reader's bad runs line up with the publishes, for a failure message: how many runs
/// overlap a publish, how many publishes exceeded 5 ms (the retry of a held-open target ran),
/// and the longest bad run.
fn diagnosis(result: &str, renames: &[(u64, u64)]) -> String {
    let gaps = result.split(" gaps=").nth(1).unwrap_or("");
    let (mut runs, mut overlapping, mut longest) = (0usize, 0usize, 0u64);
    for gap in gaps.split(';').filter(|g| !g.is_empty()) {
        let span = gap.split(':').nth(1).unwrap_or("");
        let (from, to) = span.split_once('-').unwrap_or(("0", "0"));
        let (from, to) = (from.parse().unwrap_or(0u64), to.parse().unwrap_or(0u64));
        runs += 1;
        longest = longest.max(to.saturating_sub(from));
        overlapping += usize::from(renames.iter().any(|&(a, b)| a <= to && from <= b));
    }
    let slowest = renames.iter().map(|&(a, b)| b - a).max().unwrap_or(0);
    let retried = renames.iter().filter(|&&(a, b)| b - a >= 5_000).count();
    format!(
        "{runs} logged bad runs ({overlapping} overlap a publish, longest {longest} us); \
         {} publishes, {retried} took 5 ms or more, slowest {slowest} us",
        renames.len()
    )
}

/// How hard a replace is driven under a reader.
struct Load {
    /// Reader threads in the child process.
    readers: u64,
    /// The tier of each replace. `Process` skips the syncs, so replaces come faster.
    tier: Durability,
    /// At least this many replaces, within the time bound.
    replaces: usize,
}

/// The load of the first guard: one reader, a synced replace each time, 300 of them.
const GENTLE: Load = Load {
    readers: 1,
    tier: Durability::Fsync,
    replaces: 300,
};

/// Replace a file through `fs` while a reader in another process reads it in a loop. Returns the
/// reader's result line, the progress it made and a diagnosis.
fn replace_under_reader(fs: &Spy, test_name: &str, load: &Load) -> (String, usize, String) {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("node.json");
    let tmp = dir.path().join(".rdm").join("tmp");
    atomic_replace(&RealFs, &target, &tmp, &version(0), Durability::Fsync).unwrap();

    let readers = load.readers.to_string();
    let mut child = spawn_child(
        test_name,
        "reader",
        dir.path(),
        &[("RDM_READERS", &readers)],
    );
    // Replace until the reader has made progress during the replaces, bounded in time.
    let started = std::time::Instant::now();
    let (mut i, mut ticks) = (1usize, 0usize);
    while (i < load.replaces || ticks < 4) && started.elapsed() < Duration::from_secs(20) {
        atomic_replace(fs, &target, &tmp, &version(i), load.tier).unwrap();
        while child.lines.try_recv().is_ok() {
            ticks += 1;
        }
        i += 1;
    }
    std::fs::write(dir.path().join("stop"), b"").unwrap();
    let result = child.wait_line("result", LIMIT);
    assert!(child.child.wait().unwrap().success());
    assert!(is_whole_version(&std::fs::read(&target).unwrap()));
    // No temporary file is left behind.
    assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0);
    let renames = fs.renames.lock().unwrap_or_else(|e| e.into_inner());
    let diagnosis = diagnosis(&result, &renames);
    (result, ticks, diagnosis)
}

#[test]
fn reader_sees_old_or_new_never_partial() {
    if let Some((role, dir)) = child_role() {
        assert_eq!(role, "reader");
        return reader_child(&dir);
    }
    let (result, ticks, diagnosis) = replace_under_reader(
        &Spy::real(),
        "reader_sees_old_or_new_never_partial",
        &GENTLE,
    );
    assert!(
        result.contains(" bad=0 "),
        "the reader saw a torn file: {result}\n{diagnosis}"
    );
    assert!(
        ticks >= 1,
        "the reader made no progress while files were replaced: {result}"
    );
}

/// The hammer: several reader threads against replaces that are not slowed by syncs, many of
/// them (`RDM_HAMMER_REPLACES`, default 3000). A reader opening the target in the instant it is
/// being replaced has a few microseconds to hit; this gives it thousands of chances. On Windows
/// Server 2025 the unfixed two-step rename showed a reader `ACCESS_DENIED` about once in a thousand
/// replaces at four readers.
#[test]
fn many_readers_never_see_the_name_in_transition() {
    if let Some((role, dir)) = child_role() {
        assert_eq!(role, "reader");
        return reader_child(&dir);
    }
    let load = Load {
        readers: 4,
        tier: Durability::Process,
        replaces: usize::try_from(env_u64("RDM_HAMMER_REPLACES", 3000)).unwrap_or(3000),
    };
    let (result, ticks, diagnosis) = replace_under_reader(
        &Spy::real(),
        "many_readers_never_see_the_name_in_transition",
        &load,
    );
    assert!(
        result.contains(" bad=0 "),
        "a reader saw the file in transition: {result}\n{diagnosis}"
    );
    assert!(ticks >= 1, "the readers made no progress: {result}");
}

/// A publish that is not atomic: the target is removed, then the new file moved in, with a
/// 1 ms pause between the two (a replace that opens a gap whatever the platform).
fn remove_then_rename(from: &Path, to: &Path) -> std::io::Result<()> {
    RealFs.remove_file(to)?;
    std::thread::sleep(Duration::from_millis(1));
    RealFs.rename(from, to)
}

/// The positive control of the guard above: a replace that opens a gap must fail it, on every
/// platform. A guard that passes only because it cannot see a gap guards nothing.
#[test]
fn the_reader_guard_catches_a_replace_that_is_not_atomic() {
    if let Some((role, dir)) = child_role() {
        assert_eq!(role, "reader");
        return reader_child(&dir);
    }
    let (result, _, diagnosis) = replace_under_reader(
        &Spy::with(remove_then_rename),
        "the_reader_guard_catches_a_replace_that_is_not_atomic",
        &GENTLE,
    );
    eprintln!("{}\n{diagnosis}", &result[..result.len().min(300)]);
    assert!(
        !result.contains(" bad=0 "),
        "the guard missed a replace with a gap: {result}\n{diagnosis}"
    );
    assert!(result.contains("first=a failed read"), "{result}");
}

/// How long the child keeps the target open. Short enough to be inside the replace's retry
/// window (about 555 ms); the replace must wait it out.
const HOLD_SHORT: Duration = Duration::from_millis(150);

/// Open `target` the way a foreign program that denies deletion does (no `FILE_SHARE_DELETE`
/// on Windows; on Unix any open file will do), hold it for the time in `RDM_HOLD_MS`, release.
fn hold_open_child(dir: &Path) {
    let target = dir.join("node.json");
    let hold = env_u64("RDM_HOLD_MS", 0);
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(1); // FILE_SHARE_READ only
    }
    let file = opts.open(&target).unwrap();
    say("holding");
    std::thread::sleep(Duration::from_millis(hold));
    drop(file);
    say("released");
}

#[test]
fn replace_while_target_open() {
    // On macOS and Linux an open file never blocks a rename, so this passes trivially there.
    // It matters on the Windows CI runner, where the child's handle denies deletion and the
    // replace succeeds only through the retry.
    if let Some((role, dir)) = child_role() {
        assert_eq!(role, "holder");
        return hold_open_child(&dir);
    }
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("node.json");
    let tmp = dir.path().join(".rdm").join("tmp");
    atomic_replace(&RealFs, &target, &tmp, b"old", Durability::Fsync).unwrap();

    let hold = HOLD_SHORT.as_millis().to_string();
    let mut child = spawn_child(
        "replace_while_target_open",
        "holder",
        dir.path(),
        &[("RDM_HOLD_MS", &hold)],
    );
    child.wait_line("holding", LIMIT);
    atomic_replace(&RealFs, &target, &tmp, b"new", Durability::Fsync)
        .expect("replace while the target is open");
    assert_eq!(std::fs::read(&target).unwrap(), b"new");
    child.wait_line("released", LIMIT);
    assert!(child.child.wait().unwrap().success());
    assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0);
}

/// Windows only: a target held longer than the retry window fails cleanly, leaves the old
/// bytes, and leaves no temporary file.
#[cfg(windows)]
#[test]
fn replace_fails_cleanly_when_the_target_stays_open() {
    if let Some((role, dir)) = child_role() {
        assert_eq!(role, "holder");
        return hold_open_child(&dir);
    }
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("node.json");
    let tmp = dir.path().join(".rdm").join("tmp");
    atomic_replace(&RealFs, &target, &tmp, b"old", Durability::Fsync).unwrap();
    let child = spawn_child(
        "replace_fails_cleanly_when_the_target_stays_open",
        "holder",
        dir.path(),
        &[("RDM_HOLD_MS", "3000")],
    );
    child.wait_line("holding", LIMIT);
    let err = atomic_replace(&RealFs, &target, &tmp, b"new", Durability::Fsync).unwrap_err();
    // The kind is not pinned: a target held open without delete sharing is reported as access
    // denied or as a sharing violation, which std maps to different kinds.
    assert!(
        err.to_string().contains("still failing after 10 attempts"),
        "the retry ran its attempts: {err}"
    );
    assert!(
        err.to_string().contains("os error"),
        "the error names the code: {err}"
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"old");
    assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0);
    child.wait_line("released", LIMIT);
}

#[test]
fn atomic_replace_writes_only_under_tmp_and_syncs_before_publishing() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("nodes").join("n.json");
    let tmp = dir.path().join(".rdm").join("tmp");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, b"old").unwrap();

    let rec = RecordingFs::new(dir.path());
    atomic_replace(&rec, &target, &tmp, b"new", Durability::Fsync).unwrap();
    let log = rec.effects();

    let tmp_rel = std::path::Path::new(".rdm").join("tmp");
    let mut written = Vec::new();
    for (i, effect) in log.iter().enumerate() {
        if let Effect::Write { path, .. } = effect {
            assert!(
                path.starts_with(&tmp_rel),
                "a file was written outside the tmp dir: {path:?}"
            );
            written.push((i, path.clone()));
        }
    }
    assert_eq!(written.len(), 1, "exactly one temporary file is written");
    let (write_at, temp) = &written[0];
    let rename_at = log
        .iter()
        .position(
            |e| matches!(e, Effect::Rename { from, to } if from == temp && to.ends_with("n.json")),
        )
        .expect("the temporary file is renamed over the target");
    let sync_at = log
        .iter()
        .position(|e| matches!(e, Effect::SyncFile { path, .. } if path == temp))
        .expect("the temporary file is synced under Fsync");
    assert!(
        write_at < &sync_at && sync_at < rename_at,
        "write, then sync, then rename: {log:?}"
    );
    assert!(
        log[rename_at + 1..]
            .iter()
            .any(|e| matches!(e, Effect::SyncDir { path, .. } if path.ends_with("nodes"))),
        "the target's directory is synced after the rename"
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"new");
}

// ---- probe only: log every rename attempt and what the target looks like right after a failure.

static ATTEMPTS: std::sync::Mutex<Vec<(u64, u64, i32, i32)>> = std::sync::Mutex::new(Vec::new());

/// std's rename with the store's retry, logging (start, end, code, target state after) per attempt.
/// `target state` is 0 when the target can be stat-ed right after a failed attempt, else the code.
fn logged_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let waits = [5u64, 10, 20, 40, 80, 100, 100, 100, 100];
    let mut n = 0;
    loop {
        let t0 = micros();
        let r = std::fs::rename(from, to);
        let t1 = micros();
        let code = match &r {
            Ok(()) => 0,
            Err(e) => e.raw_os_error().unwrap_or(-1),
        };
        let after = if r.is_err() {
            std::fs::metadata(to).map_or_else(|e| e.raw_os_error().unwrap_or(-1), |_| 0)
        } else {
            0
        };
        ATTEMPTS.lock().unwrap().push((t0, t1, code, after));
        match r {
            Ok(()) => return Ok(()),
            Err(_) if matches!(code, 5 | 32) && n < 9 => {
                std::thread::sleep(Duration::from_millis(waits[n]));
                n += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

#[test]
fn probe_attempt_log() {
    if let Some((role, dir)) = child_role() {
        assert_eq!(role, "reader");
        return reader_child(&dir);
    }
    let load = Load {
        readers: 4,
        tier: Durability::Process,
        replaces: 3000,
    };
    let (result, _, _) = replace_under_reader(&Spy::with(logged_retry), "probe_attempt_log", &load);
    let attempts = ATTEMPTS.lock().unwrap().clone();
    // Publish groups: attempts up to and including the one that succeeded.
    let mut groups: Vec<Vec<(u64, u64, i32, i32)>> = vec![Vec::new()];
    for a in &attempts {
        groups.last_mut().unwrap().push(*a);
        if a.2 == 0 {
            groups.push(Vec::new());
        }
    }
    let failing: Vec<_> = groups
        .iter()
        .filter(|g| g.iter().any(|a| a.2 != 0))
        .collect();
    let mut codes = std::collections::BTreeMap::new();
    let mut after = std::collections::BTreeMap::new();
    for a in attempts.iter().filter(|a| a.2 != 0) {
        *codes.entry(a.2).or_insert(0u32) += 1;
        *after.entry(a.3).or_insert(0u32) += 1;
    }
    eprintln!(
        "PROBE publishes={} publishes_with_failed_attempts={} failed_attempt_codes={codes:?} target_state_after_failed_attempt={after:?}",
        groups.len() - 1,
        failing.len()
    );
    let gaps = result.split(" gaps=").nth(1).unwrap_or("");
    let (mut in_failing, mut in_clean, mut outside) = (0, 0, 0);
    for gap in gaps.split(';').filter(|g| !g.is_empty()) {
        let (kind, span) = gap.split_once(':').unwrap_or(("?", "0-0"));
        let (a, b) = span.split_once('-').unwrap_or(("0", "0"));
        let (a, b): (u64, u64) = (a.parse().unwrap_or(0), b.parse().unwrap_or(0));
        let hit = |g: &Vec<(u64, u64, i32, i32)>| {
            let (s, e) = (g.first().unwrap().0, g.last().unwrap().1);
            s <= b && a <= e
        };
        if let Some(g) = failing.iter().find(|g| hit(g)) {
            in_failing += 1;
            if in_failing <= 8 {
                let rel: Vec<_> = g
                    .iter()
                    .map(|x| {
                        format!(
                            "[{}us +{}us code={} after={}]",
                            x.0 as i64 - a as i64,
                            x.1 - x.0,
                            x.2,
                            x.3
                        )
                    })
                    .collect();
                eprintln!(
                    "PROBE bad run {kind} {}us inside a failing publish; attempts rel. to run start: {}",
                    b - a,
                    rel.join(" ")
                );
            }
        } else if groups.iter().filter(|g| !g.is_empty()).any(|g| {
            let (s, e) = (g.first().unwrap().0, g.last().unwrap().1);
            s <= b && a <= e
        }) {
            in_clean += 1;
        } else {
            outside += 1;
        }
    }
    eprintln!(
        "PROBE bad runs logged: in a publish with failed attempts={in_failing}, in a publish that succeeded first try={in_clean}, outside any publish={outside}"
    );
}
