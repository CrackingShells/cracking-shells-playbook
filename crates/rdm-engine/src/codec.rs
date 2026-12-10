//! The canonical text of a stored record, and the read of any valid text back into the value
//! (`contracts.md`, `Version chain`; `stored-schema.md`, `Files`).
//!
//! One value has one text: the fields in the order of the type, two-space indent, LF, one trailing
//! newline, prose as arrays of lines, the keys the binary does not know after the known ones in
//! the order they came, `null` only where the contract has it. `serde_json` writes that when the
//! types declare the order, so the codec adds the newline and nothing else, and the guards in
//! `tests/codec.rs` hold the rest. Reading takes any valid JSON of the record, whatever its
//! whitespace, line ends, key order or escapes, and keeps what it does not know (I12).
//!
//! Reading is two passes over the bytes and builds no JSON tree: a pre-pass ([`Raw::read`]) that
//! reads the stamp and `kind`, and refuses a key written twice, then one typed pass straight into
//! the record, so nothing is allocated for a value that is not kept.

use rdm_schema::campaign::{Decoded, Diagnostic};
use rdm_schema::error::{Behaviour, NotInVersion, Rule, StoreError};
use rdm_schema::ids::{MALFORMED_ID_TAG, NAME_FORMAT_TAG};
use rdm_schema::stored::{
    Actor, Amendment, Change, Check, Comment, Commit, Criterion, Directory, Extra, History, Leaf,
    Mark, Node, Progress, Reference, Step,
};
use rdm_schema::version_string;
use std::borrow::Cow;
use std::fmt;

use serde::Serialize;
use serde::de::{
    DeserializeOwned, DeserializeSeed, Deserializer, Error as _, MapAccess, SeqAccess, Visitor,
};
use serde_json::Value;

use crate::version::{FormatLayer, layer_of};

/// A stored record the codec reads and writes: a node, a comment or an amendment.
pub trait Stored: Serialize + Sized {
    /// Asks `layer` to read the record: the behaviour of that layer for this kind of file.
    fn decode_by(
        layer: &dyn FormatLayer,
        file: &str,
        raw: &Raw<'_>,
    ) -> Behaviour<Result<Decoded<Self>, StoreError>>;
}

impl Stored for Node {
    fn decode_by(
        layer: &dyn FormatLayer,
        file: &str,
        raw: &Raw<'_>,
    ) -> Behaviour<Result<Decoded<Self>, StoreError>> {
        layer.decode_node(file, raw)
    }
}

impl Stored for Comment {
    fn decode_by(
        layer: &dyn FormatLayer,
        file: &str,
        raw: &Raw<'_>,
    ) -> Behaviour<Result<Decoded<Self>, StoreError>> {
        layer.decode_comment(file, raw)
    }
}

impl Stored for Amendment {
    fn decode_by(
        layer: &dyn FormatLayer,
        file: &str,
        raw: &Raw<'_>,
    ) -> Behaviour<Result<Decoded<Self>, StoreError>> {
        layer.decode_amendment(file, raw)
    }
}

// The readers of the current format. Crate-private: only a layer of the chain calls them, so no
// caller can read a file without the version being checked first.

pub(crate) fn current_node(file: &str, raw: &Raw<'_>) -> Result<Decoded<Node>, StoreError> {
    match raw.head.kind.text() {
        Some("leaf") => {
            typed::<Leaf>(file, raw.bytes).map(|l| scanned(file, l, scan_leaf, Node::Leaf))
        }
        Some("campaign" | "directory") => typed::<Directory>(file, raw.bytes)
            .map(|d| scanned(file, d, scan_directory, Node::Directory)),
        _ => Err(StoreError::invalid(
            file,
            Rule::Kind,
            "`kind` is not `leaf`, `directory` or `campaign`",
        )),
    }
}

pub(crate) fn current_comment(file: &str, raw: &Raw<'_>) -> Result<Decoded<Comment>, StoreError> {
    typed::<Comment>(file, raw.bytes).map(|c| scanned(file, c, scan_comment, |c| c))
}

pub(crate) fn current_amendment(
    file: &str,
    raw: &Raw<'_>,
) -> Result<Decoded<Amendment>, StoreError> {
    typed::<Amendment>(file, raw.bytes).map(|a| scanned(file, a, scan_amendment, |a| a))
}

/// A stored record as a JSON value. The one policy for turning a record into JSON: it cannot
/// fail (every key of a stored type is a string and every value is JSON), so a failure is a
/// broken invariant and panics, rather than turning into a `null` that every record then shares.
pub(crate) fn json_value<T: Serialize + ?Sized>(record: &T) -> Value {
    serde_json::to_value(record).expect("a stored record serialises to JSON")
}

