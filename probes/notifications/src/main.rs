//! Probe P6 and its Linux fix rerun, deleted once answered: does the raw `notify` backend of each OS (FSEvents,
//! inotify, `ReadDirectoryChangesW`) report every change the rdm store's read path depends on?
//!
//! One case per run: build the tree, start `notify::recommended_watcher` recursively on it (no
//! debouncer), wait until the watcher reports a canary write, apply the case with the real actor,
//! wait until no event arrived for a quiet window, wait a further tail, and print one Markdown
//! row per repeat. The instrument must not lose or invent an event: every message is counted,
//! the channel is unbounded and filled by the backend's own thread, so a loss seen here is the
//! backend's, not the consumer's.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use notify::event::ModifyKind;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

/// No event for this long means the burst is over.
const QUIET: Duration = Duration::from_secs(2);
/// Events arriving after "settled" are reported as late.
const TAIL: Duration = Duration::from_secs(3);
/// Hard cap on the settle wait of the 16 000 burst.
const CAP_BIG: Duration = Duration::from_secs(60);
/// Hard cap on the settle wait of every other case.
const CAP_SMALL: Duration = Duration::from_secs(20);
/// How long the canary may take to be reported before the instrument is declared failed.
const CANARY_WAIT: Duration = Duration::from_secs(10);
/// Directories the files of a burst are spread over.
const DIRS: usize = 64;
/// Files per new directory in the "added inside a new directory" kind.
const PER_NEW_DIR: usize = 8;
/// Files each of rename-over and in-place touches.
const SMALL_FILES: usize = 20;
/// Trials of each same-tick phase.
const TRIALS: usize = 1000;
/// Longest the reactive phase waits for the first edit's event before it goes on.
const FIRST_EVENT_WAIT: Duration = Duration::from_millis(500);
/// Longest the reactive phase may run in all.
const REACTIVE_BUDGET: Duration = Duration::from_secs(60);
/// Name prefix of the temporary files of rename-over; their events are not "spurious".
const TMP_PREFIX: &str = ".p6tmp-";
/// The liveness file; never counted.
const CANARY: &str = ".p6canary";

/// The cases of the question.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Case {
    Checkout10,
    Checkout1000,
    Checkout16000,
    RenameOver,
    InPlace,
    SameTick,
    Flood,
}

impl Case {
    const ALL: [Self; 6] = [
        Self::Checkout10,
        Self::Checkout1000,
        Self::Checkout16000,
        Self::RenameOver,
        Self::InPlace,
        Self::SameTick,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Checkout10 => "checkout_10",
            Self::Checkout1000 => "checkout_1000",
            Self::Checkout16000 => "checkout_16000",
            Self::RenameOver => "rename_over",
            Self::InPlace => "in_place",
            Self::SameTick => "same_tick",
            Self::Flood => "flood",
        }
    }

    /// Files changed by the `git checkout` of a burst case.
    const fn burst(self) -> Option<usize> {
        match self {
            Self::Checkout10 => Some(10),
            Self::Checkout1000 => Some(1000),
            Self::Checkout16000 => Some(16_000),
            Self::RenameOver | Self::InPlace | Self::SameTick | Self::Flood => None,
        }
    }

    const fn cap(self) -> Duration {
        match self {
            Self::Checkout16000 | Self::Flood => CAP_BIG,
            Self::Checkout10
            | Self::Checkout1000
            | Self::RenameOver
            | Self::InPlace
            | Self::SameTick => CAP_SMALL,
        }
    }
}

/// Which of the two sessions' arms a run uses: the fix off is the baseline's consumer, the fix on
/// watches each newly reported directory and lists it once.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fix {
    Off,
    On,
}

impl Fix {
    const fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }
}

/// What a run changes besides the case: the fix and the consumer's per-event delay.
#[derive(Clone, Copy)]
struct Opts {
    fix: Fix,
    delay: Duration,
}

/// The flood writer: `threads` writers create `files` files of `namelen`-character names.
struct FloodArgs {
    threads: usize,
    files: usize,
    namelen: usize,
}

