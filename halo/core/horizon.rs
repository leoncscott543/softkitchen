//! One read boundary for paths, bytes and relationships. Keep a Moment across
//! edits. Borrow a Horizon only while reading the pool.

use super::{Bytes, Error, Id, Kind, Pool, Postings, Record, Relation, Result, index::Source};
use std::{fmt, str::FromStr};

/// An inclusive prefix of one session. Cut zero is the empty project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Moment {
    epoch: u64,
    cut: u32,
}

impl Moment {
    /// Stop exactly at this row. A later link to it is still in the future.
    pub fn through(id: Id) -> Self {
        Self {
            epoch: id.epoch(),
            cut: id.number(),
        }
    }

    pub fn epoch(self) -> u64 {
        self.epoch
    }

    pub fn cut(self) -> u32 {
        self.cut
    }
}

// Keep the epoch even in a copyable reference. A row and a moment at the
// same number are different things, including when passed through text.
fn reference(s: &str, separator: char) -> Option<(u64, u32)> {
    let (epoch, n) = s.split_once(separator)?;
    if epoch.len() != 16
        || !epoch.bytes().all(|b| b.is_ascii_hexdigit())
        || !n.bytes().all(|b| b.is_ascii_digit())
        || (n.len() > 1 && n.starts_with('0'))
    {
        return None;
    }
    Some((u64::from_str_radix(epoch, 16).ok()?, n.parse().ok()?))
}

impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}@{}", self.epoch, self.cut)
    }
}

impl FromStr for Moment {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        let (epoch, cut) = reference(s, '@').ok_or(Error::UnknownMoment)?;
        Ok(Self { epoch, cut })
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}#{}", self.epoch, self.number)
    }
}

impl FromStr for Id {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        let (epoch, number) = reference(s, '#')
            .filter(|&(_, n)| n > 0)
            .ok_or(Error::UnknownId)?;
        Ok(Self { epoch, number })
    }
}

/// One way into the recorded project. Links are records with their own ID,
/// role (name), evidence, endpoints and optional scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Select<'a> {
    Timeline,
    Since(Moment),
    /// Latest observation of each path, including removals and gaps.
    State,
    /// Path observations only, even if a symbol or action has the same name.
    History(&'a str),
    Kind(Kind),
    Relation(Relation),
    From(Id),
    To(Id),
    Scope(Id),
}

/// A read-only view. A record ID cannot be used in place of a moment.
///
/// ```compile_fail
/// # use halo_core::{Id, Pool};
/// fn look(pool: &Pool, id: Id) {
///     pool.at(id).unwrap();
/// }
/// ```
#[derive(Clone, Copy)]
pub struct Horizon<'a> {
    pool: &'a Pool,
    at: Moment,
}

impl Pool {
    /// Keep this token when releasing a reader or letting the writer advance.
    pub fn moment(&self) -> Moment {
        Moment {
            epoch: self.epoch(),
            cut: self.len(),
        }
    }

    pub fn view(&self) -> Horizon<'_> {
        Horizon {
            pool: self,
            at: self.moment(),
        }
    }

    /// Reopen a recorded prefix. Never substitute the latest state.
    pub fn at(&self, at: Moment) -> Result<Horizon<'_>> {
        self.view().at(at)
    }
}

impl<'p> Horizon<'p> {
    pub fn moment(self) -> Moment {
        self.at
    }

    /// Narrow a view without ever seeing past its original cut.
    pub fn at(self, at: Moment) -> Result<Self> {
        if at.epoch != self.at.epoch || at.cut > self.at.cut {
            return Err(Error::UnknownMoment);
        }
        Ok(Self { at, ..self })
    }

    fn check(self, id: Id) -> Result<u32> {
        if id.number() > self.at.cut {
            return Err(Error::UnknownId);
        }
        self.pool.check(id)
    }

    pub fn head(self, path: &str) -> Option<Record<'p>> {
        self.pool.get(self.pool.head_at(path, self.at.cut)?)
    }

    pub fn read(self, id: Id) -> Result<Record<'p>> {
        self.check(id)?;
        self.pool.get(id).ok_or(Error::UnknownId)
    }

    /// None means no body was captured. An empty body still returns a lease.
    pub fn bytes(self, id: Id) -> Result<Option<Bytes>> {
        self.check(id)?;
        Ok(self.pool.bytes(id))
    }

    /// Static address in the recorded section or image, if known.
    pub fn location(self, id: Id) -> Result<Option<(Id, u64)>> {
        self.check(id)?;
        Ok(self.pool.location(id))
    }

    /// Newest first. Use `.rev()` for publication order.
    pub fn query(
        self,
        select: Select<'_>,
    ) -> Result<impl DoubleEndedIterator<Item = Record<'p>> + use<'p>> {
        self.query_before(select, None)
    }

    /// Continue before the last returned ID without changing the moment that
    /// determines which paths are current.
    pub fn query_before(
        self,
        select: Select<'_>,
        before: Option<Id>,
    ) -> Result<impl DoubleEndedIterator<Item = Record<'p>> + use<'p>> {
        let end = match before {
            Some(id) => self.check(id)? - 1,
            None => self.at.cut,
        };
        let pool = self.pool;
        let list = |index: &'p Postings, key: u32| {
            let ids = index.get(&key).map_or(&[][..], |v| v.as_slice());
            Source::list(ids, 0, end)
        };
        let mut heads = Vec::new();
        let source = match select {
            Select::Timeline => Source::run(0..end),
            Select::State => {
                // Pick each path's head at the held cut *before* paging. Only
                // four bytes per selected path need ordering. Skip every
                // unrelated instruction, sample and claim.
                heads.extend(pool.versions.values().filter_map(|ids| {
                    let count = ids.partition_point(|&n| n <= self.at.cut);
                    ids[..count].last().copied().filter(|&n| n <= end)
                }));
                heads.sort_unstable();
                Source::run(0..0)
            }
            Select::Since(mark) => {
                self.at(mark)?;
                Source::run(mark.cut..end)
            }
            Select::History(path) => pool
                .words
                .keys
                .get(path)
                .map_or_else(|| Source::run(0..0), |&key| list(&pool.versions, key)),
            Select::Kind(k) => pool.by_kind[k as usize].select(0, end),
            Select::Relation(r) => pool.by_rel[r as usize].select(0, end),
            Select::From(id) => list(&pool.outgoing, self.check(id)?),
            Select::To(id) => list(&pool.incoming, self.check(id)?),
            Select::Scope(id) => list(&pool.by_scope, self.check(id)?),
        };
        Ok(source
            .ids()
            .chain(heads)
            .rev()
            .filter_map(move |n| pool.get(pool.local(n))))
    }
}
