//! One indexed, append-only memory pool per session. See [the guide](../CORE.md).
//!
//! ```
//! use halo_core::{Pool, Select};
//! let mut p = Pool::new()?;
//! let old = p.put("main.c", "c", b"1+1")?;
//! let then = p.moment();
//! p.put("main.c", "c", b"9+1")?;
//! let past = p.at(then)?;
//! assert_eq!(past.head("main.c").unwrap().id, old);
//! assert_eq!(past.bytes(old)?.unwrap().byte(0), Some(b'1'));
//! assert_eq!(p.view().query(Select::History("main.c"))?.count(), 2);
//! # Ok::<(), halo_core::Error>(())
//! ```
#![deny(unsafe_code)]
mod bytes;
mod code;
#[allow(unsafe_code)]
mod columns;
mod frozen;
mod horizon;
mod live;
pub use frozen::{Frozen, FrozenBytes, FrozenStats};
pub use live::{CapturePool, Reader};
mod index;
mod query;
#[cfg(test)]
mod tests;

use bytes::Arena;
pub use bytes::{BLOCK, Bytes, Prepared};
pub use columns::{Batch, ROWS, Sealed};
use columns::{Page, Row};
pub use horizon::{Contents, Horizon, Moment, Select};
use index::Index;
pub use query::{Aggregate, Query};
use std::{collections::HashMap, fmt, ops::Range, sync::Arc, time::Instant};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NoEntropy,
    Full,
    PayloadLimit,
    BodyTooLarge,
    DigestConflict,
    UnknownId,
    UnknownMoment,
    InvalidRange,
    InvalidKind,
    InvalidRelation,
    InvalidType,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoEntropy => "could not issue a session identity",
            Self::Full => "record limit reached, older IDs remain readable",
            Self::PayloadLimit => "unique payload budget exhausted",
            Self::BodyTooLarge => "a body exceeds the 32-bit span limit",
            Self::DigestConflict => "digest matched unequal bytes",
            Self::UnknownId => "unknown ID in this session",
            Self::UnknownMoment => "moment outside this session or beyond the view",
            Self::InvalidRange => "range outside the parent bytes",
            Self::InvalidKind => "this record kind requires a typed constructor",
            Self::InvalidRelation => "relation does not accept those endpoints",
            Self::InvalidType => "value and declared type disagree",
        })
    }
}
impl std::error::Error for Error {}

macro_rules! vocabulary {
    ($name:ident { $first:ident => $main:literal, $($key:ident => $text:literal),+ $(,)? }) => {
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum $name { #[default] $first, $($key),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[Self::$first, $(Self::$key),+];
            pub fn as_str(self) -> &'static str {
                match self { Self::$first => $main, $(Self::$key => $text),+ }
            }
        }
        impl std::str::FromStr for $name {
            type Err = String;
            fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
                match s { $main => Ok(Self::$first), $($text => Ok(Self::$key),)+ _ => Err(format!("unknown {} '{s}'", stringify!($name))) }
            }
        }
    };
}

vocabulary!(Kind {
    Data => "data", Directory => "directory",
    File => "file", Removed => "removed", Gap => "gap", Build => "build",
    Action => "action", Diagnostic => "diagnostic", Ir => "ir", Object => "object",
    Image => "image", Section => "section", Symbol => "symbol", Type => "type",
    Field => "field", Line => "line", Instruction => "instruction", Operation => "operation",
    Series => "series", Sample => "sample", Link => "link",
});

impl Kind {
    pub fn operation(self) -> bool {
        matches!(
            self,
            Self::Build | Self::Action | Self::Instruction | Self::Operation
        )
    }
}

vocabulary!(Relation {
    Part => "part", Revision => "revision", Input => "input", Output => "output",
    Represents => "represents", Corresponds => "corresponds", Maps => "maps",
    Measures => "measures", Corrects => "corrects", Precedes => "precedes",
});

vocabulary!(Evidence {
    Observed => "observed", Declared => "declared", Derived => "derived", Unknown => "unknown",
});

/// Compact numbers are meaningful only inside their issuing pool. No sequence is reused.
#[derive(Debug, PartialEq, Eq, Hash, Clone, Copy)]
pub struct Id {
    epoch: u64,
    number: u32,
}

