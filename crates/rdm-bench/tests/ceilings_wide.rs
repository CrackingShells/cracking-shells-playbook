//! Guards of the wide P3 ceilings (`cells_ceilings_wide`): listing metadata, by-name stat, bulk
//! attributes, `statx` (loop and io_uring) and decode under mimalloc. Each cell holds its own
//! output to the directory listing and to `Fs::stat` in `prepare`, so a run that reports means the
//! cell did the work it claims. These tests run the real binary: they show that the cells exist on
//! the hosts that can run them, answer `Unsupported` with a reason where they cannot, and that the
//! check in `prepare` holds on files whose sizes and nanosecond mtimes all differ.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};

/// A scratch directory handed to the bench as its home; removed with its masters, which are
/// read-only.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        Self(
            tempfile::Builder::new()
                .prefix("rdm-bench-wide-")
                .tempdir()
                .expect("a temp dir")
                .keep(),
        )
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg(unix)]
fn make_writable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(path) {
        let mut permissions = meta.permissions();
        permissions.set_mode(permissions.mode() | 0o200);
        let _ = std::fs::set_permissions(path, permissions);
    }
}

/// `remove_dir_all` of the standard library removes read-only files on Windows by itself.
#[cfg(windows)]
fn make_writable(_: &Path) {}

fn make_tree_writable(dir: &Path) {
    make_writable(dir);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            make_tree_writable(&entry.path());
        } else {
            make_writable(&entry.path());
        }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        make_tree_writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn bench(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rdm-bench"))
        .env("RDM_BENCH_HOME", home)
        .args(args)
        .output()
        .expect("the bench binary runs")
}

/// The first value of each `key=value` line of a run's output.
fn key_values(output: &Output) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some((key, value)) = line.split_once('=') {
            found
                .entry(key.to_owned())
                .or_insert_with(|| value.to_owned());
        }
    }
    found
}

/// One CSV line as cells, with quotes honoured.
fn csv_cells(line: &str) -> Vec<String> {
    let (mut cells, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (',', false) => cells.push(std::mem::take(&mut cell)),
            (c, _) => cell.push(c),
        }
    }
    cells.push(cell);
    cells
}

fn read_csv(path: &Path) -> Vec<BTreeMap<String, String>> {
    let text = std::fs::read_to_string(path).expect("the file was written");
    let mut lines = text.lines();
    let header = csv_cells(lines.next().expect("a header"));
    lines
        .map(|line| {
            let cells = csv_cells(line);
            assert_eq!(cells.len(), header.len(), "{line}");
            header.iter().cloned().zip(cells).collect()
        })
        .collect()
}

/// The rows of `runs.csv` of a one-cell matrix on a small aged campaign.
fn one_cell_runs(home: &Path, cell: &str) -> Vec<BTreeMap<String, String>> {
    let out = home.join("out");
    let build = if cfg!(feature = "profile") {
        "on"
    } else {
        "off"
    };
    let grid = home.join("grid.csv");
    std::fs::write(
        &grid,
        format!("host,nodes,history,path,build_profile\nmacos,160,10,{cell},{build}\n"),
    )
    .expect("a grid is written");
    // The test cannot know what else the machine builds, so it starts the matrix regardless. The
    // allocator cell runs on a second binary: a test binary built with the feature is that binary.
    let exe = env!("CARGO_BIN_EXE_rdm-bench");
    let mut args = vec![
        "matrix",
        "--host",
        "macos",
        "--cells",
        grid.to_str().expect("UTF-8 path"),
        "--out",
        out.to_str().expect("UTF-8 path"),
        "--k",
        "5",
        "--warmup",
        "1",
        "--window-s",
        "3",
        "--run-id",
        "m",
        "--runs",
        "2",
        "--ignore-builders",
    ];
    if cfg!(feature = "mimalloc") {
        args.extend(["--bin-mimalloc", exe]);
    }
    let ran = bench(home, &args);
    assert!(ran.status.success(), "{cell}: {ran:?}");
    read_csv(&out.join("runs.csv"))
}