/// A stored record as pretty JSON text, without the trailing newline (see [`json_value`]).
pub(crate) fn json_text<T: Serialize + ?Sized>(record: &T) -> String {
    serde_json::to_string_pretty(record).expect("a stored record serialises to JSON")
}

/// A stored record as compact JSON bytes (see [`json_value`]).
pub(crate) fn json_bytes<T: Serialize + ?Sized>(record: &T) -> Vec<u8> {
    serde_json::to_vec(record).expect("a stored record serialises to JSON")
}

/// The canonical text of a record: ends with exactly one newline.
#[must_use]
pub fn encode<T: Stored>(value: &T) -> String {
    let mut text = json_text(value);
    text.push('\n');
    text
}

/// Reads a record from the bytes of the file `file` (its path relative to the campaign root, which
/// every error and diagnostic names).
///
/// The pre-pass reads the stamp, which picks the layer of the chain (`crate::version`) that reads
/// the record, so nothing of a newer file is interpreted; the layer then reads it in one typed
/// pass.
///
/// # Errors
/// `Invalid` with the rule `parse` when the bytes are not JSON or not an object of the record
/// (the detail ends with the line and column of the fault, as serde_json writes it),
/// `schema_version` or `unknown_format` for the stamp, `kind`, `malformed_id` or `name_format`
/// when that field is the fault, `not_in_version` when the layer lacks the behaviour;
/// `NewerFormat` when the file is newer than the binary.
pub fn decode<T: Stored>(file: &str, bytes: &[u8]) -> Result<Decoded<T>, StoreError> {
    // Editors that write a UTF-8 byte order mark (PowerShell 5, older Notepad): one is skipped.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let raw = Raw::read(file, bytes)?;
    let (found, layer) = layer_of(file, &raw.head)?;
    match T::decode_by(layer, file, &raw) {
        Ok(decoded) => decoded,
        Err(NotInVersion { behaviour }) => Err(StoreError::invalid(
            file,
            Rule::NotInVersion,
            format!("`{behaviour}` is not in format {}", version_string(found)),
        )),
    }
}

/// A file's bytes with what the pre-pass found in them: what a layer of the chain reads.
pub struct Raw<'a> {
    bytes: &'a [u8],
    head: Head<'a>,
}

/// What the pre-pass keeps of the top-level object: the two fields every layer is chosen by.
#[derive(Debug, Default)]
pub struct Head<'a> {
    pub(crate) version: Field<'a>,
    pub(crate) kind: Field<'a>,
    object: bool,
}

/// A top-level field the pre-pass reads: absent, a string (borrowed from the bytes unless it
/// has escapes), or any other JSON value.
#[derive(Debug, Default)]
pub enum Field<'a> {
    #[default]
    Absent,
    Text(Cow<'a, str>),
    Other,
}

impl Field<'_> {
    /// The string the field holds, when it holds one.
    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Self::Text(t) => Some(t),
            Self::Absent | Self::Other => None,
        }
    }
}

impl<'a> Raw<'a> {
    /// The bytes of the file, without a byte order mark.
    #[must_use]
    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// The pre-pass: one streaming pass that builds no tree. It reads the stamp and `kind`,
    /// and refuses a key written twice in one object, at any level: the later value would win
    /// silently, even for a known field, and a clean git merge can leave two. The error names
    /// the key's JSON pointer.
    fn read(file: &str, bytes: &'a [u8]) -> Result<Self, StoreError> {
        let mut walk = Walk::default();
        let mut head = Head::default();
        let mut de = serde_json::Deserializer::from_slice(bytes);
        Pre {
            walk: &mut walk,
            top: Some(&mut head),
        }
        .deserialize(&mut de)
        .and_then(|()| de.end())
        .map_err(|e| StoreError::invalid(file, Rule::Parse, e.to_string()))?;
        if !head.object {
            return Err(StoreError::invalid(
                file,
                Rule::Parse,
                "the file is not a JSON object",
            ));
        }
        Ok(Self { bytes, head })
    }
}

/// One step of a JSON pointer: an object key or an array index.
pub(crate) enum Seg<'a> {
    Key(Cow<'a, str>),
    Idx(usize),
}

/// The RFC 6901 pointer of `path`, then of `last` when it is given.
fn pointer(path: &[Seg<'_>], last: Option<&str>) -> String {
    let mut pointer = String::new();
    for seg in path {
        pointer.push('/');
        match seg {
            // RFC 6901: `~` is `~0` and `/` is `~1`, in that order.
            Seg::Key(k) => pointer.push_str(&k.replace('~', "~0").replace('/', "~1")),
            Seg::Idx(i) => pointer.push_str(&i.to_string()),
        }
    }
    if let Some(key) = last {
        pointer.push('/');
        pointer.push_str(&key.replace('~', "~0").replace('/', "~1"));
    }
    pointer
}

/// The state of the pre-pass: the keys of every object open now (one stack, each object's keys
/// from its own base), and the path to the value being read, which is rendered only for an error.
#[derive(Default)]
struct Walk<'a> {
    keys: Vec<Cow<'a, str>>,
    path: Vec<Seg<'a>>,
}

