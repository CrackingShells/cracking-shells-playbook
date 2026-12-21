//! The span sites the read-path study needs, and the test that keeps them in the tree.
//!
//! `EXPECTED` is the list of `(source file, block name, track)` that `seams.py` and `stages.csv`
//! read. The names are frozen: a stage is renamed here and in its consumers together, never in the
//! source alone. A name is `<function>[.<sub-stage>]`. The track is the name of a constant of
//! [`span`](mod@crate::span).
//!
//! A track is the kind of work a block's own (exclusive) time is made of. The call surface and the
//! blocks that only hand work to the blocks nested in them are on `CALL`; the file system stages
//! are on `IO`, which includes the calls no span covers (list, fsync, directory sync, which
//! `CountingFs` times at the `Fs` boundary); digest, decode, rev, build, clone, apply, plan, encode
//! and `tree_rev` are on `COMPUTE`.
//!
//! The test reads the sources, so it needs none of the profiler's bodies. It reads every file of
//! `SOURCES`, so a span in a file that is not listed there is not missed: add the file to `SOURCES`
//! when it gets its first span. A file of `snapshot/` is named with its directory; a file of
//! `rdm-schema` (`campaign/mod.rs`) is named from its `src/`, and `seams.py` looks for it there too.

/// The files that may hold span sites, by the path from `src/` that `EXPECTED` gives them. A file
/// of `snapshot/` is named with its directory, because `publish.rs` is also a file of `src/`.
const SOURCES: &[(&str, &str)] = &[
    ("cache.rs", include_str!("cache.rs")),
    ("store.rs", include_str!("store.rs")),
    ("rev.rs", include_str!("rev.rs")),
    ("write.rs", include_str!("write.rs")),
    ("lock.rs", include_str!("lock.rs")),
    ("journal.rs", include_str!("journal.rs")),
    ("snapshot/format.rs", include_str!("snapshot/format.rs")),
    ("snapshot/live.rs", include_str!("snapshot/live.rs")),
    ("snapshot/mod.rs", include_str!("snapshot/mod.rs")),
    ("snapshot/publish.rs", include_str!("snapshot/publish.rs")),
    ("snapshot/reader.rs", include_str!("snapshot/reader.rs")),
    ("snapshot/rebuild.rs", include_str!("snapshot/rebuild.rs")),
    ("snapshot/txn.rs", include_str!("snapshot/txn.rs")),
    (
        "campaign/mod.rs",
        include_str!("../../rdm-schema/src/campaign/mod.rs"),
    ),
];

fn source_of(file: &str) -> Option<&'static str> {
    SOURCES
        .iter()
        .find_map(|(name, text)| (*name == file).then_some(*text))
}

/// Every site: the file, the block name and the track.
const EXPECTED: &[(&str, &str, &str)] = &[
    // The `CachedCampaign` entry points.
    ("cache.rs", "cached.open", "CALL"),
    ("cache.rs", "cached.read", "CALL"),
    ("cache.rs", "cached.recover", "CALL"),
    ("cache.rs", "cached.replace", "CALL"),
    ("cache.rs", "cached.create", "CALL"),
    ("cache.rs", "cached.move_node", "CALL"),
    ("cache.rs", "cached.delete_subtree", "CALL"),
    ("cache.rs", "cached.comment", "CALL"),
    ("cache.rs", "cached.batch", "CALL"),
    ("cache.rs", "cached.publish_snapshot", "CALL"),
    // The revalidation of the entries.
    ("cache.rs", "entries.revalidate", "CALL"),
    ("cache.rs", "sync_kind", "IO"),
    ("cache.rs", "load_file", "CALL"),
    ("cache.rs", "load_file.stat", "IO"),
    ("cache.rs", "load_file.read", "IO"),
    ("cache.rs", "load_file.digest", "COMPUTE"),
    ("cache.rs", "load_file.decode", "COMPUTE"),
    ("cache.rs", "load_file.rev", "COMPUTE"),
    // The derived views `Entries::build` makes: the fields of `State`.
    ("cache.rs", "entries.build", "COMPUTE"),
    ("cache.rs", "entries.build.campaign", "COMPUTE"),
    ("cache.rs", "entries.build.revs", "COMPUTE"),
    ("cache.rs", "entries.build.comments", "COMPUTE"),
    ("cache.rs", "entries.build.amendments", "COMPUTE"),
    ("cache.rs", "entries.build.file_diags", "COMPUTE"),
    ("cache.rs", "entries.build.reverse", "COMPUTE"),
    ("cache.rs", "entries.build.ops", "COMPUTE"),
    ("store.rs", "store.diagnostics", "COMPUTE"),
    ("rev.rs", "rev.tree_rev", "COMPUTE"),
    ("rev.rs", "rev.delta", "COMPUTE"),
    ("rev.rs", "rev.build", "COMPUTE"),
    // The stages of `Store::run`.
    ("write.rs", "store.run", "CALL"),
    ("write.rs", "run.barrier", "IO"),
    ("write.rs", "run.validate_reads", "IO"),
    ("write.rs", "run.apply_files", "COMPUTE"),
    ("write.rs", "run.catch_up", "CALL"),
    ("store.rs", "run.tick_wait", "IO"),
    ("write.rs", "run.apply", "COMPUTE"),
    ("write.rs", "run.check_scoped", "COMPUTE"),
    ("write.rs", "run.rollback", "COMPUTE"),
    ("write.rs", "run.plan", "COMPUTE"),
    ("write.rs", "run.encode", "COMPUTE"),
    ("write.rs", "run.apply_plan", "IO"),
    ("write.rs", "apply_plan.intent", "IO"),
    ("write.rs", "apply_plan.publish", "IO"),
    ("write.rs", "run.publish_snapshot", "IO"),
    ("write.rs", "run.commit", "COMPUTE"),
    ("write.rs", "run.tree_rev", "COMPUTE"),
    ("lock.rs", "lock.acquire", "IO"),
    // The change journal.
    ("journal.rs", "journal.append", "IO"),
    ("journal.rs", "journal.catch_up", "IO"),
    // The snapshot's writer.
    ("snapshot/publish.rs", "snapshot.find_files", "IO"),
    (
        "snapshot/publish.rs",
        "snapshot.diagnostics_edit",
        "COMPUTE",
    ),
    ("snapshot/publish.rs", "snapshot.tree_rev", "COMPUTE"),
    ("snapshot/txn.rs", "snapshot.splice_nodes", "IO"),
    // The mutators of `rdm-schema`'s `Campaign`: a file of `rdm-schema/src`.
    ("campaign/mod.rs", "campaign.insert", "COMPUTE"),
    ("campaign/mod.rs", "campaign.remove", "COMPUTE"),
];

