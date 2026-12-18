//! Small indexed selections, newest first. Results are IDs in the same pool.
use super::{Evidence, Id, Kind, Pool, Postings, Relation, Row};
use crate::index::Source;
use std::str::FromStr;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub kind: Option<Kind>,
    pub name: Option<String>,
    pub ty: Option<String>,
    pub contains: Option<String>,
    pub evidence: Option<Evidence>,
    pub relation: Option<Relation>,
    pub from: Option<u32>,
    pub to: Option<u32>,
    pub scope: Option<u32>,
    pub body: Option<u32>,
    pub series: Option<u32>,
    pub after: u32,
    pub at: Option<u32>,
    pub head: bool,
}

fn number(raw: &str) -> Result<u32, String> {
    raw.trim_start_matches('#')
        .parse()
        .map_err(|_| format!("expected a record number, got '{raw}'"))
}

impl Query {
    /// Example: `kind=link rel=input to=41 after=10 at=99`. Quoted text permits spaces.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut q = Self::default();
        let mut term = String::new();
        let mut quoted = false;
        for c in text.chars().chain([' ']) {
            if c == '"' {
                quoted = !quoted;
            } else if !quoted && c.is_whitespace() {
                if term.is_empty() {
                    continue;
                }
                if term == "head" {
                    q.head = true;
                } else if let Some((k, v)) = term.split_once('=') {
                    if v.is_empty() {
                        return Err(format!("missing {k} value"));
                    }
                    match k {
                        "kind" => q.kind = Some(Kind::from_str(v)?),
                        "op" => {
                            q.kind = Some(Kind::Instruction);
                            q.name = Some(v.to_ascii_lowercase());
                        }
                        "name" | "path" => q.name = Some(v.to_owned()),
                        "type" => q.ty = Some(v.to_owned()),
                        "evidence" => q.evidence = Some(Evidence::from_str(v)?),
                        "rel" => q.relation = Some(Relation::from_str(v)?),
                        "from" => q.from = Some(number(v)?),
                        "to" => q.to = Some(number(v)?),
                        "scope" => q.scope = Some(number(v)?),
                        "body" => q.body = Some(number(v)?),
                        "series" => q.series = Some(number(v)?),
                        "after" => q.after = number(v)?,
                        "at" => q.at = Some(number(v)?),
                        _ => return Err(format!("unknown filter '{k}'")),
                    }
                } else if q.contains.is_none() {
                    q.contains = Some(term.clone());
                } else {
                    return Err("quote a name containing spaces".into());
                }
                term.clear();
            } else {
                term.push(c);
            }
        }
        if quoted {
            return Err("missing closing quote".into());
        }
        Ok(q)
    }
}

fn postings(index: &Postings, key: u32) -> &[u32] {
    index
        .get(&key)
        .map(|ids| ids.as_slice())
        .unwrap_or_default()
}

struct Plan<'a> {
    source: Source<'a>,
    exact: bool,
    name: Option<u32>,
    ty: Option<u32>,
}

