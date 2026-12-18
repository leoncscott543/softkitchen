//! Most series begin with consecutive IDs. Keep that first run in two words.
//! A gap starts a Roaring tail. Promotion from sparse values to bits stays local
//! to a 16-bit container and never walks the old run.
use roaring::RoaringBitmap;
use std::ops::Range;

#[derive(Default)]
pub(super) struct Index {
    // Zero-based half-open indices. The public IDs are one-based.
    run: Range<u32>,
    tail: Option<Box<RoaringBitmap>>,
}

impl Index {
    #[inline]
    pub fn len(&self) -> usize {
        self.run.len() + self.tail.as_ref().map_or(0, |v| v.len() as usize)
    }

    #[inline]
    pub fn push(&mut self, n: u32) {
        if self.run.end == 0 {
            self.run = n - 1..n;
        } else if self.run.end == n - 1 {
            self.run.end = n;
        } else {
            // Querying the current maximum scans unused words in a dense
            // container. Set the bit directly. The pool already orders IDs.
            let fresh = self.tail.get_or_insert_with(Box::default).insert(n);
            debug_assert!(fresh);
        }
    }

    pub fn extend(&mut self, first: u32, last: u32) {
        debug_assert!(first > 0 && first <= last);
        if self.run.end == 0 {
            self.run = first - 1..last;
        } else if self.run.end == first - 1 {
            self.run.end = last;
        } else {
            self.tail
                .get_or_insert_with(Box::default)
                .insert_range(first..=last);
        }
    }

    pub fn select(&self, lo: u32, hi: u32) -> Source<'_> {
        let run = self.run.start.max(lo)..self.run.end.min(hi);
        if hi <= self.run.end || self.tail.is_none() || lo >= hi {
            return Source::run(run);
        }
        let bits = self.tail.as_deref().unwrap();
        let range = lo + 1..=hi;
        let len = run.len() + bits.range_cardinality(range.clone()) as usize;
        Source {
            run,
            tail: Some((bits, range)),
            slice: &[],
            len,
        }
    }

    // Payload accounting only. Excludes Vec capacity, container headers and allocator overhead.
    pub fn bytes(&self) -> usize {
        let run = if self.run.is_empty() { 0 } else { 8 };
        run + self.tail.as_ref().map_or(0, |bits| {
            let s = bits.statistics();
            s.n_values_array_containers as usize * 2
                + s.n_bitset_containers as usize * 8192
                + s.n_bytes_run_containers as usize
        })
    }
}

#[derive(Clone)]
pub(super) struct Source<'a> {
    run: Range<u32>,
    tail: Option<(&'a RoaringBitmap, std::ops::RangeInclusive<u32>)>,
    slice: &'a [u32],
    pub len: usize,
}

impl<'a> Source<'a> {
    pub fn run(run: Range<u32>) -> Self {
        Self {
            len: run.len(),
            run,
            tail: None,
            slice: &[],
        }
    }

    pub fn list(slice: &'a [u32], lo: u32, hi: u32) -> Self {
        let start = slice.partition_point(|&n| n <= lo);
        let end = slice.partition_point(|&n| n <= hi);
        Self {
            len: end - start,
            run: 0..0,
            tail: None,
            slice: &slice[start..end],
        }
    }

    // A consecutive intersection needs no per-row predicate or bitmap walk.
    pub fn dense(&self) -> Option<Range<u32>> {
        if self.len == 0 {
            return Some(0..0);
        }
        if self.tail.is_some() {
            return None;
        }
        if let Some(&first) = self.slice.first() {
            let end = *self.slice.last()?;
            return ((end - first) as usize + 1 == self.len).then_some(first - 1..end);
        }
        Some(self.run.clone())
    }

    #[inline(always)]
    pub fn ids(self) -> impl DoubleEndedIterator<Item = u32> + 'a {
        self.run
            .map(|i| i + 1)
            .chain(
                self.tail
                    .into_iter()
                    .flat_map(|(bits, range)| bits.range(range)),
            )
            .chain(self.slice.iter().copied())
    }
}
