//! A frozen reader borrows one immutable image. All offsets are unsigned
//! little-endian file offsets. Queries neither inflate columns nor rebuild a pool.
mod codec;
mod scan;
#[cfg(test)]
mod tests;
mod write;

use super::{BLOCK, Evidence, Id, Kind, Pool, ROWS, Record, Relation, Row, columns::Field};
use codec::Page;
use sha2::{Digest, Sha256};
use std::{io, str};

const MAGIC: &[u8; 8] = b"HALOCOL\x01";
const HEADER: usize = 28;
const FOOTER: usize = 6 * 8;
const HASH: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrozenStats {
    pub rows: u32,
    pub column_bytes: u64,
    pub payload_bytes: u64,
    pub encoded_bytes: u64,
}

#[derive(Clone, Copy)]
pub struct Frozen<'a> {
    data: &'a [u8],
    epoch: u64,
    stats: FrozenStats,
    bodies: Directory<'a>,
    words: Directory<'a>,
    keys: &'a [u8],
    runs: &'a [u8],
    sources: &'a [u8],
    pages: Directory<'a>,
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..][..4].try_into().unwrap())
}

fn u64_at(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(data[at..][..8].try_into().unwrap())
}

// Direct indexing below is confined to fixed-size headers and directories
// whose lengths, offsets and sentinel were checked before exposure.
#[derive(Clone, Copy)]
struct Directory<'a> {
    data: &'a [u8],
    index: &'a [u8],
}

impl<'a> Directory<'a> {
    fn open(data: &'a [u8], first: usize, n: usize) -> Option<Self> {
        let bytes = n.checked_add(1)?.checked_mul(8)?;
        let index = data.get(first..)?.get(..bytes)?;
        let dir = Self { data, index };
        if dir.start(n) != first {
            return None;
        }
        let mut previous = HEADER;
        for i in 0..=n {
            let offset = usize::try_from(u64_at(index, i * 8)).ok()?;
            if offset < previous || offset > first {
                return None;
            }
            previous = offset;
        }
        Some(dir)
    }

    fn start(&self, i: usize) -> usize {
        u64_at(self.index, i * 8) as usize
    }
    fn len(&self) -> usize {
        self.index.len() / 8 - 1
    }
    fn item(&self, i: usize) -> &'a [u8] {
        &self.data[self.start(i)..self.start(i + 1)]
    }
    fn end(&self) -> usize {
        self.start(self.len()) + self.index.len()
    }
}

