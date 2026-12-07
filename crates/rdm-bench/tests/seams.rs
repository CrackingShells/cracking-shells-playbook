//! G3 end to end, and the in-process controls (R01, Part 1 Controls and Part 2 G3).
//!
//! The unit half of G3 is in `stichotrope-rs/tests`; this half runs the real engine, the real profiler
//! and the real `CountingFs`: a delay planted on `stat` must land in the block `load_file.stat`, in
//! proportion to the calls made, and in no other block. The profiler is process-wide, so the tests
//! take turns (`serial`), and a test that times anything first refuses to start while our own builders
//! run (`start_up`) and records the load; it never waits for the load to fall.
//!
//! The file is empty without the `profile` feature: the spans do not exist then.
#![cfg(feature = "profile")]

use std::collections::BTreeMap;
use std::hint::black_box;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rdm_engine::cache::CachedCampaign;
use rdm_engine::fs::Fs;
use rdm_engine::store::Options;
use rdm_schema::ids::Name;

#[path = "../src/countingfs.rs"]
mod countingfs;

use countingfs::CountingFs;

/// The slug the generator gives every campaign.
const SLUG: &str = "camp";

/// The delay of the positive control, in ns: `PLANTED_STAT_US` of `cells/controls.rs`, 50 µs.
const PLANTED_NS: u64 = 50_000;

/// How close a recovered delay or a closure must be, as a share.
const TOLERANCE: f64 = 0.05;

/// The generator leaves files young; the cache reads again any file younger than 2 s.
const AGE: Duration = Duration::from_secs(3);

// ---------------------------------------------------------------------------------------------
// The one gate: take turns.

static SERIAL: Mutex<()> = Mutex::new(());

/// The profiler's state is process-wide: one test at a time, with every track on.
fn serial() -> MutexGuard<'static, ()> {
    let guard = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    for track in 0..8 {
        stichotrope::set_track_enabled(track, true);
    }
    guard
}

/// The 1-minute load average, `None` where the system has none.
#[cfg(unix)]
fn load_1m() -> Option<f64> {
    let mut averages = [0.0_f64; 3];
    // SAFETY: `getloadavg` writes at most 3 doubles through the pointer, which is valid for 3.
    let samples = unsafe { libc::getloadavg(averages.as_mut_ptr(), 3) };
    (samples >= 1).then_some(averages[0])
}

#[cfg(not(unix))]
fn load_1m() -> Option<f64> {
    None
}

// ---------------------------------------------------------------------------------------------
// The start-up check (Eliott, 2026-12-07: load is a covariate, not a gate).

/// One process of the machine, as the start-up check sees it.
#[derive(Clone, Debug)]
struct Proc {
    pid: u32,
    ppid: u32,
    /// The command's basename.
    name: String,
    /// The arguments, read only for `rdm-bench`.
    args: String,
}

/// What `refuse_if_builders` lets through: the load to record.
#[derive(Debug, PartialEq)]
struct StartUp {
    load_avg_1m: Option<f64>,
}

/// A process name as compared: lower case, without `.exe`, so the Windows and Unix listings agree.
fn normal(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_owned()
}

fn is_bench(name: &str) -> bool {
    name == "rdm-bench"
}

/// The processes of the machine, by the platform's own listing. A listing that fails is an error,
/// never an empty list: the check refuses rather than pass blind.
fn scan() -> Result<Vec<Proc>, String> {
    #[cfg(windows)]
    {
        scan_windows()
    }
    #[cfg(not(windows))]
    {
        scan_ps()
    }
}

/// Windows: one PowerShell listing of `ProcessId,ParentProcessId,Name,CommandLine`.
#[cfg(windows)]
fn scan_windows() -> Result<Vec<Proc>, String> {
    let script = "Get-CimInstance Win32_Process | ForEach-Object { \
                  '{0},{1},{2},{3}' -f $_.ProcessId,$_.ParentProcessId,$_.Name,$_.CommandLine }";
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .map_err(|e| format!("the process listing (powershell) did not start: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "the process listing (powershell) failed: {:?}",
            out.status
        ));
    }
    let procs = parse_windows(&String::from_utf8_lossy(&out.stdout));
    if procs.is_empty() {
        return Err("the process listing (powershell) was empty".to_owned());
    }
    Ok(procs)
}

