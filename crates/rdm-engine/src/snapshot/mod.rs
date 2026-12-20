//! The shared snapshot (`store.md`, §Snapshot): one file, `.rdm/snapshot`, that the processes
//! reading a campaign share instead of each holding a copy of it.
//!
//! A [`SnapshotReader`] answers per-node and per-query calls from the file with positional reads,
//! takes no lock to read, and holds no store. The writers' step is [`publish_written`]; a reader
//! brings the file up to a changed record file under the lock for one light patch, and a change of
//! shape is rebuilt off the lock and installed by a rename (see [`crate::lock`] for the roles). The file is
//! derived data: delete it and every reader falls back to a store of its own.
//!
//! # Layout
//!
//! Pages of 64 KiB. Page 0 holds the magic, the layout version and two root slots; a slot names the
//! table of the generation and carries a check word, so a slot torn by a partial write is rejected
//! and the other one is used. Every other page starts with a stamp. The content is a *logical byte
//! space* cut into pages, which the table maps to physical pages with the stamp each must hold:
//!
//! ```text
//! 0      meta (256 bytes)            tree_rev, git stamp, times, where each section is
//! 256    heap                        one bundle per node: rev, the node, its amendments and comments
//!        files, extra files          one record per record file: signature, digest; sorted, then
//!                                    the files added since the last full publish
//!        nodes                       one record per node, sorted by id: parent, order, rev, bundle
//!        diagnostics                 a JSON list
//! ```
//!
//! # Protocol
//!
//! A page is never overwritten while a live root names it. A new page gets its stamp first and
//! then its bytes; the root is written last. A reader copies the bytes and then reads the stamp
//! again: a copy that overlapped a rewrite sees a stamp that is not the one the table promised and
//! starts over from the root. Pages a newer generation replaced are written again only after a
//! grace period ([`crate::store::Options::snapshot_grace`]). Every bundle ends with a checksum, a
//! second oracle independent of the stamps.
//!
//! The one writer is whichever process holds `.rdm/lock`, and it writes only to the file at
//! `.rdm/snapshot` at that moment: the header holds an id, and a reader that finds another id at the
//! path opens the file again.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rdm_schema::campaign::Diagnostic;
use rdm_schema::error::{Rule, StoreError};
use rdm_schema::ids::{Name, NodeId, Rev, SubtreeRev, TreeRev};
use rdm_schema::links::RecordRef;
use rdm_schema::stored::{Amendment, Comment, Directory, Leaf, Node, Reference, Step};
use rdm_schema::validate::check_node;
use serde_json::Value;

use crate::cache::{CachedCampaign, digest, is_racy, kept, listed_files};
use crate::clock::{unix_ms, unix_nanos};
use crate::codec::{Stored, decode, encode, json_value};
use crate::fs::{Durability, FileStat, Fs};
use crate::gitstamp::GitStamp;
use crate::layout::{self, RecordKind, check_stem};
use crate::lock::observe::{Event, event};
use crate::lock::{Role, take};
use crate::rev;
use crate::store::{Options, Store, io_error, mark_diagnostics_of, removed_items};
use crate::watch::Watch;

mod format;
mod live;
mod publish;
mod reader;
mod rebuild;
#[cfg(feature = "test-support")]
mod test_support;
mod txn;

pub(crate) use publish::{publish_full, publish_written};
pub use reader::{Answer, SnapshotReader};
#[cfg(feature = "test-support")]
pub use test_support::{plant_foreign_hash, plant_old_layout, plant_torn_page, publishes};
pub(crate) use txn::Pool;

const PAGE: u64 = 64 * 1024;
const HEAD: u64 = 16;
const CAP: u64 = PAGE - HEAD;
const MAGIC: &[u8; 8] = b"RDMSNAP\x01";
/// The layout of the file. 4: the `tree_rev` it stores is a multiset hash (the revisions leaf), so a
/// snapshot of layout 3 holds a value in the old form and is rebuilt, never read.
const LAYOUT: u32 = 4;
const SLOT_LEN: u64 = 16 * 1024;
const SLOTS: [u64; 2] = [4096, 4096 + SLOT_LEN];
const DIRTY_AT: u64 = 16;
/// Where the fingerprint of the hash that built the snapshot is, in the header.
const FINGERPRINT_AT: u64 = 24;
/// Where the file id is, in the header: it tells a reader that the file at the path was replaced.
const FILE_ID_AT: u64 = 32;
const ROOT_LEN: u64 = SLOTS[1] + SLOT_LEN;

const META_LEN: usize = 256;
pub(super) const NODE_REC: usize = 96;
const FILE_REC: usize = 96;
const STAT_LEN: usize = 48;
/// The files added since the last full publish that fit beside the sorted ones; past this the next
/// change publishes in full.
const EXTRA_CAP: u64 = 4096;
const CHUNK: u64 = 512;
const FLUSH_PAGES: usize = 128;
/// How often a read starts over from the root after a stamp or a checksum disagreed, before the
/// reader gives the snapshot up for this call.
const RETRIES: usize = 64;
/// How often an opener that finds no usable snapshot, while another process rebuilds it, looks
/// again.
const OPEN_POLL: Duration = Duration::from_millis(50);
/// How long a reader that found a rebuild under way elsewhere leaves repairs alone: each try would
/// take the writer lock for nothing.
const BUILD_HOLDOFF: Duration = Duration::from_millis(200);
/// The hold-off after a dropped rebuild doubles with each drop in a row, up to this many times: 200
/// ms to 12.8 s.
const MAX_DROP_DOUBLINGS: u32 = 6;
/// How many files a reader keeps for its next call when the lock was another process's; past it the
/// next call about the tree checks every file.
const PENDING_MAX: usize = 4096;

// ---------------------------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------------------------

fn big(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn small(n: u64) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

// ---------------------------------------------------------------------------------------------
// What a call can fail with inside the snapshot

#[derive(Debug)]
enum Fault {
    /// A page held another stamp than the table promised: start again from the root.
    Torn,
    /// A bundle failed its checksum: start again from the root.
    Sum,
    /// The snapshot cannot answer: not there, not of this layout, or damaged for good.
    Invalid(&'static str),
    /// A file of the campaign is refused, naming it: the contract of every read path.
    Store(StoreError),
}

impl From<io::Error> for Fault {
    fn from(_: io::Error) -> Self {
        Fault::Invalid("the snapshot file could not be read")
    }
}

impl From<StoreError> for Fault {
    fn from(e: StoreError) -> Self {
        Fault::Store(e)
    }
}

/// What one reader did, for the report: not part of any answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReaderStats {
    /// Times a page held another stamp than the table promised, and the read started again.
    pub stamp_retries: u64,
    /// Times a bundle failed its checksum, and the read started again.
    pub checksum_failures: u64,
    /// Calls answered from a store of the reader's own, for want of a usable snapshot.
    pub fallbacks: u64,
    /// Times this reader brought the snapshot up to the files under the lock.
    pub republishes: u64,
    /// Times this reader rebuilt the snapshot and installed it.
    pub full_publishes: u64,
    /// Answers given from the snapshot as it was, after the wait for a republish ran out.
    pub stale_answers: u64,
    /// Instrumentation for the bench, not part of any answer: calls answered from the snapshot, and
    /// the time they spent after the lookup in checking the answer against the files, the watcher
    /// and the git stamp, in ns. It costs two clock reads a call.
    pub calls: u64,
    pub check_ns: u64,
}
