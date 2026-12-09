//! Memory of the reader processes per OS, private pages summed and shared pages counted once.
//!
//! Linux: `Private_*` and `Pss` of `smaps_rollup`; the sum of `Pss` counts a shared page once.
//! macOS: `footprint -p` per process (its private footprint) plus the pages of the mapping that
//! are resident, once, from `mincore`. Windows: `PrivateUsage` per process plus the shared pages of
//! the view in the most-sharing reader's working set. On all three, the machine's available memory
//! before and during the window is the cross-check.

/// One sample of the readers' memory, in bytes.
#[derive(Default, Clone, Copy)]
pub struct Sample {
    pub private: u64,
    pub total_once: u64,
}

/// A reader process: its pid and where it mapped the snapshot.
pub struct Proc {
    pub pid: u32,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub base: usize,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub len: usize,
}

#[cfg(unix)]
fn resident_once(base: *mut u8, len: usize) -> u64 {
    // SAFETY: `sysconf` has no preconditions.
    let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096);
    let pages = len.div_ceil(page);
    let mut v = vec![0_u8; pages];
    // SAFETY: `base..base+len` is a live mapping of this process and `v` has one byte per page.
    let r = unsafe { libc::mincore(base.cast(), len, v.as_mut_ptr().cast()) };
    if r != 0 {
        return 0;
    }
    u64::try_from(v.iter().filter(|b| *b & 1 == 1).count() * page).unwrap_or(0)
}

/// Available memory of the machine in bytes.
#[must_use]
pub fn available() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let t = std::fs::read_to_string("/proc/meminfo").ok()?;
        let l = t.lines().find(|l| l.starts_with("MemAvailable:"))?;
        return Some(l.split_whitespace().nth(1)?.parse::<u64>().ok()? * 1024);
    }
    #[cfg(target_os = "macos")]
    {
        let o = std::process::Command::new("vm_stat").output().ok()?;
        let t = String::from_utf8_lossy(&o.stdout).into_owned();
        let page: u64 = t.split("page size of ").nth(1)?.split_whitespace().next()?.parse().ok()?;
        let get = |k: &str| -> u64 {
            t.lines()
                .find(|l| l.starts_with(k))
                .and_then(|l| l.split(':').nth(1))
                .and_then(|v| v.trim().trim_end_matches('.').parse().ok())
                .unwrap_or(0)
        };
        return Some((get("Pages free") + get("Pages inactive") + get("Pages speculative") + get("Pages purgeable")) * page);
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: an all-zero `MEMORYSTATUSEX` is valid; `dwLength` is set before the call.
        let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        m.dwLength = u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).ok()?;
        // SAFETY: `m` is a valid `MEMORYSTATUSEX` with its length set.
        return (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(m.ullAvailPhys);
    }
    #[allow(unreachable_code)]
    None
}

/// The load average over one minute, where the OS has one.
#[must_use]
pub fn load1() -> Option<f64> {
    #[cfg(unix)]
    {
        let mut l = [0.0_f64; 3];
        // SAFETY: `l` has room for the three samples requested.
        let n = unsafe { libc::getloadavg(l.as_mut_ptr(), 3) };
        return (n > 0).then(|| l[0]);
    }
    #[allow(unreachable_code)]
    None
}

/// Samples the memory of `procs`; `own` is the orchestrator's own mapping of the snapshot.
#[must_use]
pub fn sample(procs: &[Proc], own: (*mut u8, usize)) -> Sample {
    let _ = own;
    #[cfg(target_os = "linux")]
    {
        let (mut private, mut pss) = (0_u64, 0_u64);
        for p in procs {
            let Ok(t) = std::fs::read_to_string(format!("/proc/{}/smaps_rollup", p.pid)) else { continue };
            for l in t.lines() {
                let kb = |l: &str| l.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) * 1024;
                if l.starts_with("Private_Clean:") || l.starts_with("Private_Dirty:") {
                    private += kb(l);
                } else if l.starts_with("Pss:") {
                    pss += kb(l);
                }
            }
        }
        return Sample { private, total_once: pss };
    }
    #[cfg(target_os = "macos")]
    {
        let kids: Vec<_> = procs
            .iter()
            .filter_map(|p| {
                std::process::Command::new("footprint")
                    .args(["-p", &p.pid.to_string()])
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .ok()
            })
            .collect();
        let mut private = 0_u64;
        for k in kids {
            let Ok(o) = k.wait_with_output() else { continue };
            let t = String::from_utf8_lossy(&o.stdout).into_owned();
            let Some(rest) = t.split("Footprint: ").nth(1) else { continue };
            let mut it = rest.split_whitespace();
            let v: f64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            let unit = match it.next() {
                Some("GB") => 1e9,
                Some("MB") => 1e6,
                Some("KB") => 1e3,
                _ => 1.0,
            };
            // CAST: a footprint in bytes is well below 2^53, so the f64 product is exact enough.
            private += (v * unit) as u64;
        }
        return Sample { private, total_once: private + resident_once(own.0, own.1) };
    }
    #[cfg(windows)]
    {
        return win::sample(procs);
    }
    #[allow(unreachable_code)]
    Sample::default()
}

#[cfg(windows)]
mod win {
    use super::{Proc, Sample};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PSAPI_WORKING_SET_EX_INFORMATION, QueryWorkingSetEx,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};

    pub fn sample(procs: &[Proc]) -> Sample {
        let (mut private, mut shared_max) = (0_u64, 0_u64);
        for p in procs {
            // SAFETY: a plain query handle on a child of this process, closed below.
            let h = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, p.pid) };
            if h.is_null() {
                continue;
            }
            // SAFETY: an all-zero counters struct is valid; `cb` is set to its size.
            let mut c: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
            let cb = u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>()).unwrap_or(0);
            c.cb = cb;
            // SAFETY: `c` is valid for `cb` bytes; `PROCESS_MEMORY_COUNTERS_EX` extends the plain struct.
            if unsafe { GetProcessMemoryInfo(h, std::ptr::from_mut(&mut c).cast(), cb) } != 0 {
                private += u64::try_from(c.PrivateUsage).unwrap_or(0);
            }
            let pages = p.len / 4096;
            // SAFETY: an all-zero entry is valid; the addresses are set below.
            let mut q: Vec<PSAPI_WORKING_SET_EX_INFORMATION> = vec![unsafe { std::mem::zeroed() }; pages];
            for (i, e) in q.iter_mut().enumerate() {
                e.VirtualAddress = (p.base + i * 4096) as *mut core::ffi::c_void;
            }
            let bytes = u32::try_from(std::mem::size_of::<PSAPI_WORKING_SET_EX_INFORMATION>() * pages).unwrap_or(0);
            // SAFETY: `q` is valid for `bytes` bytes.
            if unsafe { QueryWorkingSetEx(h, q.as_mut_ptr().cast(), bytes) } != 0 {
                // Valid is bit 0 and Shared is bit 15 of the attribute word.
                let n = q.iter().filter(|e| { let f = unsafe { e.VirtualAttributes.Flags }; f & 1 == 1 && (f >> 15) & 1 == 1 }).count();
                shared_max = shared_max.max(u64::try_from(n * 4096).unwrap_or(0));
            }
            // SAFETY: `h` was opened above and not closed before.
            unsafe { CloseHandle(h) };
        }
        Sample { private, total_once: private + shared_max }
    }
}
