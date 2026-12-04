//! The CSV export keeps Stichotrope's nine columns first, so its readers still work, then adds four.

mod common;

use std::thread::sleep;
use std::time::Duration;

use common::{block as find, fresh};
use stichotrope::{CSV_COLUMNS, ProfileBlock, ProfileTrack, ProfilerResults, block, write_csv};

fn export(results: &stichotrope::ProfilerResults) -> Vec<String> {
    let mut out = Vec::new();
    write_csv(results, &mut out).expect("a Vec never fails to take a write");
    String::from_utf8(out)
        .expect("the export is UTF-8")
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn csv_keeps_stichotrope_columns() {
    let _turn = fresh();
    {
        block!(0, "csv_row", bytes = 64);
        sleep(Duration::from_millis(2));
    }
    let r = stichotrope::take();
    let lines = export(&r);
    assert_eq!(lines.len(), 2, "a header and one row: {lines:?}");
    let header: Vec<&str> = lines[0].split(',').collect();
    assert_eq!(
        header[..9],
        [
            "Track",
            "Block Name",
            "Hit Count",
            "Total Time (ns)",
            "Avg Time (ns)",
            "Min Time (ns)",
            "Max Time (ns)",
            "% Track",
            "% Total"
        ],
        "Stichotrope's nine columns come first"
    );
    assert_eq!(
        header[9..],
        ["Exclusive Time (ns)", "Bytes", "File", "Line"]
    );
    assert_eq!(header, CSV_COLUMNS);

    let b = find(&r, "csv_row");
    let row: Vec<&str> = lines[1].split(',').collect();
    let want = [
        "0".to_owned(),
        "csv_row".to_owned(),
        "1".to_owned(),
        b.inclusive_ns.to_string(),
        b.inclusive_ns.to_string(),
        b.min_ns.to_string(),
        b.max_ns.to_string(),
        "100.00".to_owned(),
        "100.00".to_owned(),
        b.exclusive_ns.to_string(),
        "64".to_owned(),
        b.file.to_owned(),
        b.line.to_string(),
    ];
    assert_eq!(row, want);
}

#[test]
fn csv_quotes_fields_that_need_it() {
    let _turn = fresh();
    {
        block!(0, "a,b \"q\"");
    }
    let lines = export(&stichotrope::take());
    assert!(
        lines[1].starts_with("0,\"a,b \"\"q\"\"\",1,"),
        "a comma or a quote in a name must be quoted: {}",
        lines[1]
    );
}

fn hand_built_block(track: u8, name: &'static str, file: &'static str, line: u32) -> ProfileBlock {
    ProfileBlock {
        track,
        name,
        file,
        line,
        ..ProfileBlock::default()
    }
}

#[test]
fn csv_arithmetic_and_quoting_on_known_numbers() {
    let track = |track, exclusive_ns, hits| ProfileTrack {
        track,
        exclusive_ns,
        hits,
        ..ProfileTrack::default()
    };
    // Track 0 holds 1 000 ns of exclusive time, track 1 holds 3 000, track 2 holds none.
    let results = ProfilerResults {
        tracks: vec![track(0, 1_000, 4), track(1, 3_000, 2), track(2, 0, 0)],
        blocks: vec![
            ProfileBlock {
                hits: 3,
                inclusive_ns: 900,
                exclusive_ns: 250,
                min_ns: 100,
                max_ns: 500,
                bytes: 7,
                ..hand_built_block(0, "alpha", "a.rs", 10)
            },
            ProfileBlock {
                hits: 1,
                inclusive_ns: 800,
                exclusive_ns: 750,
                min_ns: 800,
                max_ns: 800,
                ..hand_built_block(0, "be\nta", "b.rs", 20)
            },
            ProfileBlock {
                hits: 2,
                inclusive_ns: 5_000,
                exclusive_ns: 3_000,
                min_ns: 2_000,
                max_ns: 3_000,
                ..hand_built_block(1, "gamma", "dir,x/c.rs", 30)
            },
            hand_built_block(2, "ze\rro", "d.rs", 40),
        ],
        ..ProfilerResults::default()
    };
    let mut out = Vec::new();
    write_csv(&results, &mut out).expect("a Vec never fails to take a write");
    let want = [
        CSV_COLUMNS.join(","),
        // Avg is inclusive over hits (900 / 3); the shares are exclusive over the track (250 / 1 000)
        // and over every track (250 / 4 000).
        "0,alpha,3,900,300,100,500,25.00,6.25,250,7,a.rs,10".to_owned(),
        "0,\"be\nta\",1,800,800,800,800,75.00,18.75,750,0,b.rs,20".to_owned(),
        "1,gamma,2,5000,2500,2000,3000,100.00,75.00,3000,0,\"dir,x/c.rs\",30".to_owned(),
        // No hits (no division by zero) and a track with no time (a share of nothing is 0.00).
        "2,\"ze\rro\",0,0,0,0,0,0.00,0.00,0,0,d.rs,40".to_owned(),
    ]
    .join("\n");
    assert_eq!(String::from_utf8(out).expect("UTF-8"), format!("{want}\n"));
}
