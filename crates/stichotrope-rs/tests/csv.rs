//! The CSV export keeps Stichotrope's nine columns first, so its readers still work, then adds four.

mod common;

use std::thread::sleep;
use std::time::Duration;

use common::{block as find, fresh};
use stichotrope::{CSV_COLUMNS, block, write_csv};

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
