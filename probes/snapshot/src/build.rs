//! Builds the snapshot file from a campaign directory, read through the store.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;

use rdm_engine::cache::CachedCampaign;
use rdm_engine::codec;
use rdm_engine::store::Options;
use rdm_schema::ids::Name;

use crate::layout::{
    BUNDLE_HDR, H_FILE_PAGES, H_INDEX_N, H_LOGICAL_N, H_MAGIC, H_ROOT, KEY_LEN, MAGIC, MAX_LOGICAL,
    PAGE, PAGE_HDR, TABLE_ENTRY, checksum, ENTRY,
};

/// What building cost, by stage, and what it produced.
pub struct Built {
    pub open_ns: u128,
    pub encode_ns: u128,
    pub write_ns: u128,
    pub nodes: usize,
    pub logical_pages: usize,
    pub bytes: u64,
    pub bundle_bytes: u64,
}

fn put_u32(buf: &mut [u8], off: usize, v: usize) -> io::Result<()> {
    let v = u32::try_from(v).map_err(io::Error::other)?;
    buf.get_mut(off..off + 4)
        .ok_or_else(|| io::Error::other("short buffer"))?
        .copy_from_slice(&v.to_le_bytes());
    Ok(())
}

fn put_u64(buf: &mut [u8], off: usize, v: u64) -> io::Result<()> {
    buf.get_mut(off..off + 8)
        .ok_or_else(|| io::Error::other("short buffer"))?
        .copy_from_slice(&v.to_le_bytes());
    Ok(())
}

