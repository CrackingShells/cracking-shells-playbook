//! Campaign generation: a master campaign written through the store's own create and amend API,
//! keyed by `(nodes, history, seed, generator SHA)`. Owner: `bench_generator`.

use std::io;
use std::path::{Path, PathBuf};

use crate::not_implemented;

const OWNER: &str = "bench_generator";

/// What a master campaign is made of. `history` is the multiplier of the history ladder:
/// 1 is fresh (one amendment per node, no comments), 10 is aged (ten amendments and two comments
/// per node).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Spec {
    /// Number of nodes.
    pub nodes: u32,
    /// The history multiplier, 1 or 10.
    pub history: u32,
    /// Seed of the generator's names and order keys.
    pub seed: u64,
}

/// What `generate` recounted of the campaign it wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    /// The spec that was generated.
    pub spec: Spec,
    /// Nodes written.
    pub nodes: u64,
    /// Amendment files written.
    pub amendments: u64,
    /// Comment files written.
    pub comments: u64,
    /// Files of the campaign in all: the x of the slope of SQ1 and SQ2.
    pub files: u64,
    /// Hex digest over the sorted relative paths and file bytes.
    pub master_hash: String,
    /// Hex digest of the generator's own source, the last part of the master's key.
    pub generator_sha: String,
    /// Time `generate` took, in ns.
    pub elapsed_ns: u64,
}

impl Meta {
    /// One `key=value` line, for the `generate` subcommand.
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "nodes={} history={} seed={} amendments={} comments={} files={} master_hash={} generator_sha={} elapsed_ns={}",
            self.nodes,
            self.spec.history,
            self.spec.seed,
            self.amendments,
            self.comments,
            self.files,
            self.master_hash,
            self.generator_sha,
            self.elapsed_ns
        )
    }
}

/// Write the campaign `spec` describes into `dest`, through the store only.
///
/// # Errors
///
/// Returns the I/O error of the first failed write. Until `bench_generator` fills this in, it
/// always fails and names that leaf.
pub fn generate(spec: &Spec, dest: &Path) -> io::Result<Meta> {
    let _ = (spec, dest);
    Err(not_implemented(OWNER))
}

/// The directory holding masters, run copies and scratch: `RDM_BENCH_HOME`, else `.rdm-bench` in the
/// working directory. Ignored by git.
#[must_use]
pub fn bench_home() -> PathBuf {
    std::env::var_os("RDM_BENCH_HOME").map_or_else(|| PathBuf::from(".rdm-bench"), PathBuf::from)
}

/// Where the master of `spec` lives. `bench_generator` appends the generator SHA to the name, so a
/// changed generator never reuses an old master.
#[must_use]
pub fn master_path(spec: &Spec) -> PathBuf {
    bench_home()
        .join("masters")
        .join(format!("n{}-h{}-s{}", spec.nodes, spec.history, spec.seed))
}