/// Parses `pid,ppid,name,commandline` lines (the command line may hold commas).
fn parse_windows(listing: &str) -> Vec<Proc> {
    let mut procs = Vec::new();
    for line in listing.lines() {
        let mut fields = line.trim().splitn(4, ',');
        let (Some(pid), Some(ppid), Some(name)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let (Ok(pid), Ok(ppid)) = (pid.trim().parse::<u32>(), ppid.trim().parse::<u32>()) else {
            continue;
        };
        procs.push(Proc {
            pid,
            ppid,
            name: normal(name),
            args: fields.next().unwrap_or_default().to_owned(),
        });
    }
    procs
}

/// Unix: `pid`, `ppid` and the command's basename from one `ps`, and the arguments of the
/// `rdm-bench` processes from one more each.
#[cfg_attr(windows, allow(dead_code))]
fn scan_ps() -> Result<Vec<Proc>, String> {
    let out = Command::new("ps")
        .args(["-axo", "pid=,ppid=,comm="])
        .output()
        .map_err(|e| format!("the process listing (ps) did not start: {e}"))?;
    if !out.status.success() {
        return Err(format!("the process listing (ps) failed: {:?}", out.status));
    }
    let mut procs = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let mut words = line.split_whitespace();
        let (Some(pid), Some(ppid)) = (words.next(), words.next()) else {
            continue;
        };
        let (Ok(pid), Ok(ppid)) = (pid.parse::<u32>(), ppid.parse::<u32>()) else {
            continue;
        };
        let command = words.collect::<Vec<_>>().join(" ");
        let name = normal(command.rsplit(['/', '\\']).next().unwrap_or_default());
        let args = if is_bench(&name) {
            Command::new("ps")
                .args(["-o", "args=", "-p", &pid.to_string()])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default()
        } else {
            String::new()
        };
        procs.push(Proc {
            pid,
            ppid,
            name,
            args,
        });
    }
    if procs.is_empty() {
        return Err("the process listing (ps) was empty".to_owned());
    }
    Ok(procs)
}

/// The pids of our own builders in `procs`: `cargo`, `rustc`, and `rdm-bench` run with the argument
/// `generate`, by exact name (never a search of the command line, which would match the search
/// itself). This process, its ancestors (the `cargo test` that runs it) and its descendants (the
/// `generate` a campaign starts) are not "others".
fn builders_among(procs: &[Proc], me: u32) -> Vec<u32> {
    let parent: BTreeMap<u32, u32> = procs.iter().map(|p| (p.pid, p.ppid)).collect();
    let mut mine = vec![me];
    while let Some(up) = mine.last().and_then(|p| parent.get(p)).copied() {
        if up == 0 || mine.contains(&up) {
            break;
        }
        mine.push(up);
    }
    // A process is a descendant when walking up from it reaches `me`; the walk is bounded by the
    // table's size, so a cycle ends it.
    let descends = |start: u32| {
        let mut at = start;
        for _ in 0..procs.len() {
            match parent.get(&at) {
                Some(&up) if up == me => return true,
                Some(&up) if up != 0 => at = up,
                _ => return false,
            }
        }
        false
    };
    let mut named: Vec<u32> = procs
        .iter()
        .filter(|p| {
            matches!(p.name.as_str(), "cargo" | "rustc")
                || (is_bench(&p.name) && p.args.split_whitespace().any(|a| a == "generate"))
        })
        .map(|p| p.pid)
        .filter(|pid| !mine.contains(pid) && !descends(*pid))
        .collect();
    named.sort_unstable();
    named
}

/// Refuses, naming the pids, when our own builders run; otherwise lets the run start and hands back
/// the load to record. The load never refuses: it is a covariate.
fn refuse_if_builders(
    procs: &[Proc],
    me: u32,
    load_avg_1m: Option<f64>,
) -> Result<StartUp, String> {
    let pids = builders_among(procs, me);
    if pids.is_empty() {
        Ok(StartUp { load_avg_1m })
    } else {
        Err(format!(
            "our own builders run (cargo, rustc or rdm-bench generate), pids {pids:?}; \
             keep them off this host while the seams run"
        ))
    }
}

