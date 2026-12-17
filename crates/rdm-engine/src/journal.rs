//! The change journal (R01, 4.4): the records the last writes changed, in a ring under `.rdm/`, so
//! that a writer asks what others changed since a sequence number instead of scanning the campaign.
//!
//! Declared here with its answer to the question and nothing else: `since` returns [`Since::Gap`],
//! the fallback R01 3.3 defines for a journal that cannot answer, so the callers behave as they do
//! without a journal. The `change_journal` leaf adds the file, `open` and `append`.

use std::path::{Path, PathBuf};

use crate::layout::{self, RecordKind};

/// What the journal says changed since a sequence number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Since {
    /// The records written since, by kind and logical name.
    Changes(Vec<(RecordKind, String)>),
    /// The journal cannot say: the ring overran, the layout or the magic differs, or a record is
    /// torn. The caller falls back to checking the nodes it reads.
    Gap,
}

/// The change journal of one campaign, the file `.rdm/journal`.
#[derive(Debug)]
pub struct Journal {
    path: PathBuf,
}

impl Journal {
    /// The journal of the campaign at `root`. Reads and creates nothing yet: the `change_journal`
    /// leaf gives it the ring.
    #[must_use]
    pub fn open(root: &Path) -> Self {
        Self {
            path: layout::journal_path(root),
        }
    }

    /// What changed after the write numbered `seq`. Always [`Since::Gap`] until the ring exists.
    #[must_use]
    pub fn since(&self, seq: u64) -> Since {
        let _ = (&self.path, seq);
        Since::Gap
    }
}

#[cfg(test)]
mod tests {
    use super::{Journal, Since};
    use std::path::Path;

    #[test]
    fn a_journal_with_no_ring_has_a_gap_for_every_sequence() {
        let journal = Journal::open(Path::new("c"));
        assert_eq!(journal.since(0), Since::Gap);
        assert_eq!(journal.since(u64::MAX), Since::Gap);
    }
}
