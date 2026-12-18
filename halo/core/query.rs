//! Small indexed selections, newest first. Results are IDs in the same pool.
use super::{Evidence, Id, Kind, Pool, Postings, ROWS, Relation, columns::Field};
use crate::index::Source;
use std::str::FromStr;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub kind: Option<Kind>,
    pub name: Option<String>,
    pub ty: Option<String>,
    pub contains: Option<String>,
    /// The exact name of a line reached by a direct correspondence.
    pub source: Option<String>,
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
    #[inline]
    fn tags_only(&self) -> bool {
        self.contains.is_none()
            && self.evidence.is_none()
            && self.relation.is_none()
            && self.from.is_none()
            && self.to.is_none()
            && self.scope.is_none()
            && self.source.is_none()
            && self.body.is_none()
            && self.series.is_none()
            && !self.head
    }

    #[inline]
    fn only_kind(&self) -> Option<Kind> {
        let k = self.kind?;
        (self.name.is_none() && self.ty.is_none() && self.tags_only()).then_some(k)
    }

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
                        "source" => q.source = Some(v.to_owned()),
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

/// Fold a selection without materializing records or result arrays.
/// Byte totals count ranges, so two views of a file can overlap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Aggregate {
    pub rows: usize,
    pub bytes: u64,
    pub first_nanos: Option<u64>,
    pub last_nanos: Option<u64>,
}

impl Aggregate {
    pub(super) fn include(&mut self, time: u64, bytes: u64) {
        self.first_nanos = Some(self.first_nanos.map_or(time, |v| v.min(time)));
        self.last_nanos = Some(self.last_nanos.map_or(time, |v| v.max(time)));
        self.rows += 1;
        self.bytes += bytes;
    }
}

#[derive(Clone, Copy)]
pub(super) struct Keys {
    pub name: Option<u32>,
    pub ty: Option<u32>,
    pub line: Option<u32>,
}

impl Keys {
    pub fn resolve(q: &Query, mut key: impl FnMut(&str) -> Option<u32>) -> Self {
        Self {
            name: q.name.as_deref().and_then(&mut key),
            ty: q.ty.as_deref().and_then(&mut key),
            line: q.source.as_deref().and_then(key),
        }
    }

    /// Short-circuit predicates in place on either representation.
    #[inline]
    pub fn matches(self, q: &Query, value: impl Fn(Field) -> u64) -> bool {
        let kind = || value(Field::Kind);
        let link = || kind() == Kind::Link as u64;
        let sample = || kind() == Kind::Sample as u64;
        q.kind.is_none_or(|k| k as u64 == kind())
            && self.name.is_none_or(|k| k as u64 == value(Field::Name))
            && self.ty.is_none_or(|k| k as u64 == value(Field::Type))
            && q.evidence
                .is_none_or(|e| e as u64 == value(Field::Evidence))
            && q.relation
                .is_none_or(|r| r as u64 + 1 == value(Field::Relation))
            && q.from.is_none_or(|n| link() && n as u64 == value(Field::X))
            && q.to.is_none_or(|n| link() && n as u64 == value(Field::Y))
            && q.scope
                .is_none_or(|n| n != 0 && link() && n as u64 == value(Field::Z))
            && q.body
                .is_none_or(|n| n != 0 && !link() && !sample() && n as u64 == value(Field::X))
            && q.series
                .is_none_or(|n| sample() && n as u64 == value(Field::X))
    }
}

struct Plan<'a> {
    source: Source<'a>,
    exact: bool,
    tags_only: bool,
    keys: Keys,
    cut: u32,
}