/// Where the six cells can run, by what the test binary was built for: `None` for a cell that is
/// measured here, `Some(text)` for the text its `Unsupported` reason must contain.
fn expected_unsupported(cell: &str) -> Option<&'static str> {
    match cell {
        "ceiling_list_with_meta" => None,
        "ceiling_stat_by_name" => (!cfg!(windows)).then_some("Windows only"),
        "ceiling_list_bulk_attr" => (!cfg!(target_os = "macos")).then_some("macOS only"),
        "ceiling_list_statx_loop" => (!cfg!(target_os = "linux")).then_some("Linux only"),
        "ceiling_list_statx_uring" => {
            (!cfg!(all(target_os = "linux", feature = "uring"))).then_some("io_uring")
        }
        "ceiling_decode_value_mimalloc" => (!cfg!(feature = "mimalloc")).then_some("mimalloc"),
        other => panic!("{other} is not a wide ceiling"),
    }
}

const WIDE: [&str; 6] = [
    "ceiling_list_with_meta",
    "ceiling_stat_by_name",
    "ceiling_list_bulk_attr",
    "ceiling_list_statx_loop",
    "ceiling_list_statx_uring",
    "ceiling_decode_value_mimalloc",
];

/// On a small aged campaign each cell is a kept row, or an excluded `Unsupported` row that says
/// why. A kept row means `prepare` held the walk to the listing and to `Fs::stat`, and the
/// signature held: the cells make no counted call.
#[test]
fn each_wide_ceiling_runs_and_checks_its_output() {
    let home = Home::new();
    for cell in WIDE {
        let ran = bench(
            home.path(),
            &[
                "cell",
                "--cell",
                cell,
                "--nodes",
                "160",
                "--history",
                "10",
                "--run-id",
                "small",
                "--warmup",
                "1",
                "--k",
                "5",
            ],
        );
        assert!(ran.status.success(), "{cell}: {ran:?}");
        let said = key_values(&ran);
        let rows = one_cell_runs(home.path(), cell);
        assert_eq!(rows.len(), 2, "{cell}");
        match expected_unsupported(cell) {
            Some(why) => {
                let reason = said
                    .get("unsupported")
                    .unwrap_or_else(|| panic!("{cell} must be unsupported here: {said:?}"));
                assert!(reason.contains(why), "{cell}: {reason}");
                // The matrix never runs the allocator cell without its second binary: its rows
                // carry the declared skip `allocator`, not the cell's own `Unsupported`.
                for row in &rows {
                    assert_eq!(row["excluded"], "1", "{cell}: {row:?}");
                    if cell == "ceiling_decode_value_mimalloc" {
                        assert_eq!(row["exclusion_reason"], "allocator", "{cell}: {row:?}");
                    } else {
                        assert!(
                            row["exclusion_reason"].starts_with("unsupported: "),
                            "{cell}: {row:?}"
                        );
                    }
                }
            }
            None => {
                assert!(!said.contains_key("unsupported"), "{cell}: {said:?}");
                assert_eq!(said["signature_ok"], "1", "{cell}");
                assert_eq!(said["k"], "5", "{cell}");
                for row in &rows {
                    assert_eq!(row["excluded"], "0", "{cell}: a kept row: {row:?}");
                    assert_eq!(row["signature_ok"], "1", "{cell}");
                    assert_eq!(
                        row["ceiling_mode"],
                        cell.strip_prefix("ceiling_").expect("a ceiling")
                    );
                    assert_ne!(row["median_ns"], "NA", "{cell}");
                }
            }
        }
    }
}

/// Files of the nodes directory of [`odd_campaign`]: more than one buffer of `getattrlistbulk` (128
/// KiB at about 80 bytes an entry) and more than one batch of io_uring (128).
const ODD_NODES: usize = 2500;

