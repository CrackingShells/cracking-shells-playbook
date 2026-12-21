//! The change journal (R01, 4.4): the records the last writes changed, in a ring under `.rdm/`, so
//! that a writer asks what others changed since a sequence number instead of scanning the campaign.
//!
//! # The file, `.rdm/journal`
//!
//! All integers are little-endian. The header is 176 bytes: the magic `RDMJRNL\0` (8), the layout
//! (`u64`, [`LAYOUT`]), `seq` (`u64`, the number of the last record written), the `generation`
//! (`u64`, see below) and the stats of the three record directories after the last write (3 x 48,
//! in the order of [`KINDS`]). It is
//! followed by a ring of [`JOURNAL_CAP`] records of 96 bytes: `seq` (`u64`), the kind (1, an index
//! into [`KINDS`]), the length of the name (1), the name (32, zero padded; the file name inside the
//! kind's directory), the stat of the file after the write (48) and 6 reserved bytes. Record `s`
//! lives in slot `s % JOURNAL_CAP`. A stat is 48 bytes: `identity` (8), `mtime` seconds (8) and
//! nanoseconds (4), whether there is a `ctime` (4), `size` (8), `ctime` seconds (8) and
//! nanoseconds (8). A missing stat (a deleted file, a directory that is not there) is 48 zeros.
//!
//! # Why a reader can trust it
//!
//! A writer holds the writer lock, writes its records, then the header with the new `seq`, so a
//! reader that sees a `seq` finds its records. A record carries its own `seq`: one that a later
//! write overwrote, or that is torn, does not match, and the answer is [`Since::Gap`]. So is the
//! answer for a journal that cannot be read, another layout, and a position the file never had:
//! the first `seq` of a new file is random, so a process that remembers a number from a file that
//! was deleted never finds it in the next one. A failed `append` makes the file unreadable for the
//! same reason: a journal that missed a write must say `Gap`, never "nothing changed".
//!
//! # The generation
//!
//! A journal made where none ever existed has generation 0, and holds every write since the
//! campaign had one. The engine does not delete a journal it must drop (a failed append, an
//! outside change that no record names): it overwrites the magic in place, so the generation
//! outlives the file's contents, and the append that makes the journal readable again writes the old
//! generation plus one, with a new random first `seq`. An old header that cannot be read (or is
//! torn) still gives a nonzero generation: the raw `u64` at offset 24, plus one, or 1 when the file
//! is too short to hold one. A reader that asks for the records "since the journal was made"
//! ([`Journal::since_start`]) is complete only for generation 0: the records of an earlier journal
//! are gone, and a handle that opened before the first one cannot tell what they held. A journal
//! of another layout (the previous build's, which had no generation) reads as `Gap`.
//! When the magic cannot be overwritten, the journal is deleted instead and the generation is lost:
//! the fallback fires for a file that cannot be opened for write, and also for one that opens for
//! write but whose 8-byte overwrite fails.
//!
//! The file is derived data: deleting it at any time costs each process one catch-up.
//!
//! Deleting `.rdm/` from outside while writers run (`git clean -X`, for one) is outside the
//! store's contract: it removes the lock with the journal, and the generation with it. A first
//! write that lags the journal by `r` records rereads up to `r` files under the lock, bounded by
//! [`JOURNAL_CAP`], not by the number of nodes.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::fs::FileStat;
use crate::layout::{self, RecordKind};

/// Records in the ring. R2's rule (R06 5): a ring holds the records of every write that lands
/// during the longest catch-up that runs off the lock, `capacity >= lambda x records per write x
/// pass`. At lambda = 30 writes/s, the 3 records of the median write (`concurrency_probe`: 1 to
/// 12) and the 51 s full stat pass of Windows at 16k x 10, that is 4 590; 8 192 is the next power
/// of two and holds a pass of 91 s (the leaf report shows the arithmetic and the other hosts).
pub const JOURNAL_CAP: u64 = 8192;