/// The start-up check of every timed test: refuse while our own builders run, record `load_avg_1m`.
/// No wait: a busy machine widens the intervals, it does not delay the run.
fn start_up() {
    let procs = scan().unwrap_or_else(|why| panic!("{why}"));
    match refuse_if_builders(&procs, std::process::id(), load_1m()) {
        Ok(started) => println!("load_avg_1m={:?}", started.load_avg_1m),
        Err(why) => panic!("{why}"),
    }
}

fn proc(pid: u32, ppid: u32, name: &str, args: &str) -> Proc {
    Proc {
        pid,
        ppid,
        name: name.to_owned(),
        args: args.to_owned(),
    }
}

#[test]
fn own_builders_block_the_run() {
    let procs = [
        proc(1, 0, "launchd", ""),
        proc(50, 1, "cargo", ""),        // runs this test: an ancestor
        proc(100, 50, "seams-test", ""), // this process
        proc(101, 100, "rdm-bench", "generate --nodes 160"), // our own child
        proc(7001, 1, "cargo", ""),
        proc(7002, 7001, "rustc", ""),
        proc(7003, 1, "rdm-bench", "generate --nodes 16000"),
        proc(7004, 1, "rdm-bench", "cell --cell cold_open"), // a measurement, not a builder
        proc(7005, 1, "cargo-watch", ""),                    // not an exact name
    ];
    let err = refuse_if_builders(&procs, 100, Some(0.1)).expect_err("a second builder refuses");
    for pid in [7001, 7002, 7003] {
        assert!(err.contains(&pid.to_string()), "{pid} missing from: {err}");
    }
    for pid in [50, 101, 7004, 7005] {
        assert!(
            !err.split(|c: char| !c.is_ascii_digit())
                .any(|w| w == pid.to_string()),
            "{pid} must not be named: {err}"
        );
    }
}

#[test]
fn load_alone_does_not_block_the_run() {
    let procs = [proc(1, 0, "launchd", ""), proc(100, 1, "seams-test", "")];
    let started = refuse_if_builders(&procs, 100, Some(10.0)).expect("load 10 and no builder runs");
    assert_eq!(started.load_avg_1m, Some(10.0), "the load is recorded");
}

/// A canned Windows listing (what `scan_windows` asks PowerShell for): names with `.exe` and any
/// case, a command line with commas, a null command line.
#[test]
fn a_windows_listing_names_our_builders() {
    let listing = "4,0,System,\n\
        900,4,Cargo.EXE,cargo test -p rdm-bench\n\
        901,900,seams-abc.exe,C:\\t\\seams-abc.exe\n\
        902,901,rdm-bench.exe,rdm-bench.exe generate --nodes 160\n\
        7001,4,CARGO.exe,cargo build\n\
        7002,7001,rustc.exe,rustc --crate-name a,b\n\
        7003,4,rdm-bench.exe,\"C:\\b\\rdm-bench.exe\" generate --nodes 16000\n\
        7004,4,rdm-bench.exe,rdm-bench.exe cell --cell cold_open\n\
        7005,4,cargo-watch.exe,\n\
        garbage line\n";
    let procs = parse_windows(listing);
    assert_eq!(procs.len(), 9, "the garbage line is skipped");
    assert_eq!(builders_among(&procs, 901), vec![7001, 7002, 7003]);
    assert!(refuse_if_builders(&procs, 901, Some(10.0)).is_err());
}