impl Pool {
    fn plan<'a>(&'a self, q: &Query, through: u32) -> Plan<'a> {
        let hi = q.at.unwrap_or(self.len).min(self.len).min(through);
        let lo = q.after.min(hi);
        let mut source = Source::run(lo..hi);
        let mut filters = 0;
        let mut consider = |next: Source<'a>| {
            if next.len <= source.len {
                source = next;
            }
            filters += 1;
        };
        let name = q
            .name
            .as_ref()
            .and_then(|s| self.words.keys.get(s.as_str()))
            .copied();
        let ty =
            q.ty.as_ref()
                .and_then(|s| self.words.keys.get(s.as_str()))
                .copied();
        if let Some(k) = q.kind {
            consider(self.by_kind[k as usize].select(lo, hi));
        }
        if let Some(r) = q.relation {
            consider(self.by_rel[r as usize].select(lo, hi));
        }
        if q.name.is_some() {
            consider(name.map_or_else(
                || Source::run(0..0),
                |k| self.words.names[k as usize].select(lo, hi),
            ));
        }
        if q.ty.is_some() {
            consider(ty.map_or_else(
                || Source::run(0..0),
                |k| self.words.types[k as usize].select(lo, hi),
            ));
        }
        if let Some(n) = q.from {
            consider(Source::list(postings(&self.outgoing, n), lo, hi));
        }
        if let Some(n) = q.to {
            consider(Source::list(postings(&self.incoming, n), lo, hi));
        }
        if let Some(n) = q.body {
            consider(Source::list(postings(&self.by_body, n), lo, hi));
        }
        if let Some(n) = q.scope {
            consider(Source::list(postings(&self.by_scope, n), lo, hi));
        }
        if let Some(n) = q.series {
            if self.id(n).is_some() && self.row(n).kind == Kind::Series {
                consider(self.words.names[self.row(n).name as usize].select(lo, hi));
            } else {
                consider(Source::run(0..0));
            }
        }
        let exact = filters <= 1
            && q.series.is_none()
            && !q.head
            && q.contains.is_none()
            && q.evidence.is_none();
        Plan {
            source,
            exact,
            name,
            ty,
        }
    }

    fn matches(&self, q: &Query, p: &Plan<'_>, n: u32, r: Row) -> bool {
        let link = r.kind == Kind::Link;
        q.kind.is_none_or(|k| k == r.kind)
            && p.name.is_none_or(|k| k == r.name)
            && p.ty.is_none_or(|k| k == r.ty)
            && q.evidence.is_none_or(|e| e == r.evidence)
            && q.relation.is_none_or(|rel| Some(rel) == r.relation)
            && q.from.is_none_or(|i| link && r.data[0] == i)
            && q.to.is_none_or(|i| link && r.data[1] == i)
            && q.scope.is_none_or(|i| link && r.data[2] == i)
            && q.body
                .is_none_or(|i| !link && r.kind != Kind::Sample && r.data[0] == i)
            && q.series
                .is_none_or(|i| r.kind == Kind::Sample && r.data[0] == i)
            && (!q.head || self.is_head(n, r, q.at))
            && q.contains
                .as_ref()
                .is_none_or(|s| self.words.words[r.name as usize].contains(s))
    }

    pub(super) fn is_head(&self, n: u32, r: Row, at: Option<u32>) -> bool {
        let versions = postings(&self.versions, r.name);
        let end = at.map_or(versions.len(), |cut| {
            versions.partition_point(|&i| i <= cut)
        });
        versions[..end].last() == Some(&n)
    }

    pub fn select<'a>(&'a self, q: &'a Query) -> impl DoubleEndedIterator<Item = Id> + 'a {
        self.select_through(q, self.len)
    }

    /// Page through a selection without moving its historical watermark.
    /// In particular, an old version does not become a head at a page boundary.
    pub fn select_through<'a>(
        &'a self,
        q: &'a Query,
        through: u32,
    ) -> impl DoubleEndedIterator<Item = Id> + 'a {
        let p = self.plan(q, through);
        p.source
            .clone()
            .ids()
            .rev()
            .filter(move |&n| p.exact || self.matches(q, &p, n, self.row(n)))
            .map(|n| self.local(n))
    }

    pub fn count(&self, q: &Query) -> usize {
        let plan = self.plan(q, self.len);
        if plan.exact {
            plan.source.len
        } else {
            self.select(q).count()
        }
    }

    pub fn outgoing(&self, id: Id) -> impl DoubleEndedIterator<Item = Id> + '_ {
        self.links(id, &self.outgoing)
    }
    pub fn incoming(&self, id: Id) -> impl DoubleEndedIterator<Item = Id> + '_ {
        self.links(id, &self.incoming)
    }
    fn links<'a>(
        &'a self,
        id: Id,
        index: &'a Postings,
    ) -> impl DoubleEndedIterator<Item = Id> + 'a {
        let slice = self.check(id).ok().map_or(&[][..], |n| postings(index, n));
        slice.iter().rev().map(|&n| self.local(n))
    }

    pub fn heads(&self) -> impl Iterator<Item = Id> + '_ {
        self.versions
            .values()
            .filter_map(|ids| ids.last().map(|&n| self.local(n)))
    }
}