/// The layout of the file. A reader of another layout answers `Gap`; the next layout is a new number.
/// 2 added the generation after `seq`.
const LAYOUT: u64 = 2;
const MAGIC: [u8; 8] = *b"RDMJRNL\0";
const STAT_LEN: usize = 48;
const DIRS: usize = 3;
const HEADER_LEN: usize = 32 + DIRS * STAT_LEN;
/// Where the generation sits in the header: after the magic, the layout and `seq`.
const GENERATION_AT: u64 = 24;
const RECORD_LEN: usize = 96;
const NAME_LEN: usize = 32;
/// The kinds in the order of the directory stats of the header and of a record's kind byte.
const KINDS: [RecordKind; DIRS] = [RecordKind::Node, RecordKind::Comment, RecordKind::Amendment];
/// A `seq` at or above this is not one a writer wrote: a header that says so is corrupt. It keeps
/// `seq + n` from overflowing.
const SEQ_LIMIT: u64 = 1 << 62;

/// What the journal says changed since a sequence number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Since {
    /// The records written since, by kind and logical name, oldest first.
    Changes(Vec<(RecordKind, String)>),
    /// The journal cannot say: the ring overran, the layout or the magic differs, or a record is
    /// torn. The caller falls back to checking the nodes it reads.
    Gap,
}

/// Where the journal stood: the number of the last write and the stats of the three record
/// directories after it, in the order node, comment, amendment. `None` is a directory that was not
/// there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub seq: u64,
    /// How many times the engine recreated the journal: 0 for the one made where there was none.
    pub generation: u64,
    pub dir_stats: [Option<FileStat>; 3],
}

/// A test seam, under `test-support` only: a closure that `since` runs on its own thread between
/// reading the records and re-reading the header, so a test can land a write exactly there.
#[cfg(feature = "test-support")]
pub mod between_reads {
    use std::cell::RefCell;

    thread_local! {
        static HOOK: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    }

    /// Runs `hook` once, in the next `since` of this thread, after the records are read.
    pub fn set(hook: impl FnOnce() + 'static) {
        HOOK.with(|h| *h.borrow_mut() = Some(Box::new(hook)));
    }

    pub(super) fn run() {
        if let Some(hook) = HOOK.with(|h| h.borrow_mut().take()) {
            hook();
        }
    }
}

/// A test seam: fixes the first `seq` of the next journal this thread makes, so that a test puts the
/// ring's wrap point exactly where it means to, instead of leaving it to the random base.
#[cfg(any(test, feature = "test-support"))]
pub mod first_base {
    use std::cell::Cell;

    thread_local! {
        static BASE: Cell<Option<u64>> = const { Cell::new(None) };
    }

    /// The next journal made on this thread starts after the record `base`: its first record is
    /// `base + 1`, in slot `(base + 1) % JOURNAL_CAP`.
    pub fn set(base: u64) {
        BASE.with(|b| b.set(Some(base)));
    }

    pub(super) fn take() -> Option<u64> {
        BASE.with(Cell::take)
    }
}

/// The error of an `append` that failed and could not make the journal say `Gap` either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JournalPoisoned;

impl std::fmt::Display for JournalPoisoned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the change journal missed a write and could not be marked unreadable")
    }
}

impl std::error::Error for JournalPoisoned {}

/// The change journal of one campaign, the file `.rdm/journal`.
#[derive(Debug)]
pub struct Journal {
    path: PathBuf,
}

impl Journal {
    /// The journal of the campaign at `root`. Reads and creates nothing: every call opens the file
    /// itself, so a journal that was deleted and made again is never read through a stale handle.
    #[must_use]
    pub fn open(root: &Path) -> Self {
        Self {
            path: layout::journal_path(root),
        }
    }

    /// Where the journal stands, read without the writer lock for a catch-up that runs off it
    /// (R2): the tail since `seq` is applied under the lock afterwards. `None` when the journal
    /// cannot be read, and then no `since` can answer either. O(1): one open, one read.
    #[must_use]
    pub fn position(&self) -> Option<Position> {
        let file = File::open(&self.path).ok()?;
        let head = read_header(&file)?;
        Some(Position {
            seq: head.seq,
            generation: head.generation,
            dir_stats: head.dir_stats,
        })
    }