impl Id {
    pub fn number(self) -> u32 {
        self.number
    }
    pub fn epoch(self) -> u64 {
        self.epoch
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Link {
    pub from: Id,
    pub relation: Relation,
    pub to: Id,
    pub scope: Option<Id>,
}

/// A decoded row. The name of a link is its role. Each link has its own DID.
#[derive(Debug, Clone, Copy)]
pub struct Record<'a> {
    pub id: Id,
    pub kind: Kind,
    pub name: &'a str,
    pub ty: &'a str,
    pub evidence: Evidence,
    pub nanos: u64,
    pub link: Option<Link>,
    pub range: Option<RangeInfo>,
    pub sample: Option<(Id, Value)>,
}

impl<'a> Record<'a> {
    fn decode(id: Id, r: Row, name: &'a str, ty: &'a str) -> Self {
        let local = |number| Id {
            epoch: id.epoch,
            number,
        };
        let [x, y, z] = r.data;
        let link = r.relation.map(|relation| Link {
            from: local(x),
            to: local(y),
            relation,
            scope: (z != 0).then(|| local(z)),
        });
        let sample = (r.kind == Kind::Sample).then(|| {
            let bits = u64::from(y) | (u64::from(z) << 32);
            (
                local(x),
                match ty {
                    "i64" => Value::I64(bits as i64),
                    "f64" => Value::F64(f64::from_bits(bits)),
                    _ => Value::U64(bits),
                },
            )
        });
        let range = (link.is_none() && sample.is_none() && x != 0).then_some(RangeInfo {
            body: x,
            offset: y,
            len: z,
        });
        Record {
            id,
            name,
            kind: r.kind,
            ty,
            evidence: r.evidence,
            nanos: r.nanos,
            link,
            range,
            sample,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RangeInfo {
    pub body: u32,
    pub offset: u32,
    pub len: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    U64(u64),
    I64(i64),
    F64(f64),
}

/// Homogeneous machine values received together, in observation order.
#[derive(Clone, Copy, Debug)]
pub enum Samples<'a> {
    U64(&'a [u64]),
    I64(&'a [i64]),
    F64(&'a [f64]),
}

impl Value {
    fn ty(self) -> &'static str {
        match self {
            Self::U64(_) => "u64",
            Self::I64(_) => "i64",
            Self::F64(_) => "f64",
        }
    }
    fn bits(self) -> u64 {
        match self {
            Self::U64(n) => n,
            Self::I64(n) => n as u64,
            Self::F64(n) => n.to_bits(),
        }
    }
}

/// A pre-bound, typed producer. Publishing a sample needs no string search, graph walk or digest.
#[derive(Clone, Copy, Debug)]
pub struct Series {
    id: Id,
    name: u32,
    ty: u32,
    scalar: &'static str,
}
impl Series {
    pub fn id(self) -> Id {
        self.id
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub records: u32,
    pub payload_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            records: 8_000_000,
            payload_bytes: 512 << 20,
        }
    }
}

#[derive(Debug)]
pub struct Stats {
    pub records: u32,
    pub bodies: usize,
    pub unique_bytes: u64,
    pub logical_bytes: u64,
    pub column_bytes: usize,
    pub posting_ids: usize,
    pub names: usize,
    pub files: usize,
    /// Paths whose most recent observation is a gap. Older gaps remain queryable.
    pub path_gaps: usize,
}

#[derive(Default)]
struct Dictionary {
    keys: HashMap<Arc<str>, u32>,
    words: Vec<Arc<str>>,
    names: Vec<Index>,
    types: Vec<Index>,
}

impl Dictionary {
    fn bind<const INDEXED: bool>(&mut self, text: &str) -> u32 {
        if let Some(&k) = self.keys.get(text) {
            return k;
        }
        let k = self.words.len() as u32;
        let owned = Arc::<str>::from(text);
        self.keys.insert(owned.clone(), k);
        self.words.push(owned);
        if INDEXED {
            self.names.push(Index::default());
            self.types.push(Index::default());
        }
        k
    }
}

// Most paths initially have one version. Most instruction nodes have just
// the part and source links. Keep both IDs inside the index slot.
type Postings = HashMap<u32, smallvec::SmallVec<[u32; 2]>>;

pub struct Pool<const INDEXED: bool = true> {
    port: Option<live::Port>,
    epoch: u64,
    start: Instant,
    limits: Limits,
    len: u32,
    // Growing the directory must not move or copy earlier column buffers.
    pages: Vec<Page>,
    arena: Arena,
    words: Dictionary,
    by_kind: [Index; Kind::ALL.len()],
    by_rel: [Index; Relation::ALL.len()],
    outgoing: Postings,
    incoming: Postings,
    by_body: Postings,
    by_line: Postings,
    by_scope: Postings,
    versions: Postings,
    path_rows: Index,
    paths: Vec<u32>,
    code: code::Code,
    logical: u64,
    files: usize,
    path_gaps: usize,
    posting_words: usize,
}

impl Pool {
    pub fn new() -> Result<Self> {
        Self::with_limits(Limits::default())
    }

    pub fn with_limits(limits: Limits) -> Result<Self> {
        Ok(Self::empty(
            limits,
            getrandom::u64().map_err(|_| Error::NoEntropy)?,
        ))
    }
}

impl<const INDEXED: bool> Pool<INDEXED> {
    fn empty(limits: Limits, epoch: u64) -> Self {
        Self {
            port: None,
            epoch,
            limits,
            start: Instant::now(),
            len: 0,
            pages: Vec::new(),
            arena: Arena::default(),
            words: Dictionary::default(),
            by_kind: Default::default(),
            by_rel: Default::default(),
            outgoing: HashMap::new(),
            incoming: HashMap::new(),
            by_body: HashMap::new(),
            by_line: HashMap::new(),
            by_scope: HashMap::new(),
            versions: HashMap::new(),
            path_rows: Index::default(),
            paths: Vec::new(),
            code: code::Code::default(),
            logical: 0,
            files: 0,
            path_gaps: 0,
            posting_words: 0,
        }
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn len(&self) -> u32 {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn limits(&self) -> Limits {
        self.limits
    }
    pub fn stats(&self) -> Stats {
        Stats {
            records: self.len,
            bodies: self.arena.len(),
            unique_bytes: self.arena.used,
            logical_bytes: self.logical,
            column_bytes: self.pages.len() * Page::bytes(),
            posting_ids: self.posting_words,
            names: self.words.words.len(),
            files: self.files,
            path_gaps: self.path_gaps,
        }
    }

    /// Count used posting payloads. This walks the dictionaries, so keep it off the frame path.
    pub fn posting_bytes(&self) -> usize {
        let packed = self
            .by_kind
            .iter()
            .chain(&self.by_rel)
            .chain(&self.words.names)
            .chain(&self.words.types)
            .map(Index::bytes)
            .sum::<usize>();
        let direct = [
            &self.outgoing,
            &self.incoming,
            &self.by_scope,
            &self.by_body,
            &self.by_line,
            &self.versions,
        ]
        .into_iter()
        .flat_map(|index| index.values())
        .map(|ids| ids.len())
        .sum::<usize>();
        packed + self.path_rows.bytes() + direct * size_of::<u32>()
    }

    /// Only completed pages can escape the writer. The live tail remains visible via batches().
    pub fn sealed(&self) -> impl Iterator<Item = Sealed> + '_ {
        self.pages
            .iter()
            .take(self.len as usize / ROWS)
            .enumerate()
            .map(|(n, page)| page.sealed((n * ROWS) as u32 + 1))
    }

    pub fn batches(&self) -> impl Iterator<Item = Batch<'_>> {
        self.pages.iter().enumerate().map(|(page, p)| {
            let base = page * ROWS;
            p.batch(base as u32 + 1)
        })
    }

    pub fn word(&self, k: u32) -> Option<&str> {
        self.words.words.get(k as usize).map(AsRef::as_ref)
    }

    fn local(&self, number: u32) -> Id {
        Id {
            epoch: self.epoch,
            number,
        }
    }

    pub fn id(&self, number: u32) -> Option<Id> {
        (number > 0 && number <= self.len).then(|| self.local(number))
    }

    fn check(&self, id: Id) -> Result<u32> {
        if id.epoch == self.epoch && id.number > 0 && id.number <= self.len {
            Ok(id.number)
        } else {
            Err(Error::UnknownId)
        }
    }

    #[inline]
    fn row(&self, n: u32) -> Row {
        let i = (n - 1) as usize;
        self.pages[i / ROWS].read(i % ROWS)
    }

    pub fn get(&self, id: Id) -> Option<Record<'_>> {
        let r = self.row(self.check(id).ok()?);
        let ty = self.word(r.ty)?;
        Some(Record::decode(id, r, self.word(r.name)?, ty))
    }

    pub fn bytes(&self, id: Id) -> Option<Bytes> {
        let r = self.get(id)?.range?;
        Some(self.arena.view(r.body, r.offset, r.len))
    }

    /// Check capacity for an indivisible update before modifying any index.
    fn reserve(&self, count: u32) -> Result<()> {
        if count > self.limits.records - self.len || self.words.words.len() > u32::MAX as usize - 4
        {
            return Err(Error::Full);
        }
        Ok(())
    }

    #[inline]
    fn append(&mut self, mut r: Row) -> Id {
        let i = self.len as usize % ROWS;
        if i == 0 {
            self.pages.push(Page::default());
        }
        self.len += 1;
        let n = self.len;
        r.nanos = self.start.elapsed().as_nanos() as u64;
        self.pages.last_mut().unwrap().write(r);
        if INDEXED {
            self.index(n, r);
        }
        self.local(n)
    }

    #[inline]
    fn index(&mut self, n: u32, r: Row) {
        self.by_kind[r.kind as usize].push(n);
        self.words.names[r.name as usize].push(n);
        self.words.types[r.ty as usize].push(n);
        self.posting_words += 3;
        if let Some(rel) = r.relation {
            self.by_rel[rel as usize].push(n);
            self.outgoing.entry(r.data[0]).or_default().push(n);
            self.incoming.entry(r.data[1]).or_default().push(n);
            self.posting_words += 3;
            if rel == Relation::Corresponds {
                let target = self.row(r.data[1]);
                if target.kind == Kind::Line {
                    // A later witness can describe an earlier instruction.
                    // Keep one ordered origin per spelling, even across builds.
                    let origins = self.by_line.entry(target.name).or_default();
                    let origin = r.data[0];
                    if origins.last().is_none_or(|&n| n < origin) {
                        origins.push(origin);
                        self.posting_words += 1;
                    } else if let Err(i) = origins.binary_search(&origin) {
                        origins.insert(i, origin);
                        self.posting_words += 1;
                    }
                }
            }
            if r.data[2] != 0 {
                self.by_scope.entry(r.data[2]).or_default().push(n);
                self.posting_words += 1;
            }
        } else if r.kind != Kind::Sample && r.data[0] != 0 {
            self.by_body.entry(r.data[0]).or_default().push(n);
            self.posting_words += 1;
        }
    }

    fn record(
        &mut self,
        kind: Kind,
        name: &str,
        ty: &str,
        data: [u32; 3],
        evidence: Evidence,
    ) -> Id {
        let name = self.words.bind::<INDEXED>(name);
        let ty = self.words.bind::<INDEXED>(ty);
        self.append(Row {
            kind,
            name,
            ty,
            data,
            evidence,
            ..Row::default()
        })
    }

    /// A body may be explicitly empty. None means that no bytes were captured.
    pub fn add(
        &mut self,
        kind: Kind,
        name: &str,
        ty: &str,
        raw: Option<&[u8]>,
        evidence: Evidence,
    ) -> Result<Id> {
        self.add_prepared(
            kind,
            name,
            ty,
            raw.map(Prepared::new).transpose()?,
            evidence,
        )
    }

    pub fn add_prepared(
        &mut self,
        kind: Kind,
        name: &str,
        ty: &str,
        raw: Option<Prepared<'_>>,
        evidence: Evidence,
    ) -> Result<Id> {
        if matches!(
            kind,
            Kind::Sample
                | Kind::Link
                | Kind::File
                | Kind::Removed
                | Kind::Series
                | Kind::Instruction
                | Kind::Directory
        ) {
            return Err(Error::InvalidKind);
        }
        self.reserve(1)?;
        let data = if let Some(bytes) = raw {
            let len = bytes.raw.len();
            let body = self.arena.intern(bytes, self.limits.payload_bytes)?;
            self.logical += len as u64;
            [body, 0, len as u32]
        } else {
            [0; 3]
        };
        Ok(self.record(kind, name, ty, data, evidence))
    }

    pub fn head(&self, name: &str) -> Option<Id> {
        self.versions
            .get(self.words.keys.get(name)?)
            .and_then(|ids| ids.last())
            .map(|&n| self.local(n))
    }

    /// The latest observation at or before a publication boundary, including
    /// a tombstone or gap when that was the most recent information.
    pub fn head_at(&self, name: &str, at: u32) -> Option<Id> {
        let ids = self.versions.get(self.words.keys.get(name)?)?;
        let end = ids.partition_point(|&n| n <= at);
        ids[..end].last().map(|&n| self.local(n))
    }

    /// A repeated save is a no-op. An undo issues a new occurrence sharing old bytes.
    pub fn put(&mut self, path: &str, ty: &str, bytes: &[u8]) -> Result<Id> {
        self.put_prepared(path, ty, Prepared::new(bytes)?)
    }

    pub fn put_prepared(&mut self, path: &str, ty: &str, bytes: Prepared<'_>) -> Result<Id> {
        self.revise(path, Kind::File, ty, Some(bytes))
    }

    pub fn remove(&mut self, path: &str) -> Result<Id> {
        self.revise(path, Kind::Removed, "absent", None)
    }

    pub fn directory(&mut self, path: &str) -> Result<Id> {
        self.revise(path, Kind::Directory, "directory", None)
    }

    pub fn missing(&mut self, path: &str, reason: &str) -> Result<Id> {
        self.revise(path, Kind::Gap, reason, None)
    }

    fn revise(
        &mut self,
        path: &str,
        kind: Kind,
        ty: &str,
        raw: Option<Prepared<'_>>,
    ) -> Result<Id> {
        let prev = self.head(path);
        if let Some(id) = prev {
            let r = self.get(id).unwrap();
            if r.kind == kind
                && r.ty == ty
                && match &raw {
                    Some(b) => r.range.is_some_and(|old| self.arena.matches(old.body, b)),
                    None => true,
                }
            {
                return Ok(id);
            }
        }
        self.reserve(1 + u32::from(prev.is_some()))?;
        let data = if let Some(b) = raw {
            let len = b.raw.len();
            let body = self.arena.intern(b, self.limits.payload_bytes)?;
            self.logical += len as u64;
            [body, 0, len as u32]
        } else {
            [0; 3]
        };
        let evidence = if kind == Kind::Gap {
            Evidence::Unknown
        } else {
            Evidence::Observed
        };
        let id = self.record(kind, path, ty, data, evidence);
        let name = self.row(id.number).name;
        if let Some(old) = prev {
            let prior = self.row(old.number).kind;
            self.files -= usize::from(prior == Kind::File);
            self.path_gaps -= usize::from(prior == Kind::Gap);
            self.connect(
                id,
                Relation::Revision,
                old,
                "previous",
                None,
                Evidence::Observed,
            )?;
        }
        self.files += usize::from(kind == Kind::File);
        self.path_gaps += usize::from(kind == Kind::Gap);
        if !INDEXED && prev.is_none() {
            self.paths.push(name);
        }
        self.remember_version(name, id.number);
        Ok(id)
    }

    fn remember_version(&mut self, name: u32, n: u32) {
        self.versions.entry(name).or_default().push(n);
        self.posting_words += 1 + usize::from(INDEXED);
        if INDEXED {
            self.path_rows.push(n);
        } else if let Some(port) = &mut self.port {
            port.heads.push(n);
        }
    }

    /// A child view refers to its parent's body and has one navigable, scoped part link.
    pub fn span(
        &mut self,
        parent: Id,
        range: Range<usize>,
        kind: Kind,
        name: &str,
        ty: &str,
    ) -> Result<Id> {
        if matches!(
            kind,
            Kind::Sample
                | Kind::Link
                | Kind::File
                | Kind::Removed
                | Kind::Series
                | Kind::Instruction
                | Kind::Directory
        ) {
            return Err(Error::InvalidKind);
        }
        self.span_inner(parent, range, kind, name, ty)
    }

    fn span_inner(
        &mut self,
        parent: Id,
        range: Range<usize>,
        kind: Kind,
        name: &str,
        ty: &str,
    ) -> Result<Id> {
        let parent_row = self.get(parent).ok_or(Error::UnknownId)?;
        let src = parent_row.range.ok_or(Error::InvalidRange)?;
        if range.start > range.end || range.end > src.len as usize {
            return Err(Error::InvalidRange);
        }
        self.reserve(2)?;
        let data = [
            src.body,
            src.offset + range.start as u32,
            range.len() as u32,
        ];
        let id = self.record(kind, name, ty, data, Evidence::Derived);
        self.connect(
            id,
            Relation::Part,
            parent,
            "range",
            Some(parent),
            Evidence::Derived,
        )?;
        Ok(id)
    }

    pub fn connect(
        &mut self,
        from: Id,
        relation: Relation,
        to: Id,
        role: &str,
        scope: Option<Id>,
        evidence: Evidence,
    ) -> Result<Id> {
        let a = self.row(self.check(from)?).kind;
        let b = self.row(self.check(to)?).kind;
        let scope = scope.map(|id| self.check(id)).transpose()?.unwrap_or(0);
        let valid = match relation {
            Relation::Input => b.operation(),
            Relation::Output => a.operation(),
            Relation::Revision => a.operation() == b.operation(),
            Relation::Maps | Relation::Corrects => !a.operation() && !b.operation(),
            Relation::Represents | Relation::Measures => !a.operation(),
            Relation::Part | Relation::Corresponds | Relation::Precedes => true,
        };
        if !valid {
            return Err(Error::InvalidRelation);
        }
        self.reserve(1)?;
        let name = self.words.bind::<INDEXED>(role);
        let ty = self.words.bind::<INDEXED>(relation.as_str());
        Ok(self.append(Row {
            name,
            ty,
            kind: Kind::Link,
            relation: Some(relation),
            evidence,
            data: [from.number, to.number, scope],
            nanos: 0,
        }))
    }

    /// The example value declares a machine type only. It is never published as a sample.
    pub fn series(&mut self, name: &str, example: Value) -> Result<Series> {
        self.reserve(1)?;
        let scalar = example.ty();
        let id = self.record(Kind::Series, name, scalar, [0; 3], Evidence::Declared);
        let r = self.row(id.number);
        Ok(Series {
            id,
            name: r.name,
            ty: r.ty,
            scalar,
        })
    }

    pub fn push(&mut self, s: Series, value: Value) -> Result<Id> {
        self.check(s.id)?;
        if value.ty() != s.scalar {
            return Err(Error::InvalidType);
        }
        self.reserve(1)?;
        let bits = value.bits();
        Ok(self.append(Row {
            name: s.name,
            ty: s.ty,
            kind: Kind::Sample,
            data: [s.id.number, bits as u32, (bits >> 32) as u32],
            ..Row::default()
        }))
    }

    /// Publish a whole batch or leave the pool unchanged. All members share one
    /// publication time. The returned pair is inclusive. No IDs for empty input.
    pub fn push_batch(&mut self, s: Series, values: Samples<'_>) -> Result<Option<(Id, Id)>> {
        self.check(s.id)?;
        match (s.scalar, values) {
            ("u64", Samples::U64(src)) => self.append_samples(s, src, |x| x),
            ("i64", Samples::I64(src)) => self.append_samples(s, src, |x| x as u64),
            ("f64", Samples::F64(src)) => self.append_samples(s, src, f64::to_bits),
            _ => Err(Error::InvalidType),
        }
    }

    fn append_samples<T: Copy>(
        &mut self,
        s: Series,
        mut src: &[T],
        bits: impl Fn(T) -> u64 + Copy,
    ) -> Result<Option<(Id, Id)>> {
        if src.is_empty() {
            return Ok(None);
        }
        let count = u32::try_from(src.len()).map_err(|_| Error::Full)?;
        self.reserve(count)?;
        let first = self.len + 1;
        let nanos = self.start.elapsed().as_nanos() as u64;
        while !src.is_empty() {
            let i = self.len as usize % ROWS;
            if i == 0 {
                self.pages.push(Page::default());
            }
            let (chunk, rest) = src.split_at(src.len().min(ROWS - i));
            self.pages
                .last_mut()
                .unwrap()
                .samples(s, nanos, chunk, bits);
            self.len += chunk.len() as u32;
            src = rest;
        }
        if INDEXED {
            self.index_samples(s.name, s.ty, first, self.len);
        }
        Ok(Some((self.local(first), self.local(self.len))))
    }

    fn index_samples(&mut self, name: u32, ty: u32, first: u32, last: u32) {
        self.by_kind[Kind::Sample as usize].extend(first, last);
        self.words.names[name as usize].extend(first, last);
        self.words.types[ty as usize].extend(first, last);
        self.posting_words += (last - first + 1) as usize * 3;
    }
}
