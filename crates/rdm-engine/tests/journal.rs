//! Guards of the change journal (R01 4.4, 3.3; R06 5): what a writer appends, a reader reads back
//! exactly, and everything the journal cannot vouch for is a `Gap`. The file is built and damaged
//! by hand where a guard needs a state no append reaches (a torn record, another layout), which
//! also pins the byte layout other processes read.

use rdm_engine::fs::FileStat;
use rdm_engine::journal::{JOURNAL_CAP, Journal, Since};
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

const HEADER_LEN: usize = 168;
const RECORD_LEN: usize = 96;

struct Campaign {
    dir: tempfile::TempDir,
    journal: Journal,
}

fn campaign() -> Campaign {
    let dir = tempfile::tempdir().expect("a temporary directory");
    std::fs::create_dir(dir.path().join(".rdm")).expect("the .rdm directory");
    let journal = Journal::open(dir.path());
    Campaign { dir, journal }
}

impl Campaign {
    fn file(&self) -> PathBuf {
        self.dir.path().join(".rdm").join("journal")
    }

    fn bytes(&self) -> Vec<u8> {
        std::fs::read(self.file()).expect("the journal file")
    }

    fn overwrite(&self, at: usize, with: &[u8]) {
        let mut bytes = self.bytes();
        bytes[at..at + with.len()].copy_from_slice(with);
        std::fs::write(self.file(), bytes).expect("the damaged journal");
    }

    /// The journal as a writer that numbered its last record `seq` left it, with no records.
    fn plant(&self, seq: u64) {
        let mut head = b"RDMJRNL\0".to_vec();
        head.extend_from_slice(&1_u64.to_le_bytes());
        head.extend_from_slice(&seq.to_le_bytes());
        head.resize(HEADER_LEN, 0);
        std::fs::write(self.file(), head).expect("the planted header");
    }

    fn seq(&self) -> u64 {
        self.journal.position().expect("a readable journal").seq
    }
}

fn stat(n: u64) -> FileStat {
    FileStat {
        identity: 1000 + n,
        mtime: UNIX_EPOCH + Duration::new(1_700_000_000 + n, 123_456_789),
        size: 7 * n,
        ctime: Some((1_700_000_000 + i64::try_from(n).unwrap(), 5)),
    }
}

fn node(n: u64) -> String {
    format!("nodes/N{n}.json")
}

/// What a `Since::Changes` holds, as `(kind, logical name)`. `RecordKind` is not nameable outside
/// the crate (`layout` is private and `lib.rs` does not re-export it), so kinds are compared by
/// their `Debug` text.
type Seen = Vec<(String, String)>;

fn seen(kind: &str, name: &str) -> (String, String) {
    (kind.to_owned(), name.to_owned())
}

fn nodes(from: u64, to: u64) -> Seen {
    (from..to).map(|n| seen("Node", &node(n))).collect()
}

fn append(c: &Campaign, names: &[String]) {
    let files: Vec<(&str, Option<FileStat>)> = names.iter().map(|n| (n.as_str(), None)).collect();
    c.journal.append(&files, [None; 3]).expect("an append");
}

fn changes(c: &Campaign, seq: u64) -> Seen {
    match c.journal.since(seq) {
        Since::Changes(list) => list
            .into_iter()
            .map(|(kind, name)| (format!("{kind:?}"), name))
            .collect(),
        Since::Gap => panic!("a Gap for {seq}"),
    }
}

#[test]
fn a_round_trip_returns_the_records_in_order_and_the_stats_as_given() {
    let c = campaign();
    c.journal
        .append(&[], [None; 3])
        .expect("the empty append that makes the file");
    let before = c.seq();
    let dirs = [
        Some(stat(1)),
        None,
        Some(FileStat {
            ctime: None,
            ..stat(3)
        }),
    ];
    c.journal
        .append(
            &[
                ("nodes/Na.json", Some(stat(10))),
                ("_comments/Cb.json", Some(stat(11))),
            ],
            dirs,
        )
        .expect("the first write");
    c.journal
        .append(&[("_amendments/Ac.json", None)], dirs)
        .expect("the second write");
    let all = vec![
        seen("Node", "nodes/Na.json"),
        seen("Comment", "_comments/Cb.json"),
        seen("Amendment", "_amendments/Ac.json"),
    ];
    assert_eq!(changes(&c, before), all);
    assert_eq!(changes(&c, before + 1), all[1..].to_vec());
    assert_eq!(changes(&c, before + 3), vec![]);
    let at = c.journal.position().expect("a position");
    assert_eq!((at.seq, at.dir_stats), (before + 3, dirs));
}