    /// What changed after the write numbered `seq`: the records `seq + 1` to the last, oldest
    /// first, or [`Since::Gap`]. O(c) for the `c` records asked for, in at most two reads.
    #[must_use]
    pub fn since(&self, seq: u64) -> Since {
        crate::span!(crate::span::IO, "journal.catch_up");
        self.changes_since(seq).map_or(Since::Gap, Since::Changes)
    }

    /// What changed since the journal was made: every record it holds, oldest first, or
    /// [`Since::Gap`] when the ring has wrapped, so that the first record may be gone. The first
    /// `seq` of a new file is random, so the first record is found from the last: the run of
    /// records that number down to a slot nothing was written to. O(c) for the `c` records.
    #[must_use]
    pub fn since_start(&self) -> Since {
        crate::span!(crate::span::IO, "journal.catch_up");
        self.changes_from_start().map_or(Since::Gap, Since::Changes)
    }

    fn changes_from_start(&self) -> Option<Vec<(RecordKind, String)>> {
        /// Slots read at once going back from the last.
        const CHUNK: u64 = 64;
        let file = File::open(&self.path).ok()?;
        let head = read_header(&file)?;
        let len = file.metadata().ok()?.len();
        // The lowest `seq` known to be a record; `head.seq + 1` while none is.
        let mut first = head.seq + 1;
        'back: while head.seq + 1 - first < JOURNAL_CAP && first > 1 {
            let want = first - 1;
            let slot = want % JOURNAL_CAP;
            // Past the end of the file nothing was written.
            if record_offset(slot) + big(RECORD_LEN) > len {
                break;
            }
            let run = (slot + 1).min(CHUNK).min(want);
            let mut buf = vec![0_u8; usize::try_from(run).ok()? * RECORD_LEN];
            read_at(&file, record_offset(slot + 1 - run), &mut buf).ok()?;
            for (s, record) in (1..=want)
                .rev()
                .zip(buf.as_chunks::<RECORD_LEN>().0.iter().rev())
            {
                match record.first_chunk::<8>().map(|b| u64::from_le_bytes(*b)) {
                    Some(found) if found == s => first = s,
                    // A slot no write touched is where the journal began.
                    Some(0) => break 'back,
                    _ => return None,
                }
            }
        }
        if head.seq + 1 - first >= JOURNAL_CAP {
            return None;
        }
        self.changes_since(first - 1)
    }

    fn changes_since(&self, seq: u64) -> Option<Vec<(RecordKind, String)>> {
        let file = File::open(&self.path).ok()?;
        let head = read_header(&file)?;
        // A position ahead of the journal is from another file: the one this replaced.
        let behind = head.seq.checked_sub(seq)?;
        // The record `seq + 1` is overwritten by the record `seq + 1 + JOURNAL_CAP`.
        if behind > JOURNAL_CAP {
            return None;
        }
        let mut changes = Vec::with_capacity(usize::try_from(behind).ok()?);
        for (first, run) in runs(seq + 1, behind) {
            let mut buf = vec![0_u8; usize::try_from(run).ok()? * RECORD_LEN];
            read_at(&file, record_offset(first % JOURNAL_CAP), &mut buf).ok()?;
            for (s, record) in (first..).zip(buf.as_chunks::<RECORD_LEN>().0) {
                changes.push(decode_record(record, s)?);
            }
        }
        #[cfg(feature = "test-support")]
        between_reads::run();
        // A write that landed while the records were read may have overwritten one of them.
        let after = read_header(&file)?;
        if after.seq.checked_sub(seq)? > JOURNAL_CAP {
            return None;
        }
        Some(changes)
    }

    /// Records the files one write changed, then the stats of the three record directories after
    /// it. `files` are the logical names (`nodes/<id>.json`) with the stat of each file after the
    /// write, `None` for one the write deleted.
    ///
    /// Called under the writer lock, by the writer that holds it: two appends at once would write
    /// the same slots. It writes the records, then the header, with no fsync (W3). O(files): one
    /// open, one read of the header, at most two writes of records and one of the header. It makes
    /// the file, with a random first `seq`, when there is none or it cannot be read.
    ///
    /// # Errors
    /// A name that is not a record file of a campaign of 32 bytes or fewer, or an I/O error. Either
    /// way the journal is made to answer `Gap` for every position: its magic is overwritten in place
    /// or, when that fails, its file is deleted, so that no process takes the missed write for
    /// "nothing changed". When neither works the error is a [`JournalPoisoned`] (check it with
    /// `err.get_ref().is_some_and(|e| e.is::<JournalPoisoned>())`): the journal may still say
    /// "nothing changed", so the caller must treat every position as a `Gap` from then on.
    pub fn append(
        &self,
        files: &[(&str, Option<FileStat>)],
        dir_stats: [Option<FileStat>; 3],
    ) -> io::Result<()> {
        self.append_positioned(files, dir_stats).map(drop)
    }

    /// [`append`](Self::append), answering where the journal stands after it, as
    /// [`position`](Self::position) would read it from the file: the writer holds the lock, so it
    /// is the header it has just written, and the caller needs no second open and read of the
    /// file for it.
    ///
    /// # Errors
    /// As [`append`](Self::append).
    pub(crate) fn append_positioned(
        &self,
        files: &[(&str, Option<FileStat>)],
        dir_stats: [Option<FileStat>; 3],
    ) -> io::Result<Position> {
        crate::span!(crate::span::IO, "journal.append");
        match self.write_records(files, &dir_stats) {
            Ok(position) => Ok(position),
            Err(error) => {
                if self.forget() {
                    Err(error)
                } else {
                    Err(io::Error::other(JournalPoisoned))
                }
            }
        }
    }

    /// Makes every later read a `Gap` and the next append a new generation: overwrites the magic
    /// in place, so the generation stays in the file, else deletes it (which loses the generation:
    /// a file the process cannot write is one no append wrote into). A journal that is not there
    /// is forgotten already. Whether it is now unreadable or gone.
    pub(crate) fn forget(&self) -> bool {
        match OpenOptions::new().write(true).open(&self.path) {
            Ok(file) => {
                write_at(&file, 0, &[0_u8; 8]).is_ok() || std::fs::remove_file(&self.path).is_ok()
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => true,
            Err(_) => std::fs::remove_file(&self.path).is_ok(),
        }
    }

    fn write_records(
        &self,
        files: &[(&str, Option<FileStat>)],
        dir_stats: &[Option<FileStat>; 3],
    ) -> io::Result<Position> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.path)?;
        let (last, generation) = match read_header(&file) {
            Some(head) => (head.seq, head.generation),
            None => (new_base()?, next_generation(&file)?),
        };
        let mut encoded = Vec::with_capacity(files.len() * RECORD_LEN);
        for (s, (logical, stat)) in (last + 1..).zip(files) {
            encode_record(&mut encoded, s, logical, stat.as_ref())?;
        }
        let count = u64::try_from(files.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
        let mut done = 0;
        for (first, run) in runs(last + 1, count) {
            let bytes = usize::try_from(run).map_err(|_| io::ErrorKind::InvalidInput)? * RECORD_LEN;
            let chunk = encoded
                .get(done..done + bytes)
                .ok_or(io::ErrorKind::InvalidInput)?;
            write_at(&file, record_offset(first % JOURNAL_CAP), chunk)?;
            done += bytes;
        }
        let header = encode_header(last + count, generation, dir_stats);
        write_at(&file, 0, &header)?;
        let written = parse_header(&header).ok_or(io::ErrorKind::InvalidData)?;
        Ok(Position {
            seq: written.seq,
            generation: written.generation,
            dir_stats: written.dir_stats,
        })
    }
}

