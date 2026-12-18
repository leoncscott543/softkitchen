//! A line can be read before the first build. Only a recorded range and
//! correspondence connect it to compiler output, even if two files share bytes.
use halo_core::{Bytes, Id, Kind, Pool, Query, Relation};
use std::ops::Range;

const PAGE: usize = 4096;

/// One cumulative count per 4 KiB, plus the line ends in the current page.
/// Even a 64 MiB file of newlines needs only 64 KiB of counts and 16 KiB of ends.
pub(super) struct Lines {
    bytes: Bytes,
    counts: Vec<u32>,
    page: Option<usize>,
    ends: Vec<u32>,
}

impl Lines {
    pub(super) fn new(bytes: Bytes) -> Self {
        Self {
            bytes,
            counts: Vec::new(),
            page: None,
            ends: Vec::new(),
        }
    }

    pub(super) fn bytes(&self) -> &Bytes {
        &self.bytes
    }

    fn before(&self, page: usize) -> usize {
        if page == 0 {
            0
        } else {
            self.counts[page - 1] as usize
        }
    }

    fn slice(&self, page: usize) -> Bytes {
        let start = page * PAGE;
        let end = start.saturating_add(PAGE).min(self.bytes.len());
        self.bytes.slice(start..end).unwrap()
    }

    fn visit(&mut self, page: usize) {
        if self.page == Some(page) {
            return;
        }
        let start = page * PAGE;
        let bytes = self.slice(page);
        self.ends.clear();
        for (i, b) in bytes.chunks().flatten().enumerate() {
            let next = start + i + 1;
            if *b == b'\n' || next == self.bytes.len() {
                self.ends.push(next as u32);
            }
        }
        self.page = Some(page);
    }

    // Count a skipped page without filling or evicting the visible offsets.
    fn advance(&mut self) -> bool {
        let page = self.counts.len();
        let pages = self.bytes.len().div_ceil(PAGE);
        if page == pages {
            return false;
        }
        let mut count = self.before(page);
        for chunk in self.slice(page).chunks() {
            count += chunk.iter().filter(|&&b| b == b'\n').count();
        }
        if page + 1 == pages && self.bytes.byte(self.bytes.len() - 1) != Some(b'\n') {
            count += 1;
        }
        self.counts.push(count as u32);
        true
    }

    pub(super) fn len(&mut self) -> usize {
        while self.advance() {}
        self.before(self.counts.len())
    }

    fn end(&mut self, index: usize) -> Option<usize> {
        while self.before(self.counts.len()) <= index {
            if !self.advance() {
                return None;
            }
        }
        let page = self.counts.partition_point(|&n| n as usize <= index);
        self.visit(page);
        Some(self.ends[index - self.before(page)] as usize)
    }

    pub(super) fn range(&mut self, index: usize) -> Option<Range<usize>> {
        if index >= self.bytes.len() {
            return None;
        }
        let end = self.end(index)?;
        let start = if index == 0 { 0 } else { self.end(index - 1)? };
        Some(start..end)
    }

