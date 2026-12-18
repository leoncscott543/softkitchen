//! Resolve dictionary predicates once. Skip disjoint pages, count uniform
//! pages as intervals and inspect only selected scalars on mixed pages.
use super::{
    Field, Frozen, Id, Kind, ROWS, boundary,
    codec::{NEXT, Page},
    u32_at,
};
use crate::{Aggregate, Query, Record, Select, query::Keys};
use std::ops::Range;

// Two bits say which parities qualify throughout a whole page.
// A zero mask means the predicates still need evaluating per row.
#[derive(Clone, Copy)]
struct Mask(u8);
impl Mask {
    fn test(self, i: usize) -> bool {
        self.0 & (1 << (i % 2)) != 0
    }
    fn count(self, rows: &Range<usize>) -> usize {
        if self.0 == 3 {
            return rows.len();
        }
        rows.len() / 2 + usize::from(rows.len() % 2 == 1 && self.test(rows.start))
    }
}

#[derive(Clone, Copy)]
struct Scan<'q, 'a> {
    image: Frozen<'a>,
    q: &'q Query,
    keys: Keys,
    cut: u32,
    bounds: (usize, usize),
    sources: &'a [u8],
}

impl<'a> Frozen<'a> {
    fn key(&self, s: &str) -> Option<u32> {
        let i = boundary(self.keys, 4, |entry| {
            self.word(u32_at(entry, 0)).unwrap() < s
        });
        if i == self.keys.len() {
            return None;
        }
        let key = u32_at(self.keys, i);
        (self.word(key)? == s).then_some(key)
    }

    // Resolve the path immediately. A cursor limits emitted IDs, while the
    // successor column still answers which versions were current at the cut.
    pub(crate) fn records(
        &self,
        select: Select<'_>,
        cut: u32,
        end: u32,
    ) -> impl DoubleEndedIterator<Item = Record<'a>> + use<'a> {
        let image = *self;
        let mut lo = 0;
        let mut hi = end as usize;
        let state = select == Select::State;
        let field = match select {
            Select::Timeline | Select::State => None,
            Select::Since(m) => {
                lo = m.cut() as usize;
                None
            }
            Select::History(path) => {
                let key = self.key(path);
                if key.is_none() {
                    hi = 0;
                }
                key.map(|k| (Field::Name, u64::from(k)))
            }
            Select::Kind(k) => Some((Field::Kind, k as u64)),
            Select::Relation(r) => Some((Field::Relation, r as u64 + 1)),
            Select::From(id) => Some((Field::X, u64::from(id.number()))),
            Select::To(id) => Some((Field::Y, u64::from(id.number()))),
            Select::Scope(id) => Some((Field::Z, u64::from(id.number()))),
        };
        (lo / ROWS..hi.div_ceil(ROWS))
            .flat_map(move |index| {
                let page = image.page(index);
                let base = index * ROWS;
                let mut rows = lo.saturating_sub(base)..(hi - base).min(ROWS);
                if field.is_some_and(|(f, w)| !page.0[f as usize].admits(w, image.page_len(index)))
                {
                    rows.end = 0;
                }
                rows.filter_map(move |i| {
                    if let Some((f, w)) = field {
                        if page.at(f, i) != w {
                            return None;
                        }
                        // Other row kinds reuse X, Y and Z for samples or ranges.
                        match f {
                            Field::X | Field::Y | Field::Z
                                if page.at(Field::Kind, i) != Kind::Link as u64 =>
                            {
                                return None;
                            }
                            Field::Name if page.0[NEXT].value(i) == 0 => return None,
                            _ => {}
                        }
                    } else if state {
                        let next = page.0[NEXT].value(i);
                        if next != 1 && next <= u64::from(cut) {
                            return None;
                        }
                    }
                    image.decode(image.id((base + i) as u32 + 1)?, &page, i)
                })
            })
            .rev()
    }

