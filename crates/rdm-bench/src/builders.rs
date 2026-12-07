//! The process scan of the start-up check: whether our own builders (`cargo`, `rustc`, `rdm-bench generate`)
//! run on this machine. One copy, included by `matrix.rs` (the matrix refuses to start while they run) and
//! by `tests/seams.rs` (so do the seam tests), through `#[path]`. Owner: `bench_sessions`.
//!
//! Load never refuses: it is a covariate (Eliott, 2026-12-07).

use std::collections::BTreeMap;
use std::process::Command;

/// One process of the machine, as the start-up check sees it.
#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    /// The command's basename.
    pub name: String,
    /// The arguments, read only for `rdm-bench`.
    pub args: String,
}

/// What `refuse_if_builders` lets through: the load to record.
#[derive(Debug, PartialEq)]
pub struct StartUp {
    pub load_avg_1m: Option<f64>,
}

/// A process name as compared: lower case, without `.exe`, so the Windows and Unix listings agree.
pub fn normal(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_owned()
}

fn is_bench(name: &str) -> bool {
    name == "rdm-bench"
}

/// The processes of the machine, by the platform's own listing. A listing that fails is an error,
/// never an empty list: the check refuses rather than pass blind.
pub fn scan() -> Result<Vec<Proc>, String> {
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

#[cfg(any(windows, test))]
/// Parses `pid,ppid,name,commandline` lines (the command line may hold commas).
pub fn parse_windows(listing: &str) -> Vec<Proc> {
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
#[cfg(not(windows))]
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
pub fn builders_among(procs: &[Proc], me: u32) -> Vec<u32> {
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
pub fn refuse_if_builders(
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