/// The real scan: a process planted under the name `rustc` is found, and this test's own
/// ancestors are not.
#[cfg(unix)]
#[test]
fn a_planted_process_named_rustc_is_seen() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let planted = dir.path().join("rustc");
    std::fs::copy("/bin/sleep", &planted).expect("copies sleep");
    // macOS kills a copied system binary whose signature no longer fits its path.
    #[cfg(target_os = "macos")]
    assert!(
        Command::new("codesign")
            .args(["-s", "-", "-f"])
            .arg(&planted)
            .output()
            .expect("codesign runs")
            .status
            .success()
    );
    // Planted by a shell that exits at once, so the process is nobody's descendant: this test's own
    // children are never "other" builders.
    let started = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "'{}' 30 >/dev/null 2>&1 & echo $!",
            planted.display()
        ))
        .output()
        .expect("runs");
    let planted_pid: u32 = String::from_utf8_lossy(&started.stdout)
        .trim()
        .parse()
        .expect("a pid");
    std::thread::sleep(Duration::from_millis(300));
    let found = builders_among(&scan().expect("a listing"), std::process::id());
    let _ = Command::new("kill").arg(planted_pid.to_string()).status();
    assert!(
        found.contains(&planted_pid),
        "{planted_pid} not in {found:?}"
    );
    let me = std::process::id();
    assert!(!found.contains(&me));
}

// ---------------------------------------------------------------------------------------------
// Campaigns and the bench binary.

/// A plain campaign written by `rdm-bench generate --dest`, aged past the cache's racy window.
struct Campaign {
    dir: PathBuf,
    files: u64,
}

impl Campaign {
    fn new(nodes: u32, history: u32) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("rdm-seams-")
            .tempdir()
            .expect("a temp dir")
            .keep();
        let made = Command::new(env!("CARGO_BIN_EXE_rdm-bench"))
            .env("RDM_BENCH_HOME", &dir)
            .args(["generate", "--nodes", &nodes.to_string()])
            .args(["--history", &history.to_string(), "--dest"])
            .arg(dir.join("c"))
            .output()
            .expect("the bench binary runs");
        assert!(made.status.success(), "{made:?}");
        let files = String::from_utf8_lossy(&made.stdout)
            .split_whitespace()
            .find_map(|w| w.strip_prefix("files=").and_then(|n| n.parse().ok()))
            .expect("generate prints files=N");
        std::thread::sleep(AGE);
        Self {
            dir: dir.join("c"),
            files,
        }
    }

    fn open(&self, fs: &Arc<CountingFs>) -> CachedCampaign {
        let options = Options {
            fs: Arc::clone(fs) as Arc<dyn Fs + Send + Sync>,
            ..Options::default()
        };
        let slug = Name::parse(SLUG).expect("a valid name");
        CachedCampaign::open(&self.dir, &slug, options).expect("opens cold")
    }

    /// One `rdm-bench cell` on this campaign, parsed.
    fn cell(&self, name: &str, extra: &[&str]) -> Cell {
        let out = Command::new(env!("CARGO_BIN_EXE_rdm-bench"))
            .env("RDM_BENCH_HOME", self.dir.parent().expect("a parent"))
            .args(["cell", "--cell", name, "--campaign"])
            .arg(&self.dir)
            .args(extra)
            .output()
            .expect("the bench binary runs");
        Cell::parse(name, &out)
    }
}

impl Drop for Campaign {
    fn drop(&mut self) {
        if let Some(home) = self.dir.parent() {
            let _ = std::fs::remove_dir_all(home);
        }
    }
}

/// What a cell printed: its syscall rows and its span rows.
struct Cell {
    syscalls: BTreeMap<String, (u64, u64)>,
    /// `(track, stage)` to `(hits, inclusive_ns, exclusive_ns)`, summed over sites.
    spans: BTreeMap<(u8, String), (u64, u64, u64)>,
}

