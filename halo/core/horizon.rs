//! One read boundary for paths, bytes and relationships. Keep a Moment across
//! edits. Borrow a Horizon only while reading the pool.

use super::{
    Bytes, Error, Frozen, FrozenBytes, Id, Kind, Pool, Postings, Record, Relation, Result,
    index::Source,
};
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

#[derive(Clone, Copy)]
enum Project<'a> {
    Live(&'a Pool),
    Saved(&'a Frozen<'a>),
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
    project: Project<'a>,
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
            project: Project::Live(self),
            at: self.moment(),
        }
    }

    /// Reopen a recorded prefix. Never substitute the latest state.
    pub fn at(&self, at: Moment) -> Result<Horizon<'_>> {
        self.view().at(at)
    }
}

impl Frozen<'_> {
    pub fn moment(&self) -> Moment {
        Moment {
            epoch: self.epoch(),
            cut: self.len(),
        }
    }

    pub fn view(&self) -> Horizon<'_> {
        Horizon {
            project: Project::Saved(self),
            at: self.moment(),
        }
    }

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
        if id.epoch() != self.at.epoch || id.number() > self.at.cut || id.number() == 0 {
            return Err(Error::UnknownId);
        }
        Ok(id.number())
    }

    pub fn head(self, path: &str) -> Option<Record<'p>> {
        match self.project {
            Project::Live(p) => p.get(p.head_at(path, self.at.cut)?),
            Project::Saved(p) => p
                .records(Select::History(path), self.at.cut, self.at.cut)
                .next(),
        }
    }

    pub fn read(self, id: Id) -> Result<Record<'p>> {
        self.check(id)?;
        match self.project {
            Project::Live(p) => p.get(id),
            Project::Saved(p) => p.get(id),
        }
        .ok_or(Error::UnknownId)
    }

    /// None means no body was captured. An empty body still returns Some.
    pub fn bytes(self, id: Id) -> Result<Option<Contents<'p>>> {
        self.check(id)?;
        Ok(match self.project {
            Project::Live(p) => p.bytes(id).map(Contents::Live),
            Project::Saved(p) => p.bytes(id).map(Contents::Saved),
        })
    }

    /// Static address in the recorded section or image, if known.
    pub fn location(self, id: Id) -> Result<Option<(Id, u64)>> {
        self.check(id)?;
        Ok(match self.project {
            Project::Live(p) => p.location(id),
            Project::Saved(p) => p.location(id),
        })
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
        match select {
            Select::Since(mark) => {
                self.at(mark)?;
            }
            Select::From(id) | Select::To(id) | Select::Scope(id) => {
                self.check(id)?;
            }
            _ => {}
        }
        let (live, saved) = match self.project {
            Project::Live(p) => (Some(p.records(select, self.at.cut, end)), None),
            Project::Saved(p) => (None, Some(p.records(select, self.at.cut, end))),
        };
        Ok(live
            .into_iter()
            .flatten()
            .chain(saved.into_iter().flatten()))
    }
}

impl Pool {
    fn records<'p>(
        &'p self,
        select: Select<'_>,
        cut: u32,
        end: u32,
    ) -> impl DoubleEndedIterator<Item = Record<'p>> + use<'p> {
        let pool = self;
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
                    let count = ids.partition_point(|&n| n <= cut);
                    ids[..count].last().copied().filter(|&n| n <= end)
                }));
                heads.sort_unstable();
                Source::run(0..0)
            }
            Select::Since(mark) => Source::run(mark.cut..end),
            Select::History(path) => pool
                .words
                .keys
                .get(path)
                .map_or_else(|| Source::run(0..0), |&key| list(&pool.versions, key)),
            Select::Kind(k) => pool.by_kind[k as usize].select(0, end),
            Select::Relation(r) => pool.by_rel[r as usize].select(0, end),
            Select::From(id) => list(&pool.outgoing, id.number()),
            Select::To(id) => list(&pool.incoming, id.number()),
            Select::Scope(id) => list(&pool.by_scope, id.number()),
        };
        source
            .ids()
            .chain(heads)
            .rev()
            .filter_map(move |n| pool.get(pool.local(n)))
    }
}

/// A live lease can outlast the pool. A saved range borrows its image.
/// Both can be traversed without flattening a body into a new allocation.
#[derive(Clone)]
pub enum Contents<'a> {
    Live(Bytes),
    Saved(FrozenBytes<'a>),
}

impl Contents<'_> {
    pub fn len(&self) -> usize {
        match self {
            Self::Live(b) => b.len(),
            Self::Saved(b) => b.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn slice(&self, range: std::ops::Range<usize>) -> Option<Self> {
        match self {
            Self::Live(b) => b.slice(range).map(Self::Live),
            Self::Saved(b) => b.slice(range).map(Self::Saved),
        }
    }

    pub fn byte(&self, offset: usize) -> Option<u8> {
        match self {
            Self::Live(b) => b.byte(offset),
            Self::Saved(b) => Some(b.chunk_at(offset)?[0]),
        }
    }

    /// Bit zero is the low bit of byte zero.
    pub fn bit(&self, index: usize) -> Option<bool> {
        Some(self.byte(index / 8)? & (1 << (index % 8)) != 0)
    }

    pub fn chunks(&self) -> impl Iterator<Item = &[u8]> {
        let (live, saved) = match self {
            Self::Live(b) => (Some(b.chunks()), None),
            Self::Saved(b) => (None, Some(b.chunks())),
        };
        live.into_iter()
            .flatten()
            .chain(saved.into_iter().flatten())
    }

    pub fn to_vec(&self) -> Vec<u8> {
        let mut data = Vec::with_capacity(self.len());
        for b in self.chunks() {
            data.extend_from_slice(b);
        }
        data
    }
}
