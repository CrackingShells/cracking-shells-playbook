//! A reader's view of the live image, and the queries it answers.

use super::format::*;
use super::*;

// ---------------------------------------------------------------------------------------------
// A reader's view of the live image

pub(super) struct Live {
    pub(super) snap: Snap,
    pub(super) generation: u64,
    pub(super) table: Vec<Slot>,
    pub(super) meta: Meta,
    pub(super) stats: ReaderStats,
    pub(super) pool: Pool,
    /// Inside [`Live::run`]: the stamp of a page is checked once, after the last copy of the
    /// query, not after each.
    deferred: bool,
    /// The pages the query copied from, whose stamps are still to be checked.
    touched: Vec<Slot>,
}

impl Image for Live {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn read_into(&mut self, addr: u64, out: &mut [u8]) -> Result<(), Fault> {
        let defer = if self.deferred {
            Some(&mut self.touched)
        } else {
            None
        };
        self.snap
            .read_logical_into(&self.table, addr, out, &mut self.stats, defer)
    }
}

impl Live {
    pub(super) fn open(root: &Path) -> Result<Self, Fault> {
        let mut live = Self {
            snap: Snap::open(root)?,
            generation: 0,
            table: Vec::new(),
            meta: Meta::default(),
            stats: ReaderStats::default(),
            pool: Pool::default(),
            deferred: false,
            touched: Vec::new(),
        };
        live.follow_root()?;
        Ok(live)
    }

    /// Reads the root, and the table and meta again if a newer generation was published.
    fn follow_root(&mut self) -> Result<(), Fault> {
        if self.generation != 0 && self.snap.peek_generation()? == self.generation {
            return Ok(());
        }
        let root = self.snap.read_root()?;
        if root.generation == self.generation {
            return Ok(());
        }
        self.table = self.snap.load_table(&root, &mut self.stats)?;
        let raw = self
            .snap
            .read_logical(&self.table, 0, META_LEN, &mut self.stats)?;
        self.meta = Meta::decode(&raw).ok_or(Fault::Invalid("the meta is cut short"))?;
        self.generation = root.generation;
        Ok(())
    }

    /// Runs `q` against the newest generation, starting over from the root when a page or a bundle
    /// disagrees with the table, up to [`RETRIES`] times.
    pub(super) fn attempt<T>(
        &mut self,
        q: &impl Fn(&mut Self) -> Result<T, Fault>,
    ) -> Result<T, Fault> {
        self.run(q, true)
    }

    /// [`Live::attempt`] against the generation already held: the root is read only if the query
    /// finds the pages changed.
    pub(super) fn attempt_here<T>(
        &mut self,
        q: &impl Fn(&mut Self) -> Result<T, Fault>,
    ) -> Result<T, Fault> {
        self.run(q, false)
    }

    fn run<T>(
        &mut self,
        q: &impl Fn(&mut Self) -> Result<T, Fault>,
        mut follow: bool,
    ) -> Result<T, Fault> {
        for _ in 0..RETRIES {
            let step = if follow { self.follow_root() } else { Ok(()) };
            follow = true;
            let step = step.and_then(|()| {
                self.deferred = true;
                let answer = q(self);
                self.deferred = false;
                // Whatever `q` made of the bytes counts only if no page was rewritten meanwhile.
                self.verify()?;
                answer
            });
            match step {
                Err(Fault::Torn) => self.generation = 0,
                Err(Fault::Sum) => {
                    self.stats.checksum_failures += 1;
                    self.generation = 0;
                }
                other => return other,
            }
        }
        Err(Fault::Invalid("the snapshot kept changing under a read"))
    }

    /// Checks the stamp of each page the query copied from. A stamp that is still the promised one
    /// shows that no rewrite of the page had begun before it was read, so every copy was whole.
    fn verify(&mut self) -> Result<(), Fault> {
        let mut pages = std::mem::take(&mut self.touched);
        let checked = pages
            .iter()
            .try_for_each(|slot| self.snap.check_stamp(*slot, &mut self.stats));
        pages.clear();
        self.touched = pages;
        checked
    }

