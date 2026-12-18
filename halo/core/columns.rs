//! An append-only page has one writer. Leases expose an immutable prefix.
//! The only interior mutation is setting previously unpublished cells.
use crate::{Evidence, Kind, Relation, Series};
use std::{cell::Cell, sync::Arc};

pub const ROWS: usize = 1024;

#[derive(Clone)]
pub struct Sealed {
    data: Arc<Storage>,
    first: u32,
}

impl Sealed {
    pub fn batch(&self) -> Batch<'_> {
        self.data.batch(ROWS, self.first)
    }
}

#[repr(align(64))]
struct Column<T>([Cell<T>; ROWS]);

impl<T: Default> Default for Column<T> {
    fn default() -> Self {
        Self(std::array::from_fn(|_| Cell::default()))
    }
}

impl<T: Copy> Column<T> {
    fn prefix(&self, len: usize) -> &[T] {
        let cells = &self.0[..len];
        // SAFETY: Cell is transparent. Storage is private. Both callers bind
        // the visible length to their own published prefix and the returned
        // lifetime to its owner. No cell in that prefix will ever be set again.
        unsafe { std::slice::from_raw_parts(cells.as_ptr().cast::<T>(), len) }
    }
}

// For a byte view [x,y,z] means [body, offset, length]. A link uses
// [from, to, scope]. A sample uses [series, low word, high word].
#[derive(Clone, Copy, Default)]
pub(super) struct Row {
    pub kind: Kind,
    pub evidence: Evidence,
    pub relation: Option<Relation>,
    pub name: u32,
    pub ty: u32,
    pub data: [u32; 3],
    pub nanos: u64,
}

#[derive(Default)]
struct Storage {
    kind: Column<Kind>,
    evidence: Column<Evidence>,
    relation: Column<Option<Relation>>,
    name: Column<u32>,
    ty: Column<u32>,
    x: Column<u32>,
    y: Column<u32>,
    z: Column<u32>,
    nanos: Column<u64>,
}

// SAFETY: The only handle allowed to set cells is the original, non-Clone
// Page. Its &mut methods only write from len onward, then advance len. All
// other handles are bounded to a prefix that was complete before handoff.
// Storage and Column never escape this module and contain only Copy scalars.
unsafe impl Sync for Storage {}

pub(super) struct Page {
    data: Arc<Storage>,
    len: usize,
    writer: bool,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            data: Arc::default(),
            len: 0,
            writer: true,
        }
    }
}

impl Page {
    pub fn lease(&self) -> Self {
        Self {
            data: self.data.clone(),
            len: self.len,
            writer: false,
        }
    }

    pub fn sealed(&self, first: u32) -> Sealed {
        assert_eq!(self.len, ROWS);
        Sealed {
            data: self.data.clone(),
            first,
        }
    }

    pub fn bytes() -> usize {
        size_of::<Storage>()
    }

    pub fn batch(&self, first: u32) -> Batch<'_> {
        self.data.batch(self.len, first)
    }

    pub fn samples<T: Copy>(&mut self, s: Series, nanos: u64, src: &[T], bits: impl Fn(T) -> u64) {
        assert!(self.writer && src.len() <= ROWS - self.len);
        let p = &*self.data;
        let range = self.len..self.len + src.len();
        for v in &p.kind.0[range.clone()] {
            v.set(Kind::Sample);
        }
        for v in &p.name.0[range.clone()] {
            v.set(s.name);
        }
        for v in &p.ty.0[range.clone()] {
            v.set(s.ty);
        }
        for v in &p.x.0[range.clone()] {
            v.set(s.id.number);
        }
        for v in &p.nanos.0[range.clone()] {
            v.set(nanos);
        }
        // Observed and None are the initial values of the two remaining tags.
        let lo = &p.y.0[range.clone()];
        let hi = &p.z.0[range];
        for ((l, h), &n) in lo.iter().zip(hi).zip(src) {
            let raw = bits(n);
            l.set(raw as u32);
            h.set((raw >> 32) as u32);
        }
        self.len += src.len();
    }

    #[inline]
    pub fn write(&mut self, row: Row) {
        assert!(self.writer && self.len < ROWS);
        let p = &*self.data;
        let i = self.len;
        p.kind.0[i].set(row.kind);
        p.evidence.0[i].set(row.evidence);
        p.relation.0[i].set(row.relation);
        p.name.0[i].set(row.name);
        p.ty.0[i].set(row.ty);
        p.x.0[i].set(row.data[0]);
        p.y.0[i].set(row.data[1]);
        p.z.0[i].set(row.data[2]);
        p.nanos.0[i].set(row.nanos);
        self.len += 1;
    }

    #[inline]
    pub fn tags(&self, i: usize, kind: Option<Kind>, name: Option<u32>, ty: Option<u32>) -> bool {
        assert!(i < self.len);
        let p = &*self.data;
        kind.is_none_or(|k| p.kind.0[i].get() == k)
            && name.is_none_or(|n| p.name.0[i].get() == n)
            && ty.is_none_or(|t| p.ty.0[i].get() == t)
    }

    #[inline]
    pub fn read(&self, i: usize) -> Row {
        assert!(i < self.len);
        let p = &*self.data;
        Row {
            kind: p.kind.0[i].get(),
            evidence: p.evidence.0[i].get(),
            relation: p.relation.0[i].get(),
            name: p.name.0[i].get(),
            ty: p.ty.0[i].get(),
            data: [p.x.0[i].get(), p.y.0[i].get(), p.z.0[i].get()],
            nanos: p.nanos.0[i].get(),
        }
    }
}

impl Storage {
    fn batch(&self, len: usize, first: u32) -> Batch<'_> {
        Batch {
            first,
            kinds: self.kind.prefix(len),
            evidence: self.evidence.prefix(len),
            relations: self.relation.prefix(len),
            names: self.name.prefix(len),
            types: self.ty.prefix(len),
            x: self.x.prefix(len),
            y: self.y.prefix(len),
            z: self.z.prefix(len),
            nanos: self.nanos.prefix(len),
        }
    }
}

/// Scalar projections common to live and frozen pages. Relation 0 means absent.
#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum Field {
    Kind,
    Evidence,
    Relation,
    Name,
    Type,
    X,
    Y,
    Z,
    Nanos,
}

impl Batch<'_> {
    #[inline]
    pub(super) fn value(&self, field: Field, i: usize) -> u64 {
        match field {
            Field::Kind => self.kinds[i] as u64,
            Field::Evidence => self.evidence[i] as u64,
            Field::Relation => self.relations[i].map_or(0, |r| r as u64 + 1),
            Field::Name => self.names[i].into(),
            Field::Type => self.types[i].into(),
            Field::X => self.x[i].into(),
            Field::Y => self.y[i].into(),
            Field::Z => self.z[i].into(),
            Field::Nanos => self.nanos[i],
        }
    }
}

/// A borrowed prefix of one page. Name and type columns use the pool's dictionary.
/// The payload layout depends on kind. See `Pool::get` for the decoded form.
pub struct Batch<'a> {
    pub first: u32,
    pub kinds: &'a [Kind],
    pub evidence: &'a [Evidence],
    pub relations: &'a [Option<Relation>],
    pub names: &'a [u32],
    pub types: &'a [u32],
    pub x: &'a [u32],
    pub y: &'a [u32],
    pub z: &'a [u32],
    pub nanos: &'a [u64],
}