struct Args {
    cases: Vec<Case>,
    fixes: Vec<Fix>,
    delay: Duration,
    flood: FloodArgs,
    repeat: usize,
    root: PathBuf,
    host: String,
}

fn parse_args() -> Result<Args, String> {
    let mut cases = Case::ALL.to_vec();
    let mut repeat = 3_usize;
    let mut fixes = vec![Fix::Off, Fix::On];
    let mut delay = Duration::ZERO;
    let mut flood = FloodArgs {
        threads: 4,
        files: 20_000,
        namelen: 100,
    };
    let mut root = std::env::temp_dir();
    let mut host = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| String::from("unknown"));
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--case" if value == "all" => cases = Case::ALL.to_vec(),
            "--case" => {
                let case = Case::ALL
                    .iter()
                    .chain([&Case::Flood])
                    .find(|c| c.name() == value)
                    .ok_or_else(|| format!("unknown case {value}"))?;
                cases = vec![*case];
            }
            "--repeat" => repeat = value.parse().map_err(|e| format!("--repeat: {e}"))?,
            "--fix" => {
                fixes = match value.as_str() {
                    "on" => vec![Fix::On],
                    "off" => vec![Fix::Off],
                    "both" => vec![Fix::Off, Fix::On],
                    _ => return Err(format!("--fix {value}")),
                };
            }
            "--delay-us" => {
                delay =
                    Duration::from_micros(value.parse().map_err(|e| format!("--delay-us: {e}"))?);
            }
            "--threads" => flood.threads = value.parse().map_err(|e| format!("--threads: {e}"))?,
            "--files" => flood.files = value.parse().map_err(|e| format!("--files: {e}"))?,
            "--namelen" => flood.namelen = value.parse().map_err(|e| format!("--namelen: {e}"))?,
            "--root" => root = PathBuf::from(value),
            "--host" => host = value,
            _ => return Err(format!("unknown flag {flag}")),
        }
    }
    let root = std::path::absolute(&root).map_err(|e| format!("--root: {e}"))?;
    Ok(Args {
        cases,
        fixes,
        delay,
        flood,
        repeat,
        root,
        host,
    })
}

/// A path as compared: on Windows the verbatim prefix is dropped and case is folded.
fn norm(p: &Path) -> PathBuf {
    if cfg!(windows) {
        let s = p.to_string_lossy().to_lowercase();
        PathBuf::from(s.trim_start_matches(r"\\?\"))
    } else {
        p.to_path_buf()
    }
}

/// `root/a/b` from a git path `a/b`, component by component (verbatim paths keep `/` as is).
fn rel_join(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |p, c| p.join(c))
}

fn clip(s: String) -> String {
    s.replace(['|', '\n'], " ").chars().take(100).collect()
}

/// A scratch directory that is removed when the case ends, whatever the outcome.
struct Scratch(PathBuf);

impl Scratch {
    fn new(root: &Path, case: Case, rep: usize) -> Result<Self, String> {
        let dir = root.join(format!("p6-{}-{}-{rep}", case.name(), std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| format!("scratch {}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            eprintln!("could not remove {}: {e}", self.0.display());
        }
    }
}

type Message = (Instant, notify::Result<notify::Event>);

/// A live recursive watch. Dropping it stops the backend.
struct Watch {
    /// The canonical, normalised watched root: what every reported path is compared against.
    root: PathBuf,
    rx: Receiver<Message>,
    live_since: Instant,
    fix: Fix,
    /// Behind a cell so that the consumer can add a watch while it reads events.
    watcher: RefCell<RecommendedWatcher>,
}

/// Everything the watcher reported that counts: inside the tree, outside `.git`, not Access.
#[derive(Default)]
struct Tally {
    hits: Vec<(Instant, PathBuf)>,
    flags: Vec<String>,
    messages: usize,
}

impl Tally {
    /// The fix: put a watch on the newly reported directory, then list it once and record every
    /// entry as reported, so that what was written before the watch existed is not lost. Entries
    /// created after the watch are reported by the backend. Subdirectories are walked the same way.
    fn watch_then_list(&mut self, w: &Watch, at: Instant, dir: &Path) {
        if let Err(e) = w.watcher.borrow_mut().watch(dir, RecursiveMode::Recursive) {
            self.flags
                .push(clip(format!("fix watch {}: {e}", dir.display())));
        }
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            let Ok(entries) = fs::read_dir(&d) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = norm(&entry.path());
                if p.is_dir() {
                    stack.push(p.clone());
                }
                self.hits.push((at, p));
            }
        }
    }
    fn absorb(&mut self, w: &Watch, at: Instant, res: notify::Result<notify::Event>) {
        if at < w.live_since {
            return;
        }
        self.messages += 1;
        match res {
            Err(e) => self.flags.push(clip(format!("error: {e}"))),
            Ok(ev) => {
                if ev.need_rescan() {
                    let info = ev.info().unwrap_or("no info");
                    self.flags.push(clip(format!("rescan: {info}")));
                }
                if matches!(ev.kind, EventKind::Access(_)) {
                    return;
                }
                let new_dir = matches!(
                    ev.kind,
                    EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(_))
                );
                for p in &ev.paths {
                    let p = norm(p);
                    if !counts(w, &p) {
                        continue;
                    }
                    if new_dir && w.fix == Fix::On && p.is_dir() {
                        self.watch_then_list(w, at, &p);
                    }
                    self.hits.push((at, p));
                }
            }
        }
    }
}