/// The block name and the track of one `span!(...)` call, as written in the source.
#[derive(Debug, PartialEq, Eq)]
struct Call {
    name: String,
    track: String,
}

/// The text of a call's argument list, from just after its `(` to the matching `)`.
fn argument_list(after_open: &str) -> Option<&str> {
    let mut depth = 1_usize;
    for (at, c) in after_open.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return after_open.get(..at);
                }
            }
            _ => {}
        }
    }
    None
}

/// The track and the name of a call's arguments: `track, "name"`, with or without a trailing
/// `bytes = n`, or `let mut guard = track, "name"`.
fn parse_call(args: &str) -> Option<Call> {
    let args = args.trim();
    let args = match args.strip_prefix("let mut") {
        Some(named) => named.split_once('=')?.1,
        None => args,
    };
    let mut parts = args.splitn(3, ',');
    let track = parts.next()?.trim().rsplit("::").next()?.to_owned();
    let name = parts.next()?.trim().trim_matches('"').to_owned();
    Some(Call { name, track })
}

/// Every `span!(...)` call in a source file, leaving out the lines that are comments.
fn calls_in(text: &str) -> Vec<Call> {
    let code = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut calls = Vec::new();
    let mut rest: &str = &code;
    while let Some((_, after)) = rest.split_once("span!(") {
        calls.extend(argument_list(after).and_then(parse_call));
        rest = after;
    }
    calls
}

#[test]
fn span_sites_cover_the_stage_list() {
    let mut missing = Vec::new();
    for (file, name, track) in EXPECTED {
        let Some(text) = source_of(file) else {
            missing.push(format!("{file}: not a file this list reads"));
            continue;
        };
        let wanted = Call {
            name: (*name).to_owned(),
            track: (*track).to_owned(),
        };
        if !calls_in(text).contains(&wanted) {
            missing.push(format!("{file}: {name} on {track}"));
        }
    }
    assert!(
        missing.is_empty(),
        "stages with no span on their track: {missing:#?}"
    );
}

/// The list is the whole contract: a span that is not on it would be a row `seams.py` has no name
/// for, and a name listed twice would be two sites that one row cannot tell apart.
#[test]
fn every_span_in_the_files_is_on_the_list() {
    let mut unlisted = Vec::new();
    for (file, text) in SOURCES {
        for call in calls_in(text) {
            let listed = EXPECTED
                .iter()
                .any(|(f, n, t)| f == file && *n == call.name && *t == call.track);
            if !listed {
                unlisted.push(format!("{file}: {} on {}", call.name, call.track));
            }
        }
    }
    assert!(unlisted.is_empty(), "spans not on the list: {unlisted:#?}");
    let mut names: Vec<&str> = EXPECTED.iter().map(|(_, name, _)| *name).collect();
    names.sort_unstable();
    let before = names.len();
    names.dedup();
    assert_eq!(before, names.len(), "a block name is listed twice");
}