impl<'a> Frozen<'a> {
    /// Verify the checksum, directories and encoded page boundaries. The
    /// caller owns the backing bytes for every borrowed row, string and block.
    pub fn open(data: &'a [u8]) -> io::Result<Self> {
        Self::checked(data).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "incomplete, corrupt or unsupported Halo Core image",
            )
        })
    }

    fn checked(data: &'a [u8]) -> Option<Self> {
        if data.len() < HEADER + FOOTER + HASH || !data.starts_with(MAGIC) {
            return None;
        }
        let (input, digest) = data.split_at(data.len() - HASH);
        if &Sha256::digest(input)[..] != digest {
            return None;
        }
        let (input, footer) = input.split_at(input.len() - FOOTER);
        let offset = |n: usize| usize::try_from(u64_at(footer, n * 8)).ok();
        let rows = u32_at(input, 16);
        let nwords = u32_at(input, 20) as usize;
        let nbodies = u32_at(input, 24) as usize;
        let bodies = Directory::open(input, offset(0)?, nbodies)?;
        let words = Directory::open(input, offset(1)?, nwords)?;
        let runs = offset(2)?;
        let sources = offset(3)?;
        let first_page = offset(4)?;
        let pages = Directory::open(input, offset(5)?, (rows as usize).div_ceil(ROWS))?;
        if words.start(0) != bodies.end()
            || first_page != pages.start(0)
            || pages.end() != input.len()
        {
            return None;
        }
        let keys = input.get(words.end()..runs)?;
        let runs = input.get(runs..sources)?;
        let sources = input.get(sources..first_page)?;
        if keys.len() != nwords.checked_mul(4)? || runs.len() % 16 != 0 || sources.len() % 12 != 0 {
            return None;
        }
        let stats = FrozenStats {
            rows,
            encoded_bytes: data.len() as u64,
            payload_bytes: (bodies.start(0) - HEADER) as u64,
            column_bytes: (pages.start(pages.len()) - first_page) as u64,
        };
        let image = Self {
            data: input,
            epoch: u64_at(input, 8),
            stats,
            bodies,
            words,
            keys,
            runs,
            sources,
            pages,
        };
        for i in 0..nbodies {
            let body = bodies.item(i);
            if body.len() < 4 {
                return None;
            }
            let len = u32_at(body, 0) as usize;
            if body.len() != 4 + 8 * len.div_ceil(BLOCK) {
                return None;
            }
            for j in 0..len.div_ceil(BLOCK) {
                let start = usize::try_from(u64_at(body, 4 + j * 8)).ok()?;
                let width = (len - j * BLOCK).min(BLOCK);
                if start < HEADER || start.checked_add(width)? > bodies.start(0) {
                    return None;
                }
            }
        }
        let mut prev = None;
        for key in keys.chunks_exact(4) {
            let word = image.word(u32_at(key, 0))?;
            if prev.is_some_and(|w| w >= word) {
                return None;
            }
            prev = Some(word);
        }
        let mut last = 0;
        for run in runs.chunks_exact(16) {
            let first = u32_at(run, 0);
            let space = u32_at(run, 4);
            if first <= last || first > rows || space == 0 || space >= first {
                return None;
            }
            last = first;
        }
        let mut prior = None;
        for src in sources.chunks_exact(12) {
            let key = (u32_at(src, 0), u32_at(src, 4));
            let proof = u32_at(src, 8);
            if prior.is_some_and(|p| p >= key)
                || key.0 as usize >= nwords
                || key.1 == 0
                || key.1 >= proof
                || proof > rows
            {
                return None;
            }
            prior = Some(key);
        }
        for i in 0..pages.len() {
            Page::open(pages.item(i), image.page_len(i))?;
        }
        Some(image)
    }

    pub fn stats(&self) -> FrozenStats {
        self.stats
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn len(&self) -> u32 {
        self.stats.rows
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn id(&self, number: u32) -> Option<Id> {
        (number > 0 && number <= self.len()).then_some(Id {
            number,
            epoch: self.epoch,
        })
    }

    pub fn word(&self, k: u32) -> Option<&'a str> {
        if k as usize >= self.words.len() {
            return None;
        }
        str::from_utf8(self.words.item(k as usize)).ok()
    }

    fn page_len(&self, i: usize) -> usize {
        (self.len() as usize - i * ROWS).min(ROWS)
    }
    fn page(&self, i: usize) -> Page<'a> {
        Page::open(self.pages.item(i), self.page_len(i)).expect("checked page")
    }

    fn cell(&self, id: Id) -> Option<(Page<'a>, usize)> {
        if self.id(id.number)? != id {
            return None;
        }
        let zero = (id.number - 1) as usize;
        Some((self.page(zero / ROWS), zero % ROWS))
    }

    pub fn get(&self, id: Id) -> Option<Record<'a>> {
        let (page, i) = self.cell(id)?;
        self.decode(id, &page, i)
    }

    fn decode(&self, id: Id, page: &Page<'_>, i: usize) -> Option<Record<'a>> {
        let value = |f| page.at(f, i);
        let word = |f| u32::try_from(value(f)).ok();
        let kind = *Kind::ALL.get(word(Field::Kind)? as usize)?;
        let evidence = *Evidence::ALL.get(word(Field::Evidence)? as usize)?;
        let rel = word(Field::Relation)?;
        let relation = if rel == 0 {
            None
        } else {
            Some(*Relation::ALL.get((rel - 1) as usize)?)
        };
        let name = word(Field::Name)?;
        let ty = word(Field::Type)?;
        let data = [word(Field::X)?, word(Field::Y)?, word(Field::Z)?];
        if relation.is_some() != (kind == Kind::Link) {
            return None;
        }
        if kind == Kind::Link {
            if data[0] == 0 || data[1] == 0 || data.iter().any(|&v| v >= id.number) {
                return None;
            }
        } else if kind == Kind::Sample {
            if data[0] == 0 || data[0] >= id.number {
                return None;
            }
        } else if data[0] != 0 {
            self.range(data)?;
        }
        let r = Row {
            kind,
            evidence,
            relation,
            name,
            ty,
            data,
            nanos: value(Field::Nanos),
        };
        Some(Record::decode(id, r, self.word(name)?, self.word(ty)?))
    }

    fn range(&self, [body, start, len]: [u32; 3]) -> Option<FrozenBytes<'a>> {
        if body == 0 || body as usize > self.bodies.len() {
            return None;
        }
        let table = self.bodies.item((body - 1) as usize);
        let end = start.checked_add(len)?;
        if end > u32_at(table, 0) {
            return None;
        }
        Some(FrozenBytes {
            data: self.data,
            table: &table[4..],
            start: start as usize,
            end: end as usize,
        })
    }

    pub fn bytes(&self, id: Id) -> Option<FrozenBytes<'a>> {
        let r = self.get(id)?.range?;
        self.range([r.body, r.offset, r.len])
    }

    pub fn location(&self, id: Id) -> Option<(Id, u64)> {
        let (page, i) = self.cell(id)?;
        if page.at(Field::Kind, i) != Kind::Instruction as u64 {
            return None;
        }
        let end = boundary(self.runs, 16, |r| u32_at(r, 0) <= id.number);
        let run = self.runs.get(end.checked_sub(16)?..end)?;
        let (start, j) = self.cell(self.id(u32_at(run, 0))?)?;
        let delta = page.at(Field::Y, i).checked_sub(start.at(Field::Y, j))?;
        Some((self.id(u32_at(run, 4))?, u64_at(run, 8).checked_add(delta)?))
    }
}