    pub(super) fn bundle(&mut self, id: &NodeId) -> Result<Option<(NodeRec, Bundle)>, Fault> {
        let Some((_, rec)) = find_node(self, id.as_str())? else {
            return Ok(None);
        };
        let b = read_bundle(self, &rec)?;
        Ok(Some((rec, b)))
    }
}

/// An answer, and the record files it was made from: what a reader checks against the disk.
pub(super) struct Fetched<T> {
    pub(super) value: T,
    pub(super) files: Vec<(RecordKind, String)>,
}

fn node_file(id: &NodeId) -> (RecordKind, String) {
    (RecordKind::Node, RecordKind::Node.file_name(id))
}

impl Live {
    pub(super) fn node(&mut self, id: &NodeId) -> Result<Fetched<Option<Node>>, Fault> {
        let value = match self.bundle(id)? {
            Some((_, b)) => Some(from_text::<Node>(&RecordKind::Node.logical(id), &b.node)?),
            None => None,
        };
        Ok(Fetched {
            value,
            files: vec![node_file(id)],
        })
    }

    pub(super) fn rev(&mut self, id: &NodeId) -> Result<Fetched<Option<Rev>>, Fault> {
        let value = find_node(self, id.as_str())?.map(|(_, r)| Rev::new(r.rev));
        Ok(Fetched {
            value,
            files: vec![node_file(id)],
        })
    }

    pub(super) fn history<T: Stored>(
        &mut self,
        id: &NodeId,
        kind: RecordKind,
        pick: fn(Bundle) -> Vec<(String, String)>,
    ) -> Result<Fetched<Option<Vec<T>>>, Fault> {
        let Some((_, b)) = self.bundle(id)? else {
            return Ok(Fetched {
                value: None,
                files: vec![node_file(id)],
            });
        };
        let mut files = vec![node_file(id)];
        let mut out = Vec::new();
        for (rid, text) in pick(b) {
            files.push((kind, format!("{rid}.json")));
            out.push(from_text::<T>(&kind.logical(&rid), &text)?);
        }
        Ok(Fetched {
            value: Some(out),
            files,
        })
    }

    pub(super) fn children(&mut self, id: &NodeId) -> Result<Vec<NodeId>, Fault> {
        match find_node(self, id.as_str())? {
            Some((_, rec)) if rec.is_dir => {}
            _ => return Ok(Vec::new()),
        }
        let mut kids: Vec<(String, String)> = Vec::new();
        scan_nodes(self, |r| {
            if r.parent.as_deref() == Some(id.as_str()) {
                kids.push((r.order, r.id));
            }
            Ok(())
        })?;
        kids.sort();
        kids.into_iter()
            .map(|(_, k)| NodeId::parse(&k).map_err(|_| Fault::Invalid("a node id is garbled")))
            .collect()
    }

    pub(super) fn subtree_rev(&mut self, id: &NodeId) -> Result<Option<SubtreeRev>, Fault> {
        let mut all: BTreeMap<String, NodeRec> = BTreeMap::new();
        scan_nodes(self, |r| {
            all.insert(r.id.clone(), r);
            Ok(())
        })?;
        if !all.contains_key(id.as_str()) {
            return Ok(None);
        }
        let mut kids: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
        for r in all.values() {
            if let Some(p) = r.parent.as_deref() {
                kids.entry(p)
                    .or_default()
                    .push((r.order.as_str(), r.id.as_str()));
            }
        }
        // The node and every descendant through directories, each once: `Campaign::subtree`.
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut stack = vec![id.as_str()];
        let mut revs: BTreeMap<NodeId, Rev> = BTreeMap::new();
        while let Some(n) = stack.pop() {
            if !seen.insert(n) {
                continue;
            }
            let Some(rec) = all.get(n) else { continue };
            let nid = NodeId::parse(n).map_err(|_| Fault::Invalid("a node id is garbled"))?;
            revs.insert(nid, Rev::new(rec.rev.clone()));
            if rec.is_dir {
                stack.extend(kids.get(n).into_iter().flatten().map(|(_, k)| *k));
            }
        }
        Ok(Some(rev::subtree_rev(revs.keys(), &revs)))
    }
}