/// The first `seq` of a journal that did not exist: random, so that a position remembered from the
/// file this one replaces is not inside the ring of the new one.
fn new_base() -> io::Result<u64> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(base) = first_base::take() {
        return Ok(base);
    }
    let mut bytes = [0_u8; 8];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(u64::from_le_bytes(bytes) % (SEQ_LIMIT >> 1))
}

/// The generation of a journal whose header cannot be read: 0 for a file with nothing in it (the
/// one this append has just made), else the generation the old header held, read raw whatever else
/// in it is torn, plus one; 1 when the file is too short to hold one.
fn next_generation(file: &File) -> io::Result<u64> {
    let len = file.metadata()?.len();
    if len == 0 {
        return Ok(0);
    }
    let mut raw = [0_u8; 8];
    let old = if len >= GENERATION_AT + 8 && read_at(file, GENERATION_AT, &mut raw).is_ok() {
        u64::from_le_bytes(raw)
    } else {
        0
    };
    Ok(old.saturating_add(1))
}

/// The runs of consecutive slots the `count` records from `first` fall in, each as the number of
/// its first record and its length: a run ends where the ring does.
fn runs(first: u64, count: u64) -> impl Iterator<Item = (u64, u64)> {
    let end = first + count;
    let mut next = first;
    std::iter::from_fn(move || {
        if next >= end {
            return None;
        }
        let run = (end - next).min(JOURNAL_CAP - next % JOURNAL_CAP);
        let at = next;
        next += run;
        Some((at, run))
    })
}