impl Pool {
    fn plan<'a>(&'a self, q: &Query, after: u32, through: u32, at: u32) -> Plan<'a> {
        let cut = q.at.unwrap_or(self.len).min(self.len).min(at);
        let hi = cut.min(through);
        let lo = q.after.max(after).min(hi);
        if let Some(k) = q.only_kind() {
            return Plan {
                source: self.by_kind[k as usize].select(lo, hi),
                exact: true,
                tags_only: true,
                keys: Keys {
                    name: None,
                    ty: None,
                    line: None,
                },
                cut,
            };
        }
        let mut source = Source::run(lo..hi);
        let mut indexed = false;
        let mut exact = true;
        let mut consider = |next: Source<'a>| {
            if !indexed {
                source = next;
                indexed = true;
            } else if let (Some(a), Some(b)) = (source.dense(), next.dense()) {
                source = Source::run(a.start.max(b.start)..a.end.min(b.end));
            } else {
                if next.len < source.len {
                    source = next;
                }
                exact = false;
            }
        };
        let keys = Keys::resolve(q, |s| self.words.keys.get(s).copied());
        if let Some(k) = q.kind {
            consider(self.by_kind[k as usize].select(lo, hi));
        }
        if q.head {
            consider(self.path_rows.select(lo, hi));
        }
        if let Some(r) = q.relation {
            consider(self.by_rel[r as usize].select(lo, hi));
        }
        if q.name.is_some() {
            consider(keys.name.map_or_else(
                || Source::run(0..0),
                |k| self.words.names[k as usize].select(lo, hi),
            ));
        }
        if q.ty.is_some() {
            consider(keys.ty.map_or_else(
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
        if q.source.is_some() {
            consider(keys.line.map_or_else(
                || Source::run(0..0),
                |line| Source::list(postings(&self.by_line, line), lo, hi),
            ));
        }
        let exact = exact
            && q.series.is_none()
            && !q.head
            && q.contains.is_none()
            && q.evidence.is_none()
            && (q.source.is_none() || cut == self.len);
        let tags_only = q.tags_only();
        Plan {
            source,
            exact,
            tags_only,
            keys,
            cut,
        }
    }

    // An origin can acquire a witness after it was published. Its first
    // matching link fixes when it becomes visible to a historical query.
    pub(super) fn witness(&self, origin: u32, line: u32) -> Option<u32> {
        postings(&self.outgoing, origin)
            .iter()
            .copied()
            .find(|&id| {
                let r = self.row(id);
                if r.relation != Some(Relation::Corresponds) {
                    return false;
                }
                let target = self.row(r.data[1]);
                target.kind == Kind::Line && target.name == line
            })
    }

    #[inline(never)]
    fn matches(&self, q: &Query, plan: &Plan<'_>, n: u32) -> bool {
        let i = (n - 1) as usize;
        let b = self.pages[i / ROWS].batch(1);
        let j = i % ROWS;
        plan.keys.matches(q, |field| b.value(field, j))
            && (!q.head || self.is_head(n, b.names[j], plan.cut))
            && q.contains
                .as_ref()
                .is_none_or(|s| self.words.words[b.names[j] as usize].contains(s))
            && plan
                .keys
                .line
                .is_none_or(|line| self.witness(n, line).is_some_and(|id| id <= plan.cut))
    }

    pub(super) fn is_head(&self, n: u32, name: u32, cut: u32) -> bool {
        let versions = postings(&self.versions, name);
        let end = if cut == self.len {
            versions.len()
        } else {
            versions.partition_point(|&i| i <= cut)
        };
        versions[..end].last() == Some(&n)
    }

    #[inline(always)]
    fn numbers<'a>(
        &'a self,
        q: &'a Query,
        plan: Plan<'a>,
    ) -> impl DoubleEndedIterator<Item = u32> + 'a {
        plan.source.clone().ids().rev().filter(move |&n| {
            if plan.exact {
                return true;
            }
            if plan.tags_only {
                let i = (n - 1) as usize;
                return self.pages[i / ROWS].tags(i % ROWS, q.kind, plan.keys.name, plan.keys.ty);
            }
            self.matches(q, &plan, n)
        })
    }

    #[inline(always)]
    pub fn select<'a>(&'a self, q: &'a Query) -> impl DoubleEndedIterator<Item = Id> + 'a {
        self.select_at(q, self.len)
    }

    /// Hold a view at a revision without cloning its filter strings.
    #[inline(always)]
    pub fn select_at<'a>(
        &'a self,
        q: &'a Query,
        at: u32,
    ) -> impl DoubleEndedIterator<Item = Id> + 'a {
        self.numbers(q, self.plan(q, 0, at, at))
            .map(|n| self.local(n))
    }

    /// Page through a selection without moving its historical watermark.
    #[inline(always)]
    pub fn select_through<'a>(
        &'a self,
        q: &'a Query,
        through: u32,
    ) -> impl DoubleEndedIterator<Item = Id> + 'a {
        self.numbers(q, self.plan(q, 0, through, self.len))
            .map(|n| self.local(n))
    }

    /// Deliver a source match exactly once, when its first witness arrives.
    /// All other matches arrive at their own row, in publication order.
    #[inline(always)]
    pub fn arrivals<'a>(
        &'a self,
        q: &'a Query,
        after: u32,
        through: u32,
    ) -> impl Iterator<Item = Id> + 'a {
        let plan = self.plan(q, after, through, self.len);
        let source = if q.source.is_some() {
            self.by_rel[Relation::Corresponds as usize].select(after, through.min(plan.cut))
        } else {
            plan.source.clone()
        };
        source.ids().filter_map(move |n| {
            let id = if q.source.is_some() {
                let line = plan.keys.line?;
                let origin = self.row(n).data[0];
                if origin <= q.after
                    || self.witness(origin, line) != Some(n)
                    || q.name.is_some() && plan.keys.name.is_none()
                    || q.ty.is_some() && plan.keys.ty.is_none()
                    || !self.matches(q, &plan, origin)
                {
                    return None;
                }
                origin
            } else if plan.exact || self.matches(q, &plan, n) {
                n
            } else {
                return None;
            };
            Some(self.local(id))
        })
    }

    #[inline]
    pub fn count(&self, q: &Query) -> usize {
        if q.after == 0 && q.at.is_none_or(|at| at >= self.len) {
            if let Some(k) = q.only_kind() {
                return self.by_kind[k as usize].len();
            }
        }
        let plan = self.plan(q, 0, self.len, self.len);
        if plan.exact {
            plan.source.len
        } else {
            self.numbers(q, plan).count()
        }
    }

    /// A dense interval reads just kinds and lengths, plus endpoint
    /// timestamps. A sparse selection uses its narrowest posting list.
    pub fn aggregate(&self, q: &Query) -> Aggregate {
        let plan = self.plan(q, 0, self.len, self.len);
        let mut total = Aggregate::default();
        if let Some(range) = plan.source.dense().filter(|_| plan.exact) {
            let mut i = range.start as usize;
            let end = range.end as usize;
            while i < end {
                let b = self.pages[i / ROWS].batch(1);
                let a = i % ROWS;
                let z = (a + (end - i)).min(ROWS);
                total.first_nanos.get_or_insert(b.nanos[a]);
                total.last_nanos = Some(b.nanos[z - 1]);
                total.rows += z - a;
                total.bytes += b.kinds[a..z]
                    .iter()
                    .zip(&b.z[a..z])
                    .map(|(k, &len)| {
                        if matches!(k, Kind::Link | Kind::Sample) {
                            0
                        } else {
                            u64::from(len)
                        }
                    })
                    .sum::<u64>();
                i += z - a;
            }
        } else {
            for n in self.numbers(q, plan) {
                let i = (n - 1) as usize;
                let b = self.pages[i / ROWS].batch(1);
                let j = i % ROWS;
                let size = if matches!(b.kinds[j], Kind::Link | Kind::Sample) {
                    0
                } else {
                    u64::from(b.z[j])
                };
                total.include(b.value(Field::Nanos, j), size);
            }
        }
        total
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