impl Cell {
    fn parse(name: &str, out: &Output) -> Self {
        assert!(out.status.success(), "cell {name} failed: {out:?}");
        let mut cell = Self {
            syscalls: BTreeMap::new(),
            spans: BTreeMap::new(),
        };
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if let Some(rest) = line.strip_prefix("syscall=") {
                let mut words = rest.split_whitespace();
                let method = words.next().expect("a method").to_owned();
                let mut number = |key: &str| -> u64 {
                    words
                        .next()
                        .and_then(|w| w.strip_prefix(key))
                        .and_then(|n| n.parse().ok())
                        .unwrap_or_else(|| panic!("{key} in {line}"))
                };
                let (calls, ns) = (number("calls="), number("ns="));
                cell.syscalls.insert(method, (calls, ns));
            } else if let Some(rest) = line.strip_prefix("span=") {
                let f: Vec<&str> = rest.split('|').collect();
                let number = |i: usize| -> u64 { f[i].parse().expect("a number in a span row") };
                let at = cell
                    .spans
                    .entry((f[0].parse().expect("a track"), f[1].to_owned()))
                    .or_default();
                at.0 += number(4);
                at.1 += number(5);
                at.2 += number(6);
            }
        }
        cell
    }

    fn excl(&self, stage: &str) -> u64 {
        self.spans
            .iter()
            .filter(|((_, s), _)| s == stage)
            .map(|(_, v)| v.2)
            .sum()
    }
}

/// The `(file, name, track)` triples of the engine's site list, read from its source: one list for
/// `seams.rs` and `seams.py` both.
fn expected_sites() -> Vec<(String, String, String)> {
    let text = include_str!("../../rdm-engine/src/span_sites.rs");
    let start = text.find("const EXPECTED").expect("the site list");
    text[start..]
        .lines()
        .skip(1)
        .take_while(|l| !l.trim_start().starts_with("];"))
        .filter(|l| l.trim_start().starts_with("(\""))
        .map(|l| {
            let parts: Vec<&str> = l.split('"').collect();
            (
                parts[1].to_owned(),
                parts[3].to_owned(),
                parts[5].to_owned(),
            )
        })
        .collect()
}

/// The track number of a track constant of `rdm_engine::span`.
fn track_number(name: &str) -> u8 {
    match name {
        "CALL" => rdm_engine::span::CALL,
        "IO" => rdm_engine::span::IO,
        "COMPUTE" => rdm_engine::span::COMPUTE,
        other => panic!("{other} is not a track of rdm_engine::span"),
    }
}

// ---------------------------------------------------------------------------------------------
// G3 end to end.

/// What `reads` warm reads of `campaign` through a `CountingFs` with `delay` planted on `stat`
/// leave in the profiler: the blocks by name (`hits`, `exclusive_ns`) and the stat calls counted.
fn warm_reads(
    campaign: &Campaign,
    delay: Duration,
    reads: u32,
) -> (BTreeMap<String, (u64, u64)>, u64) {
    let fs = Arc::new(CountingFs::new().with_stat_delay(delay));
    let mut handle = campaign.open(&fs);
    handle.read().expect("a warm read");
    stichotrope::reset();
    fs.reset();
    for _ in 0..reads {
        black_box(handle.read().expect("a warm read"));
    }
    let results = stichotrope::take();
    let reads_made = fs
        .snapshot()
        .rows()
        .iter()
        .find_map(|(name, c)| (*name == "read").then_some(c.calls));
    assert_eq!(reads_made, Some(0), "a warm read reads no file");
    let mut blocks: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for block in &results.blocks {
        let at = blocks.entry(block.name.to_owned()).or_default();
        at.0 += block.hits;
        at.1 += block.exclusive_ns;
    }
    (blocks, fs.snapshot().stat.calls)
}