fn big(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn record_offset(slot: u64) -> u64 {
    big(HEADER_LEN) + slot * big(RECORD_LEN)
}

struct Header {
    seq: u64,
    generation: u64,
    dir_stats: [Option<FileStat>; 3],
}

fn read_header(file: &File) -> Option<Header> {
    let mut buf = [0_u8; HEADER_LEN];
    read_at(file, 0, &mut buf).ok()?;
    parse_header(&buf)
}

fn parse_header(buf: &[u8]) -> Option<Header> {
    let mut at = Cursor(buf);
    if at.take(8)? != MAGIC || at.u64()? != LAYOUT {
        return None;
    }
    let seq = at.u64()?;
    if seq >= SEQ_LIMIT {
        return None;
    }
    let generation = at.u64()?;
    let mut dir_stats = [None; DIRS];
    for slot in &mut dir_stats {
        *slot = decode_stat(at.take(STAT_LEN)?);
    }
    Some(Header {
        seq,
        generation,
        dir_stats,
    })
}

fn encode_header(seq: u64, generation: u64, dir_stats: &[Option<FileStat>; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN);
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&LAYOUT.to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&generation.to_le_bytes());
    for stat in dir_stats {
        encode_stat(&mut out, stat.as_ref());
    }
    out
}

fn encode_record(
    out: &mut Vec<u8>,
    seq: u64,
    logical: &str,
    stat: Option<&FileStat>,
) -> io::Result<()> {
    let (kind, name) = RecordKind::from_logical(logical).ok_or(io::ErrorKind::InvalidInput)?;
    let kind_index = KINDS
        .iter()
        .position(|k| *k == kind)
        .and_then(|i| u8::try_from(i).ok())
        .ok_or(io::ErrorKind::InvalidInput)?;
    if name.len() > NAME_LEN {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let name_len = u8::try_from(name.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
    let start = out.len();
    out.extend_from_slice(&seq.to_le_bytes());
    out.push(kind_index);
    out.push(name_len);
    out.extend_from_slice(name.as_bytes());
    out.resize(start + 10 + NAME_LEN, 0);
    encode_stat(out, stat);
    out.resize(start + RECORD_LEN, 0);
    Ok(())
}

/// The record in `bytes` if it is the record number `seq`.
fn decode_record(bytes: &[u8], seq: u64) -> Option<(RecordKind, String)> {
    let mut at = Cursor(bytes);
    if at.u64()? != seq {
        return None;
    }
    let kind = *KINDS.get(usize::from(*at.take(1)?.first()?))?;
    let name_len = usize::from(*at.take(1)?.first()?);
    let name = at.take(NAME_LEN)?.get(..name_len)?;
    Some((kind, kind.logical_of_file(std::str::from_utf8(name).ok()?)))
}

fn encode_stat(out: &mut Vec<u8>, stat: Option<&FileStat>) {
    let Some(stat) = stat else {
        out.resize(out.len() + STAT_LEN, 0);
        return;
    };
    // A modification time before 1970 is kept as 1970, as the snapshot keeps it: the stat then
    // differs from the file's, so the file is read again, which is slow and never wrong.
    let mtime = stat
        .mtime
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let (ctime_sec, ctime_nsec) = stat.ctime.unwrap_or((0, 0));
    out.extend_from_slice(&stat.identity.to_le_bytes());
    out.extend_from_slice(&mtime.as_secs().to_le_bytes());
    out.extend_from_slice(&mtime.subsec_nanos().to_le_bytes());
    out.extend_from_slice(&u32::from(stat.ctime.is_some()).to_le_bytes());
    out.extend_from_slice(&stat.size.to_le_bytes());
    out.extend_from_slice(&ctime_sec.to_le_bytes());
    out.extend_from_slice(&ctime_nsec.to_le_bytes());
}

/// The stat in 48 bytes, or `None` for the all-zero stat that stands for a missing one (a real
/// stat has a modification time after 1970).
fn decode_stat(bytes: &[u8]) -> Option<FileStat> {
    if bytes.iter().all(|b| *b == 0) {
        return None;
    }
    let mut at = Cursor(bytes);
    let identity = at.u64()?;
    let secs = at.u64()?;
    let nanos = at.u32()?;
    let has_ctime = at.u32()? != 0;
    let size = at.u64()?;
    let ctime = (at.i64()?, at.i64()?);
    Some(FileStat {
        identity,
        mtime: std::time::UNIX_EPOCH + std::time::Duration::new(secs, nanos),
        size,
        ctime: has_ctime.then_some(ctime),
    })
}

/// A cursor over bytes: every read is checked, so a short or garbled record is `None`.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
}

/// Reads `buf` at `offset`: a seek and a read, on a handle this call opened.
fn read_at(mut file: &File, offset: u64, buf: &mut [u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(buf)
}

/// Writes `bytes` at `offset`: a seek and a write, on a handle this call opened.
fn write_at(mut file: &File, offset: u64, bytes: &[u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_position_an_append_answers_is_the_one_the_file_says() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        std::fs::create_dir(dir.path().join(".rdm")).expect("the .rdm directory");
        let journal = Journal::open(dir.path());
        let stat = |n: u32| FileStat {
            identity: u64::from(n),
            mtime: std::time::UNIX_EPOCH
                + std::time::Duration::new(1_700_000_000 + u64::from(n), n),
            size: u64::from(n),
            ctime: Some((i64::from(n), 7)),
        };
        let dirs = [Some(stat(1)), None, Some(stat(3))];
        let files = [("nodes/a.json", Some(stat(4))), ("_comments/b.json", None)];
        for _ in 0..3 {
            let answered = journal.append_positioned(&files, dirs).expect("appends");
            let read = journal.position().expect("a journal that reads");
            assert_eq!(answered, read);
        }
    }

    fn new_dir() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a temporary directory");
        std::fs::create_dir(dir.path().join(".rdm")).expect("the .rdm directory");
        dir
    }

    fn append_named(journal: &Journal, n: u64) {
        let names: Vec<String> = (0..n).map(|i| format!("nodes/n{i}.json")).collect();
        let files: Vec<_> = names.iter().map(|n| (n.as_str(), None)).collect();
        journal.append(&files, [None; 3]).expect("appends");
    }

    fn named(n: u64) -> Vec<(RecordKind, String)> {
        (0..n)
            .map(|i| (RecordKind::Node, format!("nodes/n{i}.json")))
            .collect()
    }

    #[test]
    fn since_start_answers_across_the_slot_where_the_ring_wraps_and_a_gap_for_every_full_turn() {
        // The first `seq` is fixed, so each case is where it says whatever the random base. A
        // ring holds CAP records: a journal of CAP records or more is a gap.
        let cap = JOURNAL_CAP;
        for (base, count, complete, what) in [
            // Records in slots CAP-2, CAP-1, 0, 1, 2: across the end of the ring.
            (5 * cap - 3, 5, true, "across slot CAP-1 to 0"),
            // The first record is slot 0, and the last is slot CAP-2.
            (4 * cap - 1, cap - 1, true, "from slot 0 to CAP-2"),
            // The first record is slot CAP-1, and the ring ends one record short of full.
            (
                3 * cap - 2,
                cap - 1,
                true,
                "from slot CAP-1, just short of full",
            ),
            (7 * cap, cap - 1, true, "from slot 1"),
            // Exactly one, two and three turns of the ring, from a base on and off the boundary.
            (6 * cap - 1, cap, false, "one turn from slot 0"),
            (6 * cap, cap, false, "one turn from slot 1"),
            (6 * cap - 3, 2 * cap, false, "two turns across the end"),
            (6 * cap, 3 * cap, false, "three turns"),
        ] {
            let dir = new_dir();
            let journal = Journal::open(dir.path());
            first_base::set(base);
            append_named(&journal, count);
            let want = if complete {
                Since::Changes(named(count))
            } else {
                Since::Gap
            };
            assert_eq!(journal.since_start(), want, "{what}");
        }
    }

    #[test]
    fn the_generation_is_zero_for_the_first_journal_and_one_more_for_each_recreation() {
        let dir = new_dir();
        let journal = Journal::open(dir.path());
        let generation = || journal.position().map(|p| p.generation);
        assert_eq!(generation(), None);
        append_named(&journal, 2);
        assert_eq!(generation(), Some(0), "a journal made where none was");
        append_named(&journal, 2);
        assert_eq!(generation(), Some(0), "an append is not a recreation");
        assert!(journal.forget());
        assert_eq!(generation(), None, "forgotten: unreadable");
        assert_eq!(journal.since_start(), Since::Gap);
        append_named(&journal, 1);
        assert_eq!(generation(), Some(1), "recreated once");
        for want in [2, 3] {
            assert!(journal.forget());
            append_named(&journal, 1);
            assert_eq!(generation(), Some(want));
        }
        // A file the engine never wrote a header into, or tore, is nonzero, never 0.
        let path = layout::journal_path(dir.path());
        for torn in [vec![1_u8; 5], vec![0xFF; 100], vec![0xFF; 24]] {
            std::fs::write(&path, &torn).expect("a torn file");
            append_named(&journal, 1);
            assert!(generation().is_some_and(|g| g > 0), "{} bytes", torn.len());
        }
        // A file with nothing in it is a journal being made.
        std::fs::write(&path, []).expect("an empty file");
        append_named(&journal, 1);
        assert_eq!(generation(), Some(0));
        // A file of the previous layout has no generation: it reads as a gap, then as nonzero.
        let mut old = vec![0_u8; HEADER_LEN];
        old[..8].copy_from_slice(&MAGIC);
        old[8..16].copy_from_slice(&1_u64.to_le_bytes());
        std::fs::write(&path, &old).expect("a layout-1 file");
        assert_eq!(generation(), None);
        append_named(&journal, 1);
        assert!(generation().is_some_and(|g| g > 0));
    }

    #[test]
    fn since_start_answers_every_record_of_a_new_journal_and_a_gap_once_the_ring_wrapped() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        std::fs::create_dir(dir.path().join(".rdm")).expect("the .rdm directory");
        let journal = Journal::open(dir.path());
        let named =
            |n: usize| -> Vec<String> { (0..n).map(|i| format!("nodes/n{i}.json")).collect() };
        let append = |names: &[String]| {
            let files: Vec<_> = names.iter().map(|n| (n.as_str(), None)).collect();
            journal.append(&files, [None; 3]).expect("appends");
        };
        assert_eq!(journal.since_start(), Since::Gap, "no journal");
        // Counts that cross a chunk, and a ring end whatever the random first `seq`.
        for n in [1, 3, 64, 65, 200, 5_000] {
            std::fs::remove_file(layout::journal_path(dir.path())).ok();
            let names = named(n);
            append(&names[..n / 2]);
            append(&names[n / 2..]);
            let want: Vec<_> = names
                .iter()
                .map(|f| (RecordKind::Node, f.clone()))
                .collect();
            assert_eq!(journal.since_start(), Since::Changes(want), "{n} records");
        }
        append(&named(5_000));
        assert_eq!(journal.since_start(), Since::Gap, "the ring wrapped");
    }
}