/// Reads one value of the pre-pass. `top` is the head, for the top-level object only.
struct Pre<'w, 'a> {
    walk: &'w mut Walk<'a>,
    top: Option<&'w mut Head<'a>>,
}

impl<'a> DeserializeSeed<'a> for Pre<'_, 'a> {
    type Value = ();

    fn deserialize<D: Deserializer<'a>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}

impl<'a> Visitor<'a> for Pre<'_, 'a> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("any valid JSON value")
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'a>>(self, mut seq: A) -> Result<(), A::Error> {
        let walk = self.walk;
        let mut index = 0;
        loop {
            walk.path.push(Seg::Idx(index));
            let more = seq
                .next_element_seed(Pre {
                    walk: &mut *walk,
                    top: None,
                })?
                .is_some();
            walk.path.pop();
            if !more {
                return Ok(());
            }
            index += 1;
        }
    }

    fn visit_map<A: MapAccess<'a>>(self, mut map: A) -> Result<(), A::Error> {
        let (walk, mut top) = (self.walk, self.top);
        if let Some(head) = top.as_deref_mut() {
            head.object = true;
        }
        let base = walk.keys.len();
        while let Some(key) = map.next_key_seed(KeySeed)? {
            // INDEX: `base` is the length of the stack when this object began; it only grows.
            if walk.keys[base..].contains(&key) {
                return Err(A::Error::custom(format!(
                    "duplicate key at {}",
                    pointer(&walk.path, Some(&key))
                )));
            }
            walk.path.push(Seg::Key(key.clone()));
            match (top.as_deref_mut(), &*key) {
                (Some(head), "schema_version") => map.next_value_seed(Capture {
                    walk: &mut *walk,
                    slot: &mut head.version,
                })?,
                (Some(head), "kind") => map.next_value_seed(Capture {
                    walk: &mut *walk,
                    slot: &mut head.kind,
                })?,
                _ => map.next_value_seed(Pre {
                    walk: &mut *walk,
                    top: None,
                })?,
            }
            walk.path.pop();
            walk.keys.push(key);
        }
        walk.keys.truncate(base);
        Ok(())
    }
}

/// Reads an object key, borrowed from the bytes unless it has escapes.
struct KeySeed;

impl<'a> DeserializeSeed<'a> for KeySeed {
    type Value = Cow<'a, str>;

    fn deserialize<D: Deserializer<'a>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_str(self)
    }
}

impl<'a> Visitor<'a> for KeySeed {
    type Value = Cow<'a, str>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an object key")
    }

    fn visit_borrowed_str<E>(self, v: &'a str) -> Result<Self::Value, E> {
        Ok(Cow::Borrowed(v))
    }

    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
        // BORROW: an escaped key is copied, the unescaped text is not in the bytes
        Ok(Cow::Owned(v.to_owned()))
    }
}

/// Reads the value of `schema_version` or `kind` into `slot`; a value that is not a string is
/// still walked, so its duplicate keys are refused first.
struct Capture<'w, 'a> {
    walk: &'w mut Walk<'a>,
    slot: &'w mut Field<'a>,
}

impl<'a> DeserializeSeed<'a> for Capture<'_, 'a> {
    type Value = ();

    fn deserialize<D: Deserializer<'a>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}

impl<'a> Visitor<'a> for Capture<'_, 'a> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("any valid JSON value")
    }

    fn visit_borrowed_str<E>(self, v: &'a str) -> Result<(), E> {
        *self.slot = Field::Text(Cow::Borrowed(v));
        Ok(())
    }

    fn visit_str<E>(self, v: &str) -> Result<(), E> {
        // BORROW: an escaped string is copied, the unescaped text is not in the bytes
        *self.slot = Field::Text(Cow::Owned(v.to_owned()));
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        *self.slot = Field::Other;
        Ok(())
    }

    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        *self.slot = Field::Other;
        Ok(())
    }

    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        *self.slot = Field::Other;
        Ok(())
    }

    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        *self.slot = Field::Other;
        Ok(())
    }

    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        *self.slot = Field::Other;
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'a>>(self, seq: A) -> Result<(), A::Error> {
        *self.slot = Field::Other;
        Pre {
            walk: self.walk,
            top: None,
        }
        .visit_seq(seq)
    }

    fn visit_map<A: MapAccess<'a>>(self, map: A) -> Result<(), A::Error> {
        *self.slot = Field::Other;
        Pre {
            walk: self.walk,
            top: None,
        }
        .visit_map(map)
    }
}