#[test]
fn planted_stat_delay_lands_in_load_file_stat() {
    let _turn = serial();
    let delay = Duration::from_nanos(PLANTED_NS);
    let reads = 3;
    let mut grown = Vec::new();
    for (nodes, history) in [(160, 1), (160, 10)] {
        let campaign = Campaign::new(nodes, history);
        // The counts first: they are exact, and need no check.
        let (base, base_calls) = warm_reads(&campaign, Duration::ZERO, reads);
        assert_eq!(
            base_calls,
            u64::from(reads) * campaign.files,
            "a warm read stats every file once"
        );
        assert_eq!(
            base.get("load_file.stat").map(|b| b.0),
            Some(base_calls),
            "the block's hits are the stat calls CountingFs counted"
        );
        // What follows is timed: a stat's own cost is measured again, with the builders checked.
        start_up();
        let (base, _) = warm_reads(&campaign, Duration::ZERO, reads);
        let (planted, calls) = warm_reads(&campaign, delay, reads);
        assert_eq!(calls, base_calls);
        assert_eq!(planted["load_file.stat"].0, calls);

        // The base cost of a stat, per call, is taken from the run without the delay.
        let per_call = base["load_file.stat"].1 as f64 / base_calls as f64;
        let expected = calls as f64 * PLANTED_NS as f64;
        let grew = planted["load_file.stat"].1 as f64 - calls as f64 * per_call;
        println!(
            "planted {nodes}x{history}: {calls} stats, load_file.stat grew {grew:.0} ns, planted {expected:.0} ns ({:+.2}%)",
            100.0 * (grew - expected) / expected
        );
        assert!(
            (grew - expected).abs() <= TOLERANCE * expected,
            "{nodes}x{history}: load_file.stat grew by {grew} ns, the planted delay is {expected} ns"
        );
        for (name, (_, ns)) in &planted {
            if name != "load_file.stat" {
                let moved = *ns as f64 - base.get(name).map_or(0, |b| b.1) as f64;
                assert!(
                    moved.abs() <= TOLERANCE * expected,
                    "{nodes}x{history}: {name} moved by {moved} ns; the delay belongs to load_file.stat"
                );
            }
        }
        grown.push((grew, calls as f64));
    }
    // In proportion to the calls: the growth per call is the same at both sizes.
    let (a, b) = (grown[0].0 / grown[0].1, grown[1].0 / grown[1].1);
    assert!(
        (a - b).abs() <= TOLERANCE * a,
        "growth per stat call differs between sizes: {a} and {b} ns"
    );
}

