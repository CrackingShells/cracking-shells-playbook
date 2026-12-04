// Scratchpad-only stress of Windows rename-over primitives against concurrent readers.
#![cfg(windows)]
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

type H = *mut core::ffi::c_void;
extern "system" {
    fn MoveFileExW(a: *const u16, b: *const u16, flags: u32) -> i32;
    fn ReplaceFileW(rep: *const u16, with: *const u16, bak: *const u16, flags: u32, r1: *mut u8, r2: *mut u8) -> i32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, sa: *mut u8, disp: u32, flags: u32, tmpl: H) -> H;
    fn SetFileInformationByHandle(h: H, class: i32, info: *const u8, size: u32) -> i32;
    fn CloseHandle(h: H) -> i32;
    fn GetLastError() -> u32;
}
fn w(p: &Path) -> Vec<u16> { p.as_os_str().encode_wide().chain(Some(0)).collect() }

fn rename_info(to: &Path, flags: u32, ex: bool) -> Vec<u8> {
    let name: Vec<u16> = to.as_os_str().encode_wide().collect();
    let len = (name.len() * 2) as u32;
    let mut b = vec![0u8; 20 + name.len() * 2 + 2];
    let _ = ex;
    b[0..4].copy_from_slice(&flags.to_le_bytes()); // Flags / ReplaceIfExists
    b[16..20].copy_from_slice(&len.to_le_bytes());
    for (i, c) in name.iter().enumerate() { b[20 + i * 2..22 + i * 2].copy_from_slice(&c.to_le_bytes()); }
    b
}
fn set_rename(from: &Path, to: &Path, flags: u32, class: i32) -> Result<(), u32> {
    unsafe {
        let h = CreateFileW(w(from).as_ptr(), 0x10000 /*DELETE*/, 7, std::ptr::null_mut(), 3, 0x0200_0000, std::ptr::null_mut());
        if h as isize == -1 { return Err(GetLastError() | 0x8000_0000); }
        let info = rename_info(to, flags, class == 22);
        let ok = SetFileInformationByHandle(h, class, info.as_ptr(), info.len() as u32);
        let e = GetLastError();
        CloseHandle(h);
        if ok == 0 { Err(e) } else { Ok(()) }
    }
}

fn version(i: usize) -> Vec<u8> { let k = i % 7; vec![b'a' + k as u8; 1000 + k * 50_000] }
fn whole(b: &[u8]) -> bool {
    match b.first() { Some(&c) if (b'a'..b'a' + 7).contains(&c) => { let k = (c - b'a') as usize; b.len() == 1000 + k * 50_000 && b.iter().all(|&x| x == c) } _ => false }
}

fn publish(variant: &str, tmp: &Path, target: &Path, errs: &mut std::collections::BTreeMap<String, u64>) {
    loop {
        let r: Result<(), u32> = match variant {
            "std" => fs::rename(tmp, target).map_err(|e| e.raw_os_error().unwrap_or(0) as u32),
            "movefile" => unsafe { if MoveFileExW(w(tmp).as_ptr(), w(target).as_ptr(), 1) == 0 { Err(GetLastError()) } else { Ok(()) } },
            "posix" => set_rename(tmp, target, 3, 22),
            "legacy" => set_rename(tmp, target, 1, 3),
            "replacefile" => unsafe { if ReplaceFileW(w(target).as_ptr(), w(tmp).as_ptr(), std::ptr::null(), 0, std::ptr::null_mut(), std::ptr::null_mut()) == 0 { Err(GetLastError()) } else { Ok(()) } },
            v => panic!("variant {v}"),
        };
        match r {
            Ok(()) => return,
            Err(code) => { *errs.entry(format!("rename err {code}")).or_default() += 1; std::thread::sleep(Duration::from_millis(1)); }
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let variant = a[1].clone();
    let secs: u64 = a[2].parse().unwrap();
    let readers: usize = a[3].parse().unwrap();
    let dir: PathBuf = std::env::temp_dir().join(format!("rdm-stress-{}", std::process::id()));
    let tmpd = dir.join("tmp");
    fs::create_dir_all(&tmpd).unwrap();
    let target = dir.join("node.json");
    fs::write(&target, version(0)).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (reads, notfound, denied, other, torn) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let mut hs = vec![];
    for _ in 0..readers {
        let (t, s, r, nf, d, o, tn) = (target.clone(), stop.clone(), reads.clone(), notfound.clone(), denied.clone(), other.clone(), torn.clone());
        hs.push(std::thread::spawn(move || {
            while !s.load(Ordering::Relaxed) {
                match fs::read(&t) {
                    Ok(b) => if !whole(&b) { tn.fetch_add(1, Ordering::Relaxed); },
                    Err(e) => match e.raw_os_error() { Some(2) | Some(3) => { nf.fetch_add(1, Ordering::Relaxed); } Some(5) => { d.fetch_add(1, Ordering::Relaxed); } _ => { o.fetch_add(1, Ordering::Relaxed); } },
                }
                r.fetch_add(1, Ordering::Relaxed);
            }
        }));
    }
    let burn: usize = std::env::var("BURN").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    for _ in 0..burn { let s = stop.clone(); hs.push(std::thread::spawn(move || { let mut x = 1u64; while !s.load(Ordering::Relaxed) { for _ in 0..100000 { x = x.wrapping_mul(6364136223846793005).wrapping_add(1); } std::hint::black_box(x); } })); }
    if std::env::var("SCAN").is_ok() {
        let (s, d, t) = (stop.clone(), dir.clone(), tmpd.clone());
        hs.push(std::thread::spawn(move || {
            use std::os::windows::fs::OpenOptionsExt;
            while !s.load(Ordering::Relaxed) {
                for base in [&d, &t] {
                    if let Ok(rd) = fs::read_dir(base) { for e in rd.flatten() { if e.path().is_file() {
                        if let Ok(f) = fs::OpenOptions::new().read(true).share_mode(3).open(e.path()) { std::thread::sleep(Duration::from_micros(300)); drop(f); }
                    } } }
                }
            }
        }));
    }
    let mut errs = std::collections::BTreeMap::new();
    let start = Instant::now();
    let mut i = 1usize; let mut n = 0u64;
    while start.elapsed() < Duration::from_secs(secs) {
        let tmp = tmpd.join(format!("{i}.tmp"));
        { use std::io::Write; let mut f = fs::File::create(&tmp).unwrap(); f.write_all(&version(i)).unwrap(); f.sync_all().unwrap(); }
        publish(&variant, &tmp, &target, &mut errs);
        i += 1; n += 1;
    }
    stop.store(true, Ordering::Relaxed);
    for h in hs { h.join().unwrap(); }
    println!("variant={variant} readers={readers} secs={secs} replaces={n} reads={} notfound={} denied={} other={} torn={} writer_errs={:?}",
        reads.load(Ordering::Relaxed), notfound.load(Ordering::Relaxed), denied.load(Ordering::Relaxed), other.load(Ordering::Relaxed), torn.load(Ordering::Relaxed), errs);
    let _ = fs::remove_dir_all(&dir);
}