    /// Clamp offsets past EOF to the last real line. Empty files have no range.
    pub(super) fn index_at(&mut self, offset: usize) -> usize {
        if self.bytes.is_empty() {
            return 0;
        }
        let offset = offset.min(self.bytes.len() - 1);
        let page = offset / PAGE;
        while self.counts.len() < page {
            self.advance();
        }
        self.visit(page);
        self.before(page) + self.ends.partition_point(|&n| n as usize <= offset)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Witness {
    pub line: Id,
    pub claim: Option<Id>,
    pub target: Id,
}

// Pool::span records the containing file as the first scoped range claim.
// A cut can fall between publication of the line and that of the claim.
fn parent(p: &Pool, line: Id, cut: u32) -> Option<Id> {
    let row = p.get(line)?;
    if row.kind != Kind::Line || line.number() > cut {
        return None;
    }
    let span = row.range?;
    let edge = p.outgoing(line).next_back()?;
    let claim = p.get(edge)?;
    let link = claim.link?;
    let file = p.get(link.to)?;
    (edge.number() <= cut
        && link.relation == Relation::Part
        && claim.name == "range"
        && link.scope == Some(link.to)
        && file.kind == Kind::File
        && file.range?.body == span.body)
        .then_some(link.to)
}

pub(super) fn origin(p: &Pool, id: Id, cut: u32) -> Option<(Id, Id)> {
    if id.number() > cut {
        return None;
    }
    let row = p.get(id)?;
    if row.kind == Kind::Line {
        return Some((parent(p, id, cut)?, id));
    }
    // A value reported by the opcode logger is a fresh occurrence. Do not
    // guess which operation produced a shared datum, or traverse cycles.
    if row.kind == Kind::Data && row.ty == "i64le" {
        let mut ops = p
            .outgoing(id)
            .chain(p.incoming(id))
            .filter(|e| e.number() <= cut)
            .filter_map(|edge| {
                let link = p.get(edge)?.link?;
                let op = match link.relation {
                    Relation::Input if link.from == id => link.to,
                    Relation::Output if link.to == id => link.from,
                    _ => return None,
                };
                (p.get(op)?.kind == Kind::Operation).then_some(op)
            });
        let op = ops.next()?;
        return if ops.next().is_none() {
            origin(p, op, cut)
        } else {
            None
        };
    }
    row.link
        .into_iter()
        .chain(
            p.outgoing(id)
                .filter(|i| i.number() <= cut)
                .filter_map(|i| p.get(i)?.link),
        )
        .find_map(|link| {
            if link.relation != Relation::Corresponds {
                return None;
            }
            Some((parent(p, link.to, cut)?, link.to))
        })
}

/// Each build has its own line occurrence. Keep newer groups first, then
/// order instructions by address inside their image. Preserve every claim.
pub(super) fn witnesses(
    p: &Pool,
    file: Id,
    index: usize,
    range: Range<usize>,
    cut: u32,
) -> Vec<Witness> {
    let mut out = Vec::new();
    let Some(r) = p
        .get(file)
        .filter(|r| r.kind == Kind::File && file.number() <= cut)
    else {
        return out;
    };
    let q = Query {
        kind: Some(Kind::Line),
        name: Some(format!("{}:{}", r.name, index.saturating_add(1))),
        at: Some(cut),
        ..Query::default()
    };
    for line in p.select(&q) {
        let Some(span) = p.get(line).and_then(|r| r.range) else {
            continue;
        };
        if span.offset as usize != range.start
            || span.len as usize != range.len()
            || parent(p, line, cut) != Some(file)
        {
            continue;
        }
        let first = out.len();
        out.extend(
            p.incoming(line)
                .filter(|i| i.number() <= cut)
                .filter_map(|edge| {
                    let link = p.get(edge)?.link?;
                    (link.relation == Relation::Corresponds).then_some(Witness {
                        line,
                        claim: Some(edge),
                        target: link.from,
                    })
                }),
        );
        if first == out.len() {
            out.push(Witness {
                line,
                claim: None,
                target: line,
            });
        } else {
            out[first..].sort_by_key(|w| match p.location(w.target) {
                Some((space, pc)) => (0, space.number(), pc),
                None => (1, 0, u64::from(w.target.number())),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use halo_core::{BLOCK, Evidence};

    #[test]
    fn ranges_and_offsets_match_an_independent_scan() {
        let mut pool = Pool::new().unwrap();
        let mut long = vec![b'x'; BLOCK - 1];
        long.extend_from_slice(b"\r\n\nlast");
        for data in [vec![], b"\r\na\n\n".to_vec(), long, vec![b'\n'; PAGE * 3]] {
            let file = pool.put("lines", "utf8", &data).unwrap();
            let mut lines = Lines::new(pool.bytes(file).unwrap());
            assert_eq!(lines.bytes().len(), data.len());
            let expected: Vec<_> = data.split_inclusive(|&b| b == b'\n').collect();
            assert_eq!(lines.range(0), expected.first().map(|line| 0..line.len()));
            if data.first() == Some(&b'\n') {
                assert_eq!(lines.counts.len(), 1);
            }
            assert_eq!(lines.index_at(usize::MAX), expected.len().saturating_sub(1));
            assert_eq!(lines.len(), expected.len());
            assert_eq!(lines.range(expected.len()), None);
            let mut end = data.len();
            for (i, line) in expected.iter().enumerate().rev() {
                let start = end - line.len();
                assert_eq!(lines.index_at(start), i);
                assert_eq!(lines.index_at(end - 1), i);
                assert_eq!(lines.range(i), Some(start..end));
                end = start;
            }
        }
    }

    #[test]
    fn same_source_bytes_do_not_join_files_builds_or_future_claims() {
        let mut p = Pool::new().unwrap();
        let file = p.put("m.c", "c", b"x\n").unwrap();
        let other = p.put("other", "c", b"x\n").unwrap();
        let span = |p: &mut Pool, file| p.span(file, 0..2, Kind::Line, "m.c:1", "source").unwrap();
        let first = span(&mut p, file);
        let next = span(&mut p, file);
        span(&mut p, other);
        p.span(file, 1..2, Kind::Line, "m.c:1", "source").unwrap();
        let image = p
            .add(
                Kind::Image,
                "sample",
                "test",
                Some(b"\x90\x90"),
                Evidence::Declared,
            )
            .unwrap();
        let lo = p.instruction(image, 1, 0..1, "nop", "x86_64").unwrap();
        let hi = p.instruction(image, 2, 1..2, "nop", "x86_64").unwrap();
        let call = p
            .add(Kind::Operation, "f", "call", None, Evidence::Derived)
            .unwrap();
        let connect = |p: &mut Pool, op| {
            p.connect(
                op,
                Relation::Corresponds,
                next,
                "test",
                Some(image),
                Evidence::Derived,
            )
            .unwrap()
        };
        let high_claim = connect(&mut p, hi);
        let cut = p.len();
        let low_claim = connect(&mut p, lo);
        connect(&mut p, call);
        p.connect(
            call,
            Relation::Precedes,
            next,
            "order",
            None,
            Evidence::Declared,
        )
        .unwrap();
        p.put("m.c", "c", b"y\n").unwrap();
        let undo = p.put("m.c", "c", b"x\n").unwrap();
        assert!(witnesses(&p, undo, 0, 0..2, p.len()).is_empty());
        assert_eq!(origin(&p, first, first.number()), None);
        assert_eq!(origin(&p, first, cut), Some((file, first)));
        assert_eq!(origin(&p, lo, cut), None);
        assert_eq!(origin(&p, low_claim, cut), None);
        assert_eq!(origin(&p, high_claim, cut), Some((file, next)));
        assert_eq!(origin(&p, lo, p.len()), Some((file, next)));
        let prior = witnesses(&p, file, 0, 0..2, cut);
        assert_eq!(
            prior,
            [
                Witness {
                    line: next,
                    claim: Some(high_claim),
                    target: hi
                },
                Witness {
                    line: first,
                    claim: None,
                    target: first
                },
            ]
        );
        let now = witnesses(&p, file, 0, 0..2, p.len());
        assert_eq!(now[0].claim, Some(low_claim));
        assert_eq!(
            now.iter().map(|w| w.target).collect::<Vec<_>>(),
            [lo, hi, call, first]
        );
    }
}