fn boundary(bytes: &[u8], width: usize, before: impl Fn(&[u8]) -> bool) -> usize {
    let (mut lo, mut hi) = (0, bytes.len() / width);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if before(&bytes[mid * width..]) {
            lo = mid + 1
        } else {
            hi = mid
        }
    }
    lo * width
}

/// Borrow the original encoded payload, even when a view crosses shared blocks.
#[derive(Clone, Copy)]
pub struct FrozenBytes<'a> {
    data: &'a [u8],
    table: &'a [u8],
    start: usize,
    end: usize,
}
impl<'a> FrozenBytes<'a> {
    pub fn len(&self) -> usize {
        self.end - self.start
    }
    pub fn is_empty(&self) -> bool {
        self.end == self.start
    }
    pub fn slice(&self, range: std::ops::Range<usize>) -> Option<Self> {
        if range.start > range.end || range.end > self.len() {
            return None;
        }
        Some(Self {
            start: self.start + range.start,
            end: self.start + range.end,
            ..*self
        })
    }
    /// The suffix of one physical block, bounded to this record's range.
    pub fn chunk_at(&self, offset: usize) -> Option<&'a [u8]> {
        if offset >= self.len() {
            return None;
        }
        let pos = self.start + offset;
        let j = pos % BLOCK;
        let n = (self.end - pos).min(BLOCK - j);
        let start = u64_at(self.table, 8 * (pos / BLOCK)) as usize + j;
        Some(&self.data[start..start + n])
    }

    pub fn chunks(&self) -> impl Iterator<Item = &'a [u8]> + use<'a> {
        let view = *self;
        let mut pos = 0;
        std::iter::from_fn(move || {
            let chunk = view.chunk_at(pos)?;
            pos += chunk.len();
            Some(chunk)
        })
    }
    pub fn contiguous(&self) -> Option<&'a [u8]> {
        let mut chunks = self.chunks();
        let Some(first) = chunks.next() else {
            return Some(&[]);
        };
        let start = u64_at(self.table, 8 * (self.start / BLOCK)) as usize + self.start % BLOCK;
        let mut pos = start + first.len();
        for next in chunks {
            if next.as_ptr() != self.data.get(pos..)?.as_ptr() {
                return None;
            }
            pos += next.len();
        }
        self.data.get(start..pos)
    }
}
