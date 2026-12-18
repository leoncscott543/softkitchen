//! One alignment boundary per column. Only the last page accepts new rows.
//! IDs address the append order, never a Rust pointer or a byte offset.
use crate::{Evidence, Kind, Relation, Series};
use std::sync::Arc;

/// Nine columns occupy 31 KiB per page. See the page sweep in MEASUREMENTS.md.
pub const ROWS: usize = 1024;

/// A sealed page can outlive a read lock or its original pool. While this
/// lease exists no other owner may mutate the backing columns.
#[derive(Clone)]
pub struct Sealed {
    pub(super) page: Arc<Page>,
    pub(super) first: u32,
}

impl Sealed {
    pub fn batch(&self) -> Batch<'_> {
        self.page.batch(ROWS, self.first)
    }
}
#[repr(align(64))]
struct Column<T>([T; ROWS]);

impl<T: Default + Copy> Default for Column<T> {
    fn default() -> Self {
        Self([T::default(); ROWS])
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
pub(super) struct Page {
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

impl Page {
    // A single timestamp describes this publication. The header columns
    // are constant and the payload loops walk three contiguous slices.
    pub fn samples<T: Copy>(
        &mut self,
        i: usize,
        s: Series,
        nanos: u64,
        src: &[T],
        bits: impl Fn(T) -> u64,
    ) {
        let range = i..i + src.len();
        self.kind.0[range.clone()].fill(Kind::Sample);
        self.name.0[range.clone()].fill(s.name);
        self.ty.0[range.clone()].fill(s.ty);
        self.x.0[range.clone()].fill(s.id.number);
        self.nanos.0[range.clone()].fill(nanos);
        // Evidence::Observed and None are already set in the fresh suffix.
        let lo = &mut self.y.0[range.clone()];
        let hi = &mut self.z.0[range];
        for ((l, h), &n) in lo.iter_mut().zip(hi).zip(src) {
            let raw = bits(n);
            *l = raw as u32;
            *h = (raw >> 32) as u32;
        }
    }

    #[inline]
    pub fn write(&mut self, i: usize, row: Row) {
        self.kind.0[i] = row.kind;
        self.evidence.0[i] = row.evidence;
        self.relation.0[i] = row.relation;
        self.name.0[i] = row.name;
        self.ty.0[i] = row.ty;
        self.x.0[i] = row.data[0];
        self.y.0[i] = row.data[1];
        self.z.0[i] = row.data[2];
        self.nanos.0[i] = row.nanos;
    }

    #[inline]
    pub fn read(&self, i: usize) -> Row {
        Row {
            kind: self.kind.0[i],
            evidence: self.evidence.0[i],
            relation: self.relation.0[i],
            name: self.name.0[i],
            ty: self.ty.0[i],
            data: [self.x.0[i], self.y.0[i], self.z.0[i]],
            nanos: self.nanos.0[i],
        }
    }

    pub fn batch(&self, len: usize, first: u32) -> Batch<'_> {
        Batch {
            first,
            kinds: &self.kind.0[..len],
            evidence: &self.evidence.0[..len],
            relations: &self.relation.0[..len],
            names: &self.name.0[..len],
            types: &self.ty.0[..len],
            x: &self.x.0[..len],
            y: &self.y.0[..len],
            z: &self.z.0[..len],
            nanos: &self.nanos.0[..len],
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