    fn plan<'q>(&self, q: &'q Query) -> Scan<'q, 'a> {
        let keys = Keys::resolve(q, |s| self.key(s));
        let cut = q.at.unwrap_or(self.len()).min(self.len());
        let mut lo = q.after.min(cut) as usize;
        let mut hi = cut as usize;
        let mut sources = &self.sources[..0];
        if let Some(line) = keys.line {
            let first = boundary(self.sources, 12, |r| u32_at(r, 0) < line);
            let end = boundary(self.sources, 12, |r| u32_at(r, 0) <= line);
            sources = &self.sources[first..end];
            if !sources.is_empty() {
                lo = lo.max(u32_at(sources, 4) as usize - 1);
                hi = hi.min(u32_at(sources, sources.len() - 8) as usize);
            }
        }
        if q.name.is_some() && keys.name.is_none()
            || q.ty.is_some() && keys.ty.is_none()
            || q.source.is_some() && sources.is_empty()
        {
            hi = 0;
        }
        Scan {
            image: *self,
            q,
            keys,
            cut,
            bounds: (lo.min(hi), hi),
            sources,
        }
    }

    /// The same ID order and predicates as the live reader.
    pub fn select<'q>(&self, q: &'q Query) -> impl DoubleEndedIterator<Item = Id> + 'q
    where
        'a: 'q,
    {
        let plan = self.plan(q);
        plan.pages()
            .flat_map(move |(page, base, rows, mask)| {
                rows.filter_map(move |i| {
                    let n = (base + i) as u32 + 1;
                    (mask.test(i) || mask.0 == 0 && plan.matches(&page, i, n)).then_some(Id {
                        number: n,
                        epoch: plan.image.epoch,
                    })
                })
            })
            .rev()
    }

    pub fn count(&self, q: &Query) -> usize {
        let plan = self.plan(q);
        plan.pages()
            .map(|(page, base, rows, mask)| {
                if mask.0 != 0 {
                    mask.count(&rows)
                } else {
                    rows.filter(|&i| plan.matches(&page, i, (base + i) as u32 + 1))
                        .count()
                }
            })
            .sum()
    }

    pub fn aggregate(&self, q: &Query) -> Aggregate {
        let plan = self.plan(q);
        let mut result = Aggregate::default();
        for (page, base, rows, mask) in plan.pages() {
            let size = |i| match page.at(Field::Kind, i) {
                k if k == Kind::Link as u64 || k == Kind::Sample as u64 => 0,
                _ => page.at(Field::Z, i) as u32 as u64,
            };
            for i in rows {
                if mask.test(i) || mask.0 == 0 && plan.matches(&page, i, (base + i) as u32 + 1) {
                    result.include(page.at(Field::Nanos, i), size(i));
                }
            }
        }
        result
    }
}

impl<'q, 'a> Scan<'q, 'a> {
    fn pages(self) -> impl DoubleEndedIterator<Item = (Page<'a>, usize, Range<usize>, Mask)> {
        let (lo, hi) = self.bounds;
        let first = lo / ROWS;
        let end = if lo == hi { first } else { hi.div_ceil(ROWS) };
        (first..end).filter_map(move |index| {
            let page = self.image.page(index);
            let start = index * ROWS;
            let rows = lo.saturating_sub(start)..(hi - start).min(ROWS);
            let mut periodic =
                !self.q.head && self.q.contains.is_none() && self.keys.line.is_none();
            let mut mask = 3u8;
            let clauses = [
                (Field::Kind, self.q.kind.map(|k| k as u32)),
                (Field::Name, self.keys.name),
                (Field::Type, self.keys.ty),
                (Field::Evidence, self.q.evidence.map(|e| e as u32)),
                (Field::Relation, self.q.relation.map(|r| r as u32 + 1)),
                (Field::X, self.q.body.or(self.q.series).or(self.q.from)),
                (Field::Y, self.q.to),
                (Field::Z, self.q.scope),
            ];
            for (field, want) in clauses {
                if let Some(w) = want {
                    let col = page.0[field as usize];
                    if !col.admits(w as u64, self.image.page_len(index)) {
                        return None;
                    }
                    if col.periodic() {
                        mask &= col.mask(u64::from(w));
                        if mask == 0 {
                            return None;
                        }
                    } else {
                        periodic = false;
                    }
                }
            }
            if self.q.from.is_some()
                || self.q.to.is_some()
                || self.q.scope.is_some()
                || self.q.body.is_some()
                || self.q.series.is_some()
            {
                periodic = false;
            }
            Some((page, start, rows, Mask(if periodic { mask } else { 0 })))
        })
    }

    #[inline]
    fn matches(self, page: &Page<'a>, i: usize, n: u32) -> bool {
        if !self.keys.matches(self.q, |f| page.at(f, i)) {
            return false;
        }
        if self.q.head {
            let next = page.0[NEXT].value(i);
            if next != 1 && next <= self.cut as u64 {
                return false;
            }
        }
        if self.keys.line.is_some() {
            let pos = boundary(self.sources, 12, |r| u32_at(r, 4) < n);
            if pos == self.sources.len()
                || u32_at(self.sources, pos + 4) != n
                || u32_at(self.sources, pos + 8) > self.cut
            {
                return false;
            }
        }
        self.q.contains.as_ref().is_none_or(|s| {
            self.image
                .word(page.at(Field::Name, i) as u32)
                .is_some_and(|name| name.contains(s))
        })
    }
}