#[test]
fn every_listed_stage_has_a_block() {
    let _turn = serial();
    let read = Campaign::new(160, 1);
    let mut seen: BTreeMap<String, u8> = BTreeMap::new();
    let mut note = |cell: &Cell| {
        for (track, stage) in cell.spans.keys() {
            let was = seen.insert(stage.clone(), *track);
            assert!(
                was.is_none_or(|t| t == *track),
                "{stage} is on two tracks: {was:?} and {track}"
            );
        }
    };
    let args = ["--warmup", "0", "--k", "2"];
    // The read cells first: a write leaves files too young for a warm cell's first read.
    for name in [
        "cold_open",
        "warm_read_nochange",
        "single_node_read",
        "diagnostics",
        "tree_rev",
    ] {
        note(&read.cell(name, &args));
    }
    for name in [
        "write_create_process",
        "write_replace_process",
        "write_move_process",
        "write_comment_process",
        "write_delete_subtree_10_process",
        "write_batch_10_process",
    ] {
        // A write cell reuses its operation ids: each needs a campaign no other cell wrote to.
        note(&Campaign::new(160, 1).cell(name, &args));
    }
    // No cell recovers: `recover` is its own entry point.
    let fs = Arc::new(CountingFs::new());
    let mut handle = read.open(&fs);
    stichotrope::reset();
    handle.recover().expect("recovers");
    for block in stichotrope::take().blocks {
        seen.insert(block.name.to_owned(), block.track);
    }

    for (_, name, track) in expected_sites() {
        assert_eq!(
            seen.get(&name),
            Some(&track_number(&track)),
            "the listed stage {name} (track {track}) has no block after a read, a write and a recovery"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// The controls, in process and through the bench's own control cells.

#[test]
fn positive_control_recovers_the_planted_delay() {
    let _turn = serial();
    start_up();
    let campaign = Campaign::new(160, 10);
    let args = ["--warmup", "1", "--k", "5"];
    let base = campaign.cell("warm_read_nochange", &args);
    let planted = campaign.cell("control_planted_stat", &args);

    let calls = planted.syscalls["stat"].0;
    assert_eq!(calls, base.syscalls["stat"].0, "the delay changes no count");
    let expected = calls as f64 * PLANTED_NS as f64;
    let per_call = |c: &Cell| c.syscalls["stat"].1 as f64 / calls as f64;
    let in_fs = planted.syscalls["stat"].1 as f64 - calls as f64 * per_call(&base);
    let in_span = planted.excl("load_file.stat") as f64 - base.excl("load_file.stat") as f64;
    for (what, grew) in [("CountingFs stat", in_fs), ("load_file.stat", in_span)] {
        println!(
            "positive control: {what} grew {grew:.0} ns for {calls} stats, expected {expected:.0} ns ({:+.2}%)",
            100.0 * (grew - expected) / expected
        );
        assert!(
            (grew - expected).abs() <= TOLERANCE * expected,
            "{what} grew by {grew} ns for {calls} stats, +50 us each is {expected} ns"
        );
    }
}

#[test]
fn closure_control_sums_to_the_root() {
    let _turn = serial();
    start_up();
    let campaign = Campaign::new(160, 1);
    // Closure is per thread: each thread runs alone between two takes, so its window is its own.
    for _ in 0..2 {
        let fs = Arc::new(CountingFs::new());
        stichotrope::reset();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut handle = campaign.open(&fs);
                for _ in 0..3 {
                    black_box(handle.read().expect("a warm read"));
                }
            });
        });
        let results = stichotrope::take();
        let exclusive: u64 = results.blocks.iter().map(|b| b.exclusive_ns).sum();
        let roots: u64 = results
            .blocks
            .iter()
            .filter(|b| b.name == "cached.open" || b.name == "cached.read")
            .map(|b| b.inclusive_ns)
            .sum();
        assert!(roots > 0, "the roots recorded nothing");
        let gap = (exclusive as f64 - roots as f64).abs() / roots as f64;
        println!(
            "closure: exclusive {exclusive} ns, roots {roots} ns, gap {:.4}%",
            100.0 * gap
        );
        assert!(
            gap <= TOLERANCE,
            "exclusive times sum to {exclusive} ns, the roots' inclusive time is {roots} ns"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Timed, run by hand: the cost of a block, and where the profile-on overhead sits.

/// The median of `values`.
fn median(values: &[f64]) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// A 95% percentile interval of the median of `values`, by resampling them (a pair is a unit).
fn bootstrap_median(values: &[f64]) -> (f64, f64) {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut medians: Vec<f64> = (0..10_000)
        .map(|_| {
            let sample: Vec<f64> = (0..values.len())
                .map(|_| values[(next() % values.len() as u64) as usize])
                .collect();
            median(&sample)
        })
        .collect();
    medians.sort_by(f64::total_cmp);
    (medians[250], medians[9_749])
}

/// Open + close of one block, in ns, by batches of a million: a flat block, a block inside another,
/// a block with bytes, and a block of a track that is switched off. Run in release:
/// `cargo test --release -p rdm-bench --features profile --test seams open_close_cost_ns -- --ignored --nocapture`.
#[test]
#[ignore = "timed: run by hand in release"]
fn open_close_cost_ns() {
    let _turn = serial();
    start_up();
    const BATCH: u64 = 1_000_000;
    const BATCHES: usize = 11;

    fn per_pair(mut body: impl FnMut(u64)) -> Vec<f64> {
        (0..BATCHES)
            .map(|_| {
                let started = Instant::now();
                for i in 0..BATCH {
                    body(i);
                }
                started.elapsed().as_nanos() as f64 / BATCH as f64
            })
            .collect()
    }
    let empty = per_pair(|i| {
        black_box(i);
    });
    let flat = per_pair(|i| {
        stichotrope::block!(1, "seams.flat");
        black_box(i);
    });
    let nested = {
        stichotrope::block!(0, "seams.parent");
        per_pair(|i| {
            stichotrope::block!(1, "seams.child");
            black_box(i);
        })
    };
    let bytes = per_pair(|i| {
        stichotrope::block!(1, "seams.bytes", bytes = 8);
        black_box(i);
    });
    stichotrope::set_track_enabled(6, false);
    let off = per_pair(|i| {
        stichotrope::block!(6, "seams.off");
        black_box(i);
    });
    let base = median(&empty);
    println!("open_close_pairs_per_row={}", BATCH * BATCHES as u64);
    println!("empty_loop_ns={base:.2}");
    for (name, times) in [
        ("flat", &flat),
        ("nested", &nested),
        ("bytes", &bytes),
        ("track_off", &off),
    ] {
        let net: Vec<f64> = times.iter().map(|t| t - base).collect();
        println!(
            "open_close_ns {name}: median {:.2} min {:.2} max {:.2}",
            median(&net),
            net.iter().copied().fold(f64::INFINITY, f64::min),
            net.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        );
    }
    let _ = stichotrope::take();
    assert!(median(&flat) > base, "a block costs something");
}

/// The warm read of the negative control, in process on the profile-on build, with the tracks
/// switched through the runtime mask: all on, track 0 only, all off. ABBA by rounds; the ratio of
/// each against all-off with a bootstrap interval over rounds, and the spans per read each track
/// holds. Run in release: `cargo test --release -p rdm-bench --features profile --test seams
/// overhead_by_track -- --ignored --nocapture`.
#[test]
#[ignore = "timed: run by hand in release"]
fn overhead_by_track() {
    let _turn = serial();
    start_up();
    let campaign = Campaign::new(500, 1);
    let fs = Arc::new(CountingFs::new());
    let mut handle = campaign.open(&fs);
    handle.read().expect("a warm read");
    const READS: u32 = 100;
    const ROUNDS: usize = 24;
    // The tracks of each configuration that record.
    let configs: [(&str, &[u8]); 3] = [
        ("all_on", &[0, 1, 2]),
        ("track0_only", &[0]),
        ("all_off", &[]),
    ];

    let mut per_read = [Vec::new(), Vec::new(), Vec::new()];
    let mut hits: [BTreeMap<(u8, String), u64>; 3] = Default::default();
    for _ in 0..8 {
        black_box(handle.read().expect("a warm read"));
    }
    for round in 0..ROUNDS {
        let order: Vec<usize> = if round % 2 == 0 {
            vec![0, 1, 2]
        } else {
            vec![2, 1, 0]
        };
        for which in order {
            for track in 0..3 {
                stichotrope::set_track_enabled(track, configs[which].1.contains(&track));
            }
            stichotrope::reset();
            let started = Instant::now();
            for _ in 0..READS {
                black_box(handle.read().expect("a warm read"));
            }
            per_read[which].push(started.elapsed().as_nanos() as f64 / f64::from(READS));
            let results = stichotrope::take();
            hits[which].clear();
            for block in results.blocks {
                *hits[which]
                    .entry((block.track, block.name.to_owned()))
                    .or_default() += block.hits;
            }
        }
    }
    for track in 0..3 {
        stichotrope::set_track_enabled(track, true);
    }

    assert!(hits[2].is_empty(), "all off records nothing: {:?}", hits[2]);
    assert!(
        hits[1].keys().all(|(t, _)| *t == 0),
        "track 0 only records track 0"
    );
    assert!(
        hits[0].keys().any(|(t, _)| *t == 1),
        "all on records the I/O track"
    );

    println!(
        "files={} reads_per_batch={READS} rounds={ROUNDS}",
        campaign.files
    );
    for (i, (name, _)) in configs.iter().enumerate() {
        println!("per_read_ns {name}: median {:.0}", median(&per_read[i]));
    }
    for (label, a, b) in [
        ("all_on / all_off", 0, 2),
        ("track0_only / all_off", 1, 2),
        ("all_on / track0_only", 0, 1),
    ] {
        let ratios: Vec<f64> = per_read[a]
            .iter()
            .zip(&per_read[b])
            .map(|(x, y)| x / y)
            .collect();
        let (lo, hi) = bootstrap_median(&ratios);
        println!(
            "ratio {label}: median {:.4} ci95 [{lo:.4}, {hi:.4}]",
            median(&ratios)
        );
    }
    for (i, (name, _)) in configs.iter().enumerate().take(2) {
        for ((track, stage), n) in &hits[i] {
            println!(
                "spans_per_read {name} track {track} {stage}: {:.2}",
                *n as f64 / f64::from(READS)
            );
        }
    }
}