/// Whether a reported path counts: inside the tree, outside `.git`, not the canary.
fn counts(w: &Watch, p: &Path) -> bool {
    let top = p
        .strip_prefix(&w.root)
        .ok()
        .and_then(|r| r.components().next());
    top.is_some_and(|c| c.as_os_str() != ".git") && p.file_name().is_none_or(|n| n != CANARY)
}

/// Where the settle wait ended.
struct Settled {
    took: Duration,
    capped: bool,
    hits_end: usize,
    flags_end: usize,
}

/// Absorbs messages until none arrived for `quiet`, or `cap` has passed.
fn watch_until_settled(w: &Watch, t: &mut Tally, quiet: Duration, cap: Duration) -> Settled {
    let start = Instant::now();
    let mut last = start;
    let mut capped = false;
    loop {
        let now = Instant::now();
        let by_cap = (start + cap).saturating_duration_since(now);
        let by_quiet = (last + quiet).saturating_duration_since(now);
        if by_cap.is_zero() {
            capped = true;
            break;
        }
        if by_quiet.is_zero() {
            break;
        }
        match w.rx.recv_timeout(by_quiet.min(by_cap)) {
            Ok((at, res)) => {
                last = Instant::now();
                t.absorb(w, at, res);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Settled {
        took: start.elapsed(),
        capped,
        hits_end: t.hits.len(),
        flags_end: t.flags.len(),
    }
}

/// Absorbs messages for exactly `span` (the tail after "settled").
fn drain_for(w: &Watch, t: &mut Tally, span: Duration) {
    let end = Instant::now() + span;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match w.rx.recv_timeout(left) {
            Ok((at, res)) => t.absorb(w, at, res),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Starts the watch on `canon` and waits until it reports a canary write, so that the action
/// that follows is certain to be seen by a live backend.
fn start_watch(canon: &Path, opts: Opts) -> Result<Watch, String> {
    let (tx, rx) = mpsc::channel::<Message>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        // Tagged with the time of arrival, so that history delivered after start is told apart.
        let at = Instant::now();
        if !opts.delay.is_zero() {
            // A slow consumer: the backend's thread is busy while the kernel keeps queueing.
            std::thread::sleep(opts.delay);
        }
        let _ = tx.send((at, res));
    })
    .map_err(|e| format!("watcher: {e}"))?;
    watcher
        .watch(canon, RecursiveMode::Recursive)
        .map_err(|e| format!("watch {}: {e}", canon.display()))?;
    let mut w = Watch {
        root: norm(canon),
        rx,
        live_since: Instant::now(),
        fix: opts.fix,
        watcher: RefCell::new(watcher),
    };
    let canary = canon.join(CANARY);
    let deadline = Instant::now() + CANARY_WAIT;
    let mut live = false;
    let mut n = 0_u32;
    while !live && Instant::now() < deadline {
        fs::write(&canary, n.to_string()).map_err(|e| format!("canary: {e}"))?;
        n += 1;
        let until = Instant::now() + Duration::from_millis(250);
        while !live {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            if let Ok((_, Ok(ev))) = w.rx.recv_timeout(left) {
                live = !matches!(ev.kind, EventKind::Access(_))
                    && ev
                        .paths
                        .iter()
                        .any(|p| p.file_name().is_some_and(|f| f == CANARY));
            }
        }
    }
    if !live {
        return Err(String::from(
            "the canary was never reported: the watcher is not live",
        ));
    }
    // Let the canary's own trailing events pass, then discard everything that arrived so far.
    let mut sink = Tally::default();
    drain_for(&w, &mut sink, Duration::from_millis(500));
    w.live_since = Instant::now();
    Ok(w)
}

/// Settle, wait the tail, and return where the settle ended.
fn observe(w: &Watch, t: &mut Tally, cap: Duration) -> Settled {
    let s = watch_until_settled(w, t, QUIET, cap);
    drain_for(w, t, TAIL);
    s
}

/// One row of the table.
struct Outcome {
    changed: usize,
    missed: usize,
    spurious: usize,
    flags: Vec<String>,
    late: usize,
    took: Duration,
    capped: bool,
    notes: String,
}

type Truth = BTreeMap<PathBuf, &'static str>;

/// Truth against reported. Spurious: reported, not in truth, not a temp name, not a directory
/// above a truth path. Late: first reported in the tail.
fn score(truth: &Truth, t: &Tally, s: &Settled) -> Outcome {
    let before: BTreeSet<&PathBuf> = t.hits.iter().take(s.hits_end).map(|(_, p)| p).collect();
    let tail: BTreeSet<&PathBuf> = t
        .hits
        .iter()
        .skip(s.hits_end)
        .map(|(_, p)| p)
        .filter(|p| !before.contains(*p))
        .collect();
    let above: BTreeSet<&Path> = truth.keys().flat_map(|p| p.ancestors().skip(1)).collect();
    let is_temp = |p: &Path| {
        p.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(TMP_PREFIX))
    };
    let spurious = before
        .iter()
        .filter(|p| !truth.contains_key(**p) && !above.contains(p.as_path()) && !is_temp(p))
        .count();
    // (in truth, missed, missed but under a directory that was itself reported)
    let mut per_kind: BTreeMap<&str, (usize, usize, usize)> = BTreeMap::new();
    let mut missed = 0;
    for (path, kind) in truth {
        let e = per_kind.entry(kind).or_default();
        e.0 += 1;
        if !before.contains(path) {
            missed += 1;
            e.1 += 1;
            if path
                .ancestors()
                .skip(1)
                .any(|a| before.contains(&a.to_path_buf()))
            {
                e.2 += 1;
            }
        }
    }
    let late_truth = truth.keys().filter(|p| tail.contains(*p)).count();
    let mix: Vec<String> = per_kind
        .iter()
        .map(|(k, v)| format!("{k}={}", v.0))
        .collect();
    let mut notes = format!(
        "events={}; late_truth={late_truth}; mix {}",
        t.messages,
        mix.join(" ")
    );
    if missed > 0 {
        let by_kind: Vec<String> = per_kind
            .iter()
            .filter(|(_, v)| v.1 > 0)
            .map(|(k, v)| format!("{k} {}/{} (under a reported dir {})", v.1, v.0, v.2))
            .collect();
        notes.push_str(&format!("; missed by kind: {}", by_kind.join(", ")));
    }
    let mut flags: Vec<String> = t.flags.iter().take(s.flags_end).cloned().collect();
    flags.extend(
        t.flags
            .iter()
            .skip(s.flags_end)
            .map(|f| format!("(tail) {f}")),
    );
    Outcome {
        changed: truth.len(),
        missed,
        spurious,
        flags,
        late: tail.len(),
        took: s.took,
        capped: s.capped,
        notes,
    }
}

fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .map_err(|e| format!("git {args:?}: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git {args:?}: {}", err.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn write_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    fs::write(path, content).map_err(|e| format!("write {}: {e}", path.display()))
}

/// Commit A with `n` files over up to 64 directories, then commit B changing `n` files in three
/// kinds: a half modified in place, a quarter deleted, the rest added inside new directories.
/// The tree is left at A. Returns both commits and the kind of each changed git path.
fn build_repo(
    repo: &Path,
    n: usize,
) -> Result<(String, String, BTreeMap<String, &'static str>), String> {
    git(repo, &["init", "-q"])?;
    let config = [
        ("core.autocrlf", "false"),
        ("core.fsmonitor", "false"),
        ("core.longpaths", "true"),
        ("core.untrackedCache", "false"),
        ("user.name", "p6"),
        ("user.email", "p6@example.invalid"),
        ("commit.gpgsign", "false"),
        ("gc.auto", "0"),
    ];
    for (k, v) in config {
        git(repo, &["config", k, v])?;
    }
    let modified = n / 2;
    let deleted = n / 4;
    let added = n - modified - deleted;
    let mut kinds: BTreeMap<String, &'static str> = BTreeMap::new();
    let name = |i: usize| format!("d{:02}/f{i:05}.txt", i % DIRS);
    for i in 0..n {
        write_file(&rel_join(repo, &name(i)), &format!("A {i}\n"))?;
        if i < modified {
            kinds.insert(name(i), "modify");
        } else if i < modified + deleted {
            kinds.insert(name(i), "delete");
        }
    }
    git(repo, &["add", "-A"])?;
    git(repo, &["commit", "-q", "-m", "A"])?;
    let a = git(repo, &["rev-parse", "HEAD"])?;
    for i in 0..modified {
        write_file(&rel_join(repo, &name(i)), &format!("B changed {i}\n"))?;
    }
    for i in modified..modified + deleted {
        fs::remove_file(rel_join(repo, &name(i))).map_err(|e| format!("rm: {e}"))?;
    }
    for j in 0..added {
        let rel = format!("new{:04}/g{j:05}.txt", j / PER_NEW_DIR);
        write_file(&rel_join(repo, &rel), &format!("B added {j}\n"))?;
        kinds.insert(rel, "add_in_new_dir");
    }
    git(repo, &["add", "-A"])?;
    git(repo, &["commit", "-q", "-m", "B"])?;
    let b = git(repo, &["rev-parse", "HEAD"])?;
    git(repo, &["checkout", "-q", &a])?;
    Ok((a, b, kinds))
}

fn run_burst(dir: &Path, n: usize, cap: Duration, opts: Opts) -> Result<Outcome, String> {
    let repo = dir.join("repo");
    fs::create_dir_all(&repo).map_err(|e| format!("mkdir: {e}"))?;
    let (a, b, kinds) = build_repo(&repo, n)?;
    let canon = fs::canonicalize(&repo).map_err(|e| format!("canonicalize: {e}"))?;
    let names = git(&repo, &["diff", "--no-renames", "--name-only", &a, &b])?;
    let mut truth = Truth::new();
    for line in names.lines() {
        let kind = kinds
            .get(line)
            .ok_or_else(|| format!("git diff names {line}, which the generator did not change"))?;
        truth.insert(norm(&rel_join(&canon, line)), *kind);
    }
    if truth.len() != n {
        return Err(format!(
            "ground truth has {} paths, expected {n}",
            truth.len()
        ));
    }
    let w = start_watch(&canon, opts)?;
    git(&repo, &["checkout", "-q", &b])?;
    let mut t = Tally::default();
    let s = observe(&w, &mut t, cap);
    Ok(score(&truth, &t, &s))
}

/// `count` files `d<k>/<prefix><i>.txt` holding `content`, over up to 64 directories.
fn seed(root: &Path, count: usize, prefix: &str, content: &str) -> Result<Vec<PathBuf>, String> {
    (0..count)
        .map(|i| {
            let p = rel_join(root, &format!("d{:02}/{prefix}{i:05}.txt", i % DIRS));
            write_file(&p, content).map(|()| p)
        })
        .collect()
}

/// The path the backend reports for `p`, which was made under `tree`: re-rooted on `canon`.
fn reported_name(tree: &Path, canon: &Path, p: &Path) -> PathBuf {
    norm(&canon.join(p.strip_prefix(tree).unwrap_or(p)))
}

/// The store's own pattern (`atomic_replace`): stage a temporary file under `.rdm/tmp/`, sync it,
/// rename it over the target; half the targets use a temporary file in the target's own
/// directory instead, which is what a simpler writer does.
fn run_rename_over(dir: &Path, opts: Opts) -> Result<Outcome, String> {
    let tree = dir.join("tree");
    let files = seed(&tree, SMALL_FILES, "n", "old\n")?;
    let store_tmp = tree.join(".rdm").join("tmp");
    fs::create_dir_all(&store_tmp).map_err(|e| format!("mkdir: {e}"))?;
    let canon = fs::canonicalize(&tree).map_err(|e| format!("canonicalize: {e}"))?;
    let w = start_watch(&canon, opts)?;
    let mut truth = Truth::new();
    for (i, target) in files.iter().enumerate() {
        let via_store = i % 2 == 0;
        let tmp_dir = if via_store {
            store_tmp.clone()
        } else {
            target
                .parent()
                .map_or_else(|| tree.clone(), Path::to_path_buf)
        };
        let tmp = tmp_dir.join(format!("{TMP_PREFIX}{i}"));
        let mut f = fs::File::create(&tmp).map_err(|e| format!("create tmp: {e}"))?;
        f.write_all(format!("new {i}\n").as_bytes())
            .map_err(|e| format!("write tmp: {e}"))?;
        f.sync_all().map_err(|e| format!("sync tmp: {e}"))?;
        drop(f);
        fs::rename(&tmp, target).map_err(|e| format!("rename: {e}"))?;
        let kind = if via_store {
            "rename_via_rdm_tmp"
        } else {
            "rename_via_same_dir"
        };
        truth.insert(reported_name(&tree, &canon, target), kind);
    }
    let mut t = Tally::default();
    let s = observe(&w, &mut t, CAP_SMALL);
    Ok(score(&truth, &t, &s))
}

/// Rewrites the first byte of an existing file without truncating it: same length, new content.
fn rewrite(path: &Path, byte: u8) -> Result<(), String> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    f.write_all(&[byte])
        .map_err(|e| format!("write {}: {e}", path.display()))
}

fn run_in_place(dir: &Path, opts: Opts) -> Result<Outcome, String> {
    let tree = dir.join("tree");
    let files = seed(&tree, SMALL_FILES, "p", &"a".repeat(64))?;
    let canon = fs::canonicalize(&tree).map_err(|e| format!("canonicalize: {e}"))?;
    let w = start_watch(&canon, opts)?;
    let mut truth = Truth::new();
    for p in &files {
        rewrite(p, b'b')?;
        truth.insert(reported_name(&tree, &canon, p), "in_place");
    }
    let mut t = Tally::default();
    let s = observe(&w, &mut t, CAP_SMALL);
    Ok(score(&truth, &t, &s))
}

/// `total / count` with one decimal, without a float.
fn tenths(total: usize, count: usize) -> String {
    let x = total * 10 / count.max(1);
    format!("{}.{}", x / 10, x % 10)
}

/// Absorbs messages until one reports `path`, or `span` passes.
fn wait_for(w: &Watch, t: &mut Tally, path: &Path, span: Duration) -> bool {
    let end = Instant::now() + span;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let Ok((at, res)) = w.rx.recv_timeout(left) else {
            return false;
        };
        let from = t.hits.len();
        t.absorb(w, at, res);
        if t.hits.iter().skip(from).any(|(_, p)| p == path) {
            return true;
        }
    }
}

/// Phase A: two edits of one file back to back, no wait; a trial is silent when its file got no
/// event at all, and the events per trial show coalescing. Phase B (reactive): the second edit
/// follows the first edit's event at once, so a consumer that re-reads after each event has just
/// seen a state that the second edit changes within the same timestamp tick; a trial is silent
/// when no event follows the second edit.
fn run_same_tick(dir: &Path, opts: Opts) -> Result<Outcome, String> {
    let tree = dir.join("tree");
    let a_files = seed(&tree, TRIALS, "a", "0")?;
    let b_files = seed(&tree, TRIALS, "b", "0")?;
    let canon = fs::canonicalize(&tree).map_err(|e| format!("canonicalize: {e}"))?;
    let w = start_watch(&canon, opts)?;

    let mut truth = Truth::new();
    for p in &a_files {
        rewrite(p, b'1')?;
        rewrite(p, b'2')?;
        truth.insert(reported_name(&tree, &canon, p), "same_tick_pair");
    }
    let mut ta = Tally::default();
    let sa = observe(&w, &mut ta, CAP_SMALL);
    let mut out = score(&truth, &ta, &sa);
    let mut per_file: HashMap<&PathBuf, usize> = HashMap::new();
    for (_, p) in ta.hits.iter().take(sa.hits_end) {
        *per_file.entry(p).or_default() += 1;
    }
    let counts: Vec<usize> = truth
        .keys()
        .map(|p| per_file.get(p).copied().unwrap_or(0))
        .collect();
    let lo = counts.iter().min().copied().unwrap_or(0);
    let hi = counts.iter().max().copied().unwrap_or(0);
    let mean = tenths(counts.iter().sum(), counts.len());
    out.notes
        .push_str(&format!("; A events/trial min={lo} mean={mean} max={hi}"));

    let mut tb = Tally::default();
    let started = Instant::now();
    let mut stamps: Vec<(PathBuf, Instant)> = Vec::new();
    let mut unseen = 0_usize;
    for p in &b_files {
        if started.elapsed() > REACTIVE_BUDGET {
            break;
        }
        rewrite(p, b'1')?;
        let key = reported_name(&tree, &canon, p);
        if !wait_for(&w, &mut tb, &key, FIRST_EVENT_WAIT) {
            unseen += 1;
        }
        let at = Instant::now();
        rewrite(p, b'2')?;
        stamps.push((key, at));
    }
    let sb = observe(&w, &mut tb, CAP_SMALL);
    let mut after: HashMap<&PathBuf, Vec<Instant>> = HashMap::new();
    for (at, p) in tb.hits.iter().take(sb.hits_end) {
        after.entry(p).or_default().push(*at);
    }
    let silent = stamps
        .iter()
        .filter(|(p, t2)| after.get(p).is_none_or(|v| v.iter().all(|at| at <= t2)))
        .count();
    out.notes.push_str(&format!(
        "; B trials={} first edit unseen in {}ms={unseen} silent after the second edit={silent}",
        stamps.len(),
        FIRST_EVENT_WAIT.as_millis()
    ));
    out.flags
        .extend(tb.flags.iter().map(|f| format!("(B) {f}")));
    let late_b: BTreeSet<&PathBuf> = tb.hits.iter().skip(sb.hits_end).map(|(_, p)| p).collect();
    out.late += late_b.len();
    out.capped |= sb.capped;
    out.took += sb.took;
    Ok(out)
}

/// The flood writer: the tree's directories exist before the watch; `threads` writers then create
/// `files` files as fast as they can. Reports the achieved rate; truth is every created path.
fn run_flood(dir: &Path, f: &FloodArgs, opts: Opts) -> Result<Outcome, String> {
    let tree = dir.join("tree");
    for k in 0..DIRS {
        fs::create_dir_all(tree.join(format!("d{k:02}"))).map_err(|e| format!("mkdir: {e}"))?;
    }
    let canon = fs::canonicalize(&tree).map_err(|e| format!("canonicalize: {e}"))?;
    let w = start_watch(&canon, opts)?;
    let pad = "x".repeat(f.namelen);
    let started = Instant::now();
    let per = f.files / f.threads.max(1);
    let made: Result<Vec<Vec<PathBuf>>, String> = std::thread::scope(|sc| {
        let handles: Vec<_> = (0..f.threads)
            .map(|t| {
                let tree = &tree;
                let pad = &pad;
                sc.spawn(move || -> Result<Vec<PathBuf>, String> {
                    let mut out = Vec::with_capacity(per);
                    for i in 0..per {
                        let name = format!("d{:02}/{pad}-{t}-{i:06}.txt", (t + i) % DIRS);
                        let p = rel_join(tree, &name);
                        fs::write(&p, b"x").map_err(|e| format!("write {}: {e}", p.display()))?;
                        out.push(p);
                    }
                    Ok(out)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().map_err(|_| String::from("writer panicked"))?)
            .collect()
    });
    let wrote = started.elapsed();
    let mut truth = Truth::new();
    let mut total = 0_usize;
    for p in made?.into_iter().flatten() {
        truth.insert(reported_name(&tree, &canon, &p), "flood_file");
        total += 1;
    }
    let mut t = Tally::default();
    let s = observe(&w, &mut t, CAP_BIG);
    let mut out = score(&truth, &t, &s);
    let rate = total * 1000 / usize::try_from(wrote.as_millis()).unwrap_or(1).max(1);
    out.notes.push_str(&format!(
        "; wrote {total} files in {}ms = {rate} files/s over {} threads, name {} chars, consumer delay {}us",
        wrote.as_millis(),
        f.threads,
        f.namelen,
        opts.delay.as_micros()
    ));
    Ok(out)
}

fn run_case(case: Case, args: &Args, rep: usize, opts: Opts) -> Result<Outcome, String> {
    let scratch = Scratch::new(&args.root, case, rep)?;
    match case {
        Case::Checkout10 | Case::Checkout1000 | Case::Checkout16000 => {
            run_burst(&scratch.0, case.burst().unwrap_or(0), case.cap(), opts)
        }
        Case::RenameOver => run_rename_over(&scratch.0, opts),
        Case::InPlace => run_in_place(&scratch.0, opts),
        Case::SameTick => run_same_tick(&scratch.0, opts),
        Case::Flood => run_flood(&scratch.0, &args.flood, opts),
    }
}

fn print_row(host: &str, case: Case, rep: usize, o: &Outcome) {
    let flags = o.flags.first().map_or_else(
        || String::from("none"),
        |first| format!("yes x{}: {first}", o.flags.len()),
    );
    let cap = if o.capped { " (cap hit)" } else { "" };
    println!(
        "| {host} | {} | {rep} | {} | {} | {} | {} | {flags} | {} | {:.1}{cap} | {} |",
        case.name(),
        o.changed,
        o.changed - o.missed,
        o.missed,
        o.spurious,
        o.late,
        o.took.as_secs_f64(),
        o.notes
    );
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("usage: --case <name|all> --repeat <n> --root <dir> --host <label>: {e}");
            return ExitCode::from(2);
        }
    };
    println!(
        "| host | case | rep | files changed | paths reported | missed | spurious | rescan/overflow | late | settle s | notes |"
    );
    println!("|:--|:--|--:|--:|--:|--:|--:|:--|--:|--:|:--|");
    for case in &args.cases {
        for rep in 1..=args.repeat {
            // Order of the two arms alternates with the repeat, so neither always runs first.
            let mut arms = args.fixes.clone();
            if rep % 2 == 0 {
                arms.reverse();
            }
            for fix in arms {
                let opts = Opts {
                    fix,
                    delay: args.delay,
                };
                let host = format!("{} fix={}", args.host, fix.name());
                match run_case(*case, &args, rep, opts) {
                    Ok(o) => print_row(&host, *case, rep, &o),
                    Err(e) => {
                        eprintln!("instrument failure in {} (repeat {rep}): {e}", case.name());
                        return ExitCode::FAILURE;
                    }
                }
            }
        }
    }
    ExitCode::SUCCESS
}