/// Builds `out` from the campaign at `master`, with `headroom` spare pages.
///
/// # Errors
/// The master does not open or does not decode; a bundle does not fit a page; the file is not
/// writable.
pub fn build(master: &Path, out: &Path, headroom: usize) -> io::Result<Built> {
    let t = Instant::now();
    let slug = Name::parse("camp").map_err(io::Error::other)?;
    let mut handle = CachedCampaign::open(master, &slug, Options::default())
        .map_err(|e| io::Error::other(e.to_string()))?;
    let store = handle.read().map_err(|e| io::Error::other(e.to_string()))?;
    let open_ns = t.elapsed().as_nanos();

    let t = Instant::now();
    let mut amendments: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for a in store.amendments().values() {
        let text = codec::encode(a);
        let mut last = None;
        for c in &a.changes {
            let id = c.node_id.as_str();
            if last != Some(id) {
                amendments.entry(id.to_owned()).or_default().push(text.clone());
                last = Some(id);
            }
        }
    }
    let mut comments: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for c in store.comments().values() {
        comments
            .entry(c.node_id.as_str().to_owned())
            .or_default()
            .push(codec::encode(c));
    }
    let mut bundles: Vec<([u8; KEY_LEN], Vec<u8>)> = Vec::new();
    for node in store.campaign().nodes() {
        let id = node.id();
        let id = id.as_str();
        let mut key = [0_u8; KEY_LEN];
        let k = id.as_bytes();
        key.get_mut(..k.len())
            .ok_or_else(|| io::Error::other("node id longer than the key"))?
            .copy_from_slice(k);
        let node_json = codec::encode(node);
        let rev = store
            .rev(&node.id())
            .map(|r| r.as_str().to_owned())
            .unwrap_or_default();
        let mut extra = String::new();
        for s in amendments.get(id).into_iter().chain(comments.get(id)).flatten() {
            extra.push_str(s);
        }
        let mut b = vec![0_u8; BUNDLE_HDR];
        b.get_mut(..KEY_LEN)
            .ok_or_else(|| io::Error::other("short bundle"))?
            .copy_from_slice(&key);
        put_u32(&mut b, KEY_LEN, node_json.len())?;
        put_u32(&mut b, KEY_LEN + 4, rev.len())?;
        put_u32(&mut b, KEY_LEN + 8, extra.len())?;
        b.extend_from_slice(node_json.as_bytes());
        b.extend_from_slice(rev.as_bytes());
        b.extend_from_slice(extra.as_bytes());
        // The length counts the trailer and the padding that keeps the next bundle 8-aligned, so
        // the last 8 bytes of a bundle of `len` bytes are always its checksum.
        let total = (b.len() + 8).next_multiple_of(8);
        put_u32(&mut b, KEY_LEN + 12, total)?;
        b.resize(total - 8, 0);
        let ck = checksum(&b);
        b.extend_from_slice(&ck.to_le_bytes());
        bundles.push((key, b));
    }
    bundles.sort_by(|a, b| a.0.cmp(&b.0));
    let encode_ns = t.elapsed().as_nanos();
    drop(handle);

    let t = Instant::now();
    let n = bundles.len();
    // Lay the bundles onto logical pages in key order.
    let cap = PAGE - PAGE_HDR;
    let mut placed: Vec<(usize, usize)> = Vec::with_capacity(n);
    let (mut logical, mut off) = (0_usize, 0_usize);
    let mut bundle_bytes = 0_u64;
    for (_, b) in &bundles {
        if b.len() > cap {
            return Err(io::Error::other("a bundle is larger than a page"));
        }
        if off + b.len() > cap {
            logical += 1;
            off = 0;
        }
        placed.push((logical, PAGE_HDR + off));
        off += b.len();
        bundle_bytes += u64::try_from(b.len()).map_err(io::Error::other)?;
    }
    let l_count = logical + 1;
    if l_count > MAX_LOGICAL {
        return Err(io::Error::other("more logical pages than one page table holds"));
    }
    let index_pages = (n * ENTRY).div_ceil(PAGE);
    let table_phys = 1 + index_pages;
    let heap_base = table_phys + 1;
    let used = heap_base + l_count;
    let file_pages = used + headroom;

    let mut img = vec![0_u8; used * PAGE];
    put_u64(&mut img, H_MAGIC, MAGIC)?;
    put_u64(&mut img, H_FILE_PAGES, u64::try_from(file_pages).map_err(io::Error::other)?)?;
    put_u64(&mut img, H_INDEX_N, u64::try_from(n).map_err(io::Error::other)?)?;
    put_u64(&mut img, H_LOGICAL_N, u64::try_from(l_count).map_err(io::Error::other)?)?;
    let slot = *H_ROOT.first().ok_or_else(|| io::Error::other("no root slot"))?;
    put_u64(&mut img, slot, 1)?;
    put_u64(&mut img, slot + 8, u64::try_from(table_phys).map_err(io::Error::other)?)?;
    put_u64(&mut img, slot + 16, 1)?;
    put_u64(&mut img, table_phys * PAGE, 1)?;
    for l in 0..l_count {
        let e = table_phys * PAGE + PAGE_HDR + l * TABLE_ENTRY;
        put_u64(&mut img, e, u64::try_from(heap_base + l).map_err(io::Error::other)?)?;
        put_u64(&mut img, e + 8, 1)?;
        put_u64(&mut img, (heap_base + l) * PAGE, 1)?;
    }
    for (i, ((key, b), (l, o))) in bundles.iter().zip(&placed).enumerate() {
        let e = PAGE + i * ENTRY;
        img.get_mut(e..e + KEY_LEN)
            .ok_or_else(|| io::Error::other("index overflow"))?
            .copy_from_slice(key);
        put_u32(&mut img, e + KEY_LEN, *l)?;
        put_u32(&mut img, e + KEY_LEN + 4, *o)?;
        put_u32(&mut img, e + KEY_LEN + 8, b.len())?;
        let at = (heap_base + l) * PAGE + o;
        img.get_mut(at..at + b.len())
            .ok_or_else(|| io::Error::other("heap overflow"))?
            .copy_from_slice(b);
    }
    let mut f = OpenOptions::new().write(true).create_new(true).open(out)?;
    f.write_all(&img)?;
    f.set_len(u64::try_from(file_pages * PAGE).map_err(io::Error::other)?)?;
    f.sync_all()?;
    Ok(Built {
        open_ns,
        encode_ns,
        write_ns: t.elapsed().as_nanos(),
        nodes: n,
        logical_pages: l_count,
        bytes: u64::try_from(file_pages * PAGE).map_err(io::Error::other)?,
        bundle_bytes,
    })
}
