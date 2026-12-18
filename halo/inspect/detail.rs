//! Navigation shared by a terminal and a pipe. Keep the claim addressable even
//! when the short path goes straight to the other endpoint.
use super::view;
use halo_core::{Id, Kind, Pool, Query, ROWS, Relation};
use std::borrow::Cow;

// Use the same explicit numeric encoding in the terminal and the pipe.
// Only constant-time counters belong on the frame path.
pub(super) type Totals = [(&'static str, u64); 14];

pub(super) fn totals(p: &Pool, excluded: usize, lost: usize, retries: usize) -> Totals {
    let s = p.stats();
    [
        ("shared bytes", s.unique_bytes),
        ("submitted bytes", s.logical_bytes),
        ("reused bytes", s.logical_bytes - s.unique_bytes),
        ("column bytes", s.column_bytes as u64),
        ("bodies", s.bodies as u64),
        ("posting IDs", s.posting_ids as u64),
        ("names", s.names as u64),
        ("files", s.files as u64),
        ("missing paths", s.path_gaps as u64),
        ("excluded", excluded as u64),
        ("lost hints", lost as u64),
        ("read retries", retries as u64),
        ("rows", s.records.into()),
        ("epoch", p.epoch()),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Hop {
    pub target: Id,
    pub claim: Option<Id>,
    pub via: &'static str,
}

impl Hop {
    pub fn label(&self, p: &Pool) -> String {
        if let Some(edge) = self.claim {
            let r = p.get(edge).unwrap();
            format!(
                "{} {} {} [#{}]",
                self.via,
                r.ty,
                view::clean(r.name),
                edge.number()
            )
        } else {
            self.via.into()
        }
    }

    // Preserve the cursor across containment, but never infer ancestry from
    // a matching body. Two different files can contain the same bytes.
    pub fn offset(&self, p: &Pool, from: Id, byte: usize) -> Option<usize> {
        let edge = p.get(self.claim?)?;
        if edge.link?.relation != Relation::Part || edge.name != "range" {
            return None;
        }
        let a = p.get(from)?.range?;
        let b = p.get(self.target)?.range?;
        let n = (a.offset as usize + byte).checked_sub(b.offset as usize)?;
        (a.body == b.body && n < b.len as usize).then_some(n)
    }
}

pub(super) fn links(p: &Pool, id: Id, at: u32, skip: usize, limit: usize) -> Vec<Hop> {
    let r = p.get(id).unwrap();
    let mut direct = smallvec::SmallVec::<[Hop; 3]>::new();
    let mut add = |target, via| {
        direct.push(Hop {
            target,
            via,
            claim: None,
        })
    };
    if let Some(link) = r.link {
        add(link.from, "from");
        add(link.to, "to");
        if let Some(s) = link.scope {
            add(s, "scope");
        }
    }
    if let Some((s, _)) = r.sample {
        add(s, "series");
    }
    if r.kind == Kind::Data && r.ty == super::worktree::ENTRY {
        if let Some(head) = p.head_at(r.name, at) {
            add(head, "at path");
        }
    }
    let samples = Query {
        series: Some(id.number()),
        at: Some(at),
        ..Query::default()
    };
    direct
        .into_iter()
        .chain(
            p.outgoing(id)
                .chain(p.incoming(id))
                .filter(|edge| edge.number() <= at)
                .map(|edge| {
                    let link = p.get(edge).unwrap().link.unwrap();
                    let (via, target) = if link.from == id {
                        (">", link.to)
                    } else {
                        ("<", link.from)
                    };
                    Hop {
                        target,
                        via,
                        claim: Some(edge),
                    }
                }),
        )
        .chain(
            (r.kind == Kind::Series)
                .then(|| p.select(&samples))
                .into_iter()
                .flatten()
                .map(|target| Hop {
                    target,
                    via: "sample",
                    claim: None,
                }),
        )
        .skip(skip)
        .take(limit)
        .collect()
}

/// A logical field, with its encoding specified. These bytes are independent
/// of target CPU endianness, Rust enum layout and the product's memory.
pub(super) struct Field<'a> {
    pub key: &'static str,
    pub value: String,
    pub encoding: &'static str,
    pub bytes: Cow<'a, [u8]>,
    pub target: Option<Id>,
}

impl<'a> Field<'a> {
    /// Reuse the query language shared with the pipe. A cleaned or truncated
    /// label must never become an exact-name search for a different value.
    pub fn filter(&self) -> Option<String> {
        let key = match self.key {
            "relation" => "rel",
            "name" | "type" => {
                let text = std::str::from_utf8(&self.bytes).ok()?;
                if text != self.value || text.is_empty() || text.contains('"') || text.len() > 500 {
                    return None;
                }
                return Some(format!("{}=\"{text}\"", self.key));
            }
            "kind" | "evidence" | "body" | "series" | "from" | "to" | "scope" => self.key,
            _ => return None,
        };
        Some(format!("{key}={}", self.value))
    }

    fn number(key: &'static str, value: impl ToString, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            key,
            value: value.to_string(),
            encoding: "LE",
            bytes: Cow::Owned(bytes.into()),
            target: None,
        }
    }

    fn reference(key: &'static str, id: Id) -> Self {
        Self {
            target: Some(id),
            ..Self::number(key, format!("#{}", id.number()), id.number().to_le_bytes())
        }
    }

    fn text(key: &'static str, text: &'a str) -> Self {
        Self {
            key,
            value: view::clean(text),
            encoding: "UTF-8",
            bytes: Cow::Borrowed(text.as_bytes()),
            target: None,
        }
    }
}

pub(super) fn fields(p: &Pool, id: Id) -> Vec<Field<'_>> {
    let row = p.get(id).unwrap();
    let mut items = Vec::with_capacity(14);
    if let Some((series, value)) = row.sample {
        use halo_core::Value::*;
        let bytes = match value {
            U64(n) => n.to_le_bytes(),
            I64(n) => n.to_le_bytes(),
            F64(n) => n.to_le_bytes(),
        };
        items.push(Field::number("value", format!("{value:?}"), bytes));
        items.push(Field::reference("series", series));
    }
    if let Some(l) = row.link {
        items.push(Field::reference("from", l.from));
        items.push(Field::number(
            "relation",
            l.relation.as_str(),
            [l.relation as u8],
        ));
        items.push(Field::reference("to", l.to));
        if let Some(scope) = l.scope {
            items.push(Field::reference("scope", scope));
        }
    }
    if let Some((space, pc)) = p.location(id) {
        items.push(Field::reference("space", space));
        let key = if p.get(space).unwrap().kind == Kind::Section {
            "section +"
        } else {
            "image +"
        };
        items.push(Field::number(key, format!("0x{pc:X}"), pc.to_le_bytes()));
    }
    if let Some(r) = row.range {
        for (key, value) in [("body", r.body), ("start", r.offset), ("length", r.len)] {
            items.push(Field::number(key, value, value.to_le_bytes()));
        }
    }
    let index = (id.number() - 1) as usize;
    let batch = p.batches().nth(index / ROWS).unwrap();
    let i = index % ROWS;
    items.extend([
        Field::text("name", row.name),
        Field::text("type", row.ty),
        Field::number("kind", row.kind.as_str(), [row.kind as u8]),
        Field::number("evidence", row.evidence.as_str(), [row.evidence as u8]),
        Field::number("time ns", row.nanos, row.nanos.to_le_bytes()),
        Field::number("record", id.number(), id.number().to_le_bytes()),
        Field::number(
            "epoch",
            format!("{:016x}", id.epoch()),
            id.epoch().to_le_bytes(),
        ),
        Field::number("name key", batch.names[i], batch.names[i].to_le_bytes()),
        Field::number("type key", batch.types[i], batch.types[i].to_le_bytes()),
    ]);
    items
}