/// A campaign of raw files in the three record directories (`_amendments` is left out, as a fresh
/// campaign has none), every file with a size and a nanosecond mtime of its own: the metadata
/// cells read no content, and a cell that took a constant, or the second's part of an mtime, or
/// another file's size, disagrees with `Fs::stat` on it.
fn odd_campaign(root: &Path) {
    for (dir, files) in [("nodes", ODD_NODES), ("_comments", 7)] {
        let dir = root.join(dir);
        std::fs::create_dir_all(&dir).expect("a record directory");
        for i in 0..files {
            let file = dir.join(format!("n_{i:08}_with_a_longer_name_of_a_real_id.json"));
            std::fs::write(&file, vec![b'x'; 1 + i % 997]).expect("a record file");
            let mtime = SystemTime::UNIX_EPOCH
                + Duration::new(
                    1_700_000_000 + u64::try_from(i).expect("small") * 3,
                    u32::try_from(123_456_789 + i * 7).expect("under 4e9"),
                );
            std::fs::File::options()
                .write(true)
                .open(&file)
                .and_then(|f| f.set_modified(mtime))
                .expect("a nanosecond mtime");
        }
    }
}

fn cell_on(home: &Path, cell: &str, campaign: &Path) -> BTreeMap<String, String> {
    let ran = bench(
        home,
        &[
            "cell",
            "--cell",
            cell,
            "--campaign",
            campaign.to_str().expect("UTF-8 path"),
            "--warmup",
            "1",
            "--k",
            "5",
        ],
    );
    assert!(ran.status.success(), "{cell}: {ran:?}");
    key_values(&ran)
}

/// The metadata cells of this host that read it in the listing or in bulk (`DirEntry`, and
/// `getattrlistbulk` or `statx` where they exist) agree with `Fs::stat` on files that all differ.
#[test]
fn listing_metadata_agrees_with_fs_stat() {
    let home = Home::new();
    let campaign = home.path().join("odd");
    odd_campaign(&campaign);
    let mut cells = vec!["ceiling_list_with_meta"];
    if cfg!(target_os = "macos") {
        cells.push("ceiling_list_bulk_attr");
    }
    if cfg!(target_os = "linux") {
        cells.push("ceiling_list_statx_loop");
    }
    for cell in cells {
        let said = cell_on(home.path(), cell, &campaign);
        assert!(!said.contains_key("unsupported"), "{cell}: {said:?}");
        assert_eq!(said["signature_ok"], "1", "{cell}");
    }
    if cfg!(all(target_os = "linux", feature = "uring")) {
        // A kernel may refuse io_uring (a container's seccomp profile does): then it says so, and
        // nothing else is a reason.
        let said = cell_on(home.path(), "ceiling_list_statx_uring", &campaign);
        match said.get("unsupported") {
            Some(reason) => assert!(reason.contains("io_uring"), "{reason}"),
            None => assert_eq!(said["signature_ok"], "1"),
        }
    }
}

/// `GetFileInformationByName` agrees with `Fs::stat` on Windows 11 24H2 or later, and says why
/// where it cannot answer: an older build or a missing export, in the reason. Off Windows the
/// cell does not exist, and says so.
#[test]
fn stat_by_name_agrees_with_fs_stat() {
    let home = Home::new();
    let campaign = home.path().join("odd");
    odd_campaign(&campaign);
    let said = cell_on(home.path(), "ceiling_stat_by_name", &campaign);
    match said.get("unsupported") {
        None if cfg!(windows) => assert_eq!(said["signature_ok"], "1"),
        None => panic!("only Windows measures it: {said:?}"),
        Some(reason) if cfg!(windows) => assert!(
            reason.contains("build") || reason.contains("export"),
            "{reason}"
        ),
        Some(reason) => assert!(reason.contains("Windows only"), "{reason}"),
    }
}