/// Reads `bytes` as a `T`, telling the rules apart by the tag the id and name types put on their
/// messages (`rdm_schema::ids`): everything else is `parse`.
fn typed<T: DeserializeOwned>(file: &str, bytes: &[u8]) -> Result<T, StoreError> {
    serde_json::from_slice(bytes).map_err(|e| {
        let message = e.to_string();
        let (rule, detail) = if let Some(rest) = message.strip_prefix(MALFORMED_ID_TAG) {
            (Rule::MalformedId, rest)
        } else if let Some(rest) = message.strip_prefix(NAME_FORMAT_TAG) {
            (Rule::NameFormat, rest)
        } else {
            (Rule::Parse, message.as_str())
        };
        StoreError::invalid(file, rule, detail)
    })
}

/// Scans a decoded `value` for the keys it kept, and wraps it as the record the caller asked for.
fn scanned<T, R>(file: &str, value: T, scan: fn(&mut Scan, &T), wrap: fn(T) -> R) -> Decoded<R> {
    let mut s = Scan {
        file,
        path: Vec::new(),
        found: Vec::new(),
    };
    scan(&mut s, &value);
    Decoded {
        value: wrap(value),
        diagnostics: s.found,
    }
}

// ---------------------------------------------------------------------------------------------
// The unknown keys kept in `extra`, one diagnostic each, at the JSON pointer of the key.

struct Scan<'a> {
    file: &'a str,
    path: Vec<Seg<'static>>,
    found: Vec<Diagnostic>,
}

impl Scan<'_> {
    fn extra(&mut self, extra: &Extra) {
        for key in extra.keys() {
            self.found.push(Diagnostic {
                file: self.file.to_owned(),
                rule: Rule::UnknownKey,
                detail: pointer(&self.path, Some(key)),
            });
        }
    }

    // The path is a stack of names and indices: a record with no unknown key allocates nothing.
    fn field<R>(&mut self, name: &'static str, inside: impl FnOnce(&mut Self) -> R) -> R {
        self.path.push(Seg::Key(Cow::Borrowed(name)));
        let r = inside(self);
        self.path.pop();
        r
    }

    fn each<T>(&mut self, name: &'static str, items: &[T], one: fn(&mut Self, &T)) {
        self.field(name, |s| {
            for (i, item) in items.iter().enumerate() {
                s.path.push(Seg::Idx(i));
                one(s, item);
                s.path.pop();
            }
        });
    }
}

fn scan_actor(s: &mut Scan, a: &Actor) {
    s.extra(&a.extra);
}

fn scan_criterion(s: &mut Scan, c: &Criterion) {
    s.extra(&c.extra);
}

fn scan_reference(s: &mut Scan, r: &Reference) {
    s.extra(&r.extra);
}

fn scan_mark(s: &mut Scan, m: &Mark) {
    s.extra(&m.extra);
    s.field("actor", |s| scan_actor(s, &m.actor));
}

fn scan_check(s: &mut Scan, c: &Check) {
    s.extra(&c.extra);
}

fn scan_commit(s: &mut Scan, c: &Commit) {
    s.extra(&c.extra);
}

fn scan_step(s: &mut Scan, step: &Step) {
    s.extra(&step.extra);
    s.each("references", &step.references, scan_reference);
    s.each("checks", &step.checks, scan_check);
    s.field("commit", |s| scan_commit(s, &step.commit));
}

fn scan_history(s: &mut Scan, h: &History) {
    s.extra(&h.extra);
    s.field("actor", |s| scan_actor(s, &h.actor));
}

fn scan_progress(s: &mut Scan, p: &Progress) {
    s.extra(&p.extra);
}

fn scan_leaf(s: &mut Scan, l: &Leaf) {
    s.extra(&l.extra);
    s.each("preconditions", &l.preconditions, scan_criterion);
    s.each("success_gates", &l.success_gates, scan_criterion);
    s.each("references", &l.references, scan_reference);
    s.each("steps", &l.steps, scan_step);
    s.field("progress", |s| scan_progress(s, &l.progress));
    s.each("history", &l.history, scan_history);
    s.each("marks", &l.marks, scan_mark);
}

fn scan_directory(s: &mut Scan, d: &Directory) {
    s.extra(&d.extra);
    s.each("references", &d.references, scan_reference);
    s.each("preconditions", &d.preconditions, scan_criterion);
    s.each("success_gates", &d.success_gates, scan_criterion);
    s.each("marks", &d.marks, scan_mark);
}

fn scan_comment(s: &mut Scan, c: &Comment) {
    s.extra(&c.extra);
    s.field("actor", |s| scan_actor(s, &c.actor));
}

fn scan_change(s: &mut Scan, c: &Change) {
    s.extra(&c.extra);
}

fn scan_amendment(s: &mut Scan, a: &Amendment) {
    s.extra(&a.extra);
    s.field("actor", |s| scan_actor(s, &a.actor));
    s.each("changes", &a.changes, scan_change);
}