#[test]
fn a_position_before_n_appends_yields_exactly_the_tail_and_a_gap_one_past_the_ring() {
    let c = campaign();
    c.journal.append(&[], [None; 3]).expect("the file");
    let before = c.seq();
    for n in 1..=JOURNAL_CAP + 1 {
        append(&c, &[node(n)]);
        if n == 1 || n == JOURNAL_CAP - 1 || n == JOURNAL_CAP {
            assert_eq!(changes(&c, before), nodes(1, n + 1), "after {n} appends");
        }
    }
    assert_eq!(
        c.journal.since(before),
        Since::Gap,
        "after JOURNAL_CAP + 1 appends"
    );
    assert_eq!(changes(&c, before + 1), nodes(2, JOURNAL_CAP + 2));
}

#[test]
fn an_append_that_crosses_the_end_of_the_ring_keeps_its_records_in_order() {
    let c = campaign();
    c.plant(JOURNAL_CAP * 3 - 2);
    let before = c.seq();
    let names: Vec<String> = (1..=5).map(node).collect();
    append(&c, &names);
    assert_eq!(changes(&c, before), nodes(1, 6));
    assert_eq!(changes(&c, before + 2), nodes(3, 6));
}

#[test]
fn a_journal_that_cannot_be_read_is_a_gap_and_has_no_position() {
    let c = campaign();
    assert_eq!(c.journal.since(0), Since::Gap, "no file");
    assert!(c.journal.position().is_none());
    c.journal.append(&[], [None; 3]).expect("the file");
    let before = c.seq();
    append(&c, &[node(1), node(2), node(3)]);
    let intact = c.bytes();

    c.overwrite(0, b"RDMJRNL1");
    assert_eq!(c.journal.since(before), Since::Gap, "another magic");
    assert!(c.journal.position().is_none());

    std::fs::write(c.file(), &intact).unwrap();
    c.overwrite(8, &2_u64.to_le_bytes());
    assert_eq!(c.journal.since(before), Since::Gap, "another layout");
    assert!(c.journal.position().is_none());

    std::fs::write(c.file(), &intact).unwrap();
    let slot = usize::try_from((before + 2) % JOURNAL_CAP).unwrap();
    c.overwrite(HEADER_LEN + slot * RECORD_LEN, &1_u64.to_le_bytes());
    assert_eq!(c.journal.since(before), Since::Gap, "a torn record");
    assert_eq!(
        changes(&c, before + 2),
        nodes(3, 4),
        "the records after it are whole"
    );

    std::fs::write(c.file(), &intact).unwrap();
    assert_eq!(
        c.journal.since(before + 4),
        Since::Gap,
        "a position the journal never had"
    );
    std::fs::OpenOptions::new()
        .write(true)
        .open(c.file())
        .unwrap()
        .set_len((HEADER_LEN + RECORD_LEN) as u64)
        .unwrap();
    assert_eq!(c.journal.since(before), Since::Gap, "a file cut short");
    std::fs::OpenOptions::new()
        .write(true)
        .open(c.file())
        .unwrap()
        .set_len(40)
        .unwrap();
    assert!(c.journal.position().is_none(), "a header cut short");
}

#[test]
fn a_failed_append_leaves_a_gap_for_every_position_taken_before() {
    let c = campaign();
    c.journal.append(&[], [None; 3]).expect("the file");
    let before = c.seq();
    append(&c, &[node(1)]);
    let too_long = format!("nodes/{}.json", "N".repeat(40));
    for bad in [too_long.as_str(), "elsewhere/x.json", "nodes"] {
        assert!(
            c.journal.append(&[(bad, None)], [None; 3]).is_err(),
            "{bad}"
        );
        assert_eq!(c.journal.since(before), Since::Gap, "after refusing {bad}");
        assert!(c.journal.position().is_none(), "after refusing {bad}");
        c.journal.append(&[], [None; 3]).expect("the file again");
        assert_eq!(
            c.journal.since(before),
            Since::Gap,
            "the new file is not the old one"
        );
        append(&c, &[node(1)]);
    }
}

#[test]
fn a_name_of_32_bytes_is_kept_whole_and_one_of_33_is_refused() {
    let c = campaign();
    c.journal.append(&[], [None; 3]).expect("the file");
    let before = c.seq();
    let name = format!("_comments/{}", "c".repeat(32));
    c.journal
        .append(&[(name.as_str(), None)], [None; 3])
        .expect("32 bytes");
    assert_eq!(changes(&c, before), vec![seen("Comment", &name)]);
    let name = format!("_comments/{}", "c".repeat(33));
    assert!(
        c.journal
            .append(&[(name.as_str(), None)], [None; 3])
            .is_err()
    );
}
