//! A range owns a lease on immutable blocks. Shifting a view never copies the bytes.
use crate::{Error, Result};
use sha2::{Digest, Sha256};
use smallvec::SmallVec;
use std::{collections::HashMap, ops::Range, sync::Arc};

pub const BLOCK: usize = 64 * 1024;

/// Compute keys beside the producer, before acquiring the pool's write lock.
/// The borrow keeps the original bytes unchanged until equality is checked.
pub struct Prepared<'a> {
    pub(super) raw: &'a [u8],
    allocation: Option<&'a Arc<Vec<u8>>>,
    hash: [u8; 32],
    keys: Vec<[u8; 32]>,
}

impl<'a> Prepared<'a> {
    pub fn new(raw: &'a [u8]) -> Result<Self> {
        u32::try_from(raw.len()).map_err(|_| Error::BodyTooLarge)?;
        let mut digest = Sha256::new();
        let mut keys = Vec::new();
        if raw.len() <= BLOCK {
            digest.update(raw);
        } else {
            keys.reserve(raw.len().div_ceil(BLOCK));
            for part in raw.chunks(BLOCK) {
                digest.update(part);
                keys.push(Sha256::digest(part).into());
            }
        }
        Ok(Self {
            raw,
            allocation: None,
            hash: digest.finalize().into(),
            keys,
        })
    }

    /// Adopt the producer's immutable allocation if its blocks are new.
    /// A partly shared input retains only the missing blocks, so a one-byte
    /// suffix cannot pin a second copy of a large file.
    pub fn shared(bytes: &'a Arc<Vec<u8>>) -> Result<Self> {
        let mut input = Self::new(bytes)?;
        if bytes.capacity() == bytes.len() {
            input.allocation = Some(bytes);
        }
        Ok(input)
    }
}

#[derive(Clone)]
enum Block {
    Single(Arc<[u8]>),
    Region(Arc<Vec<u8>>, u16),
}

impl AsRef<[u8]> for Block {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Single(buf) => buf,
            Self::Region(buf, idx) => {
                let start = usize::from(*idx) * BLOCK;
                &buf[start..start.saturating_add(BLOCK).min(buf.len())]
            }
        }
    }
}

pub(super) struct Body {
    hash: [u8; 32],
    blocks: SmallVec<[Block; 1]>,
    len: u32,
}

impl Body {
    fn matches(&self, raw: &[u8]) -> bool {
        self.len as usize == raw.len()
            && match self.blocks.as_slice() {
                [] => raw.is_empty(),
                [only] => only.as_ref() == raw,
                many => many.iter().map(AsRef::as_ref).eq(raw.chunks(BLOCK)),
            }
    }
}

/// A cheap, independent view into a body, safe to pass to a reader after unlocking the pool.
#[derive(Clone)]
pub struct Bytes {
    body: Arc<Body>,
    start: u32,
    len: u32,
}

impl Bytes {
    pub fn len(&self) -> usize {
        self.len as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The digest covers the whole backing body. A slice is identified by this and its range.
    pub fn body_hash(&self) -> &[u8; 32] {
        &self.body.hash
    }

    pub fn range(&self) -> Range<u32> {
        self.start..self.start + self.len
    }

    pub fn slice(&self, range: Range<usize>) -> Option<Self> {
        if range.start > range.end || range.end > self.len() {
            return None;
        }
        Some(Self {
            body: self.body.clone(),
            start: self.start + range.start as u32,
            len: range.len() as u32,
        })
    }

    pub fn byte(&self, offset: usize) -> Option<u8> {
        if offset >= self.len() {
            return None;
        }
        let i = self.start as usize + offset;
        Some(self.body.blocks[i / BLOCK].as_ref()[i % BLOCK])
    }

    /// Bit zero is the least significant bit of byte zero.
    pub fn bit(&self, index: usize) -> Option<bool> {
        Some(self.byte(index / 8)? & (1 << (index % 8)) != 0)
    }

    pub fn chunks(&self) -> impl Iterator<Item = &[u8]> {
        let mut pos = self.start as usize;
        let end = pos + self.len();
        std::iter::from_fn(move || {
            if pos == end {
                return None;
            }
            let offset = pos % BLOCK;
            let n = (end - pos).min(BLOCK - offset);
            let bytes = &self.body.blocks[pos / BLOCK].as_ref()[offset..offset + n];
            pos += n;
            Some(bytes)
        })
    }

    /// Borrow this range directly if its backing storage is contiguous.
    pub fn contiguous(&self) -> Option<&[u8]> {
        if self.is_empty() {
            return Some(&[]);
        }
        let start = self.start as usize;
        let offset = start % BLOCK;
        let block = &self.body.blocks[start / BLOCK];
        if let Some(bytes) = block.as_ref().get(offset..offset + self.len()) {
            return Some(bytes);
        }
        // Only a completely new body can assign its own allocation to all
        // blocks. A reused first block alone cannot establish contiguity.
        if let Block::Region(buf, i) = block {
            if *i as usize==start/BLOCK && buf.len()==self.body.len as usize &&
               self.body.blocks[start/BLOCK..=(start+self.len()-1)/BLOCK].iter().enumerate()
                    .all(|(n,b)|matches!(b,Block::Region(data,k) if Arc::ptr_eq(data,buf) && *k as usize == *i as usize+n)){
                return buf.get(start..start+self.len());
            }
        }
        None
    }

    /// A borrowed slice unless the range straddles independent blocks.
    pub fn as_slice(&self) -> std::borrow::Cow<'_, [u8]> {
        match self.contiguous() {
            Some(b) => std::borrow::Cow::Borrowed(b),
            None => std::borrow::Cow::Owned(self.to_vec()),
        }
    }

    pub fn to_vec(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.len());
        for chunk in self.chunks() {
            out.extend_from_slice(chunk);
        }
        out
    }
}

// One digest directory for both whole bodies and fragments. Keep the
// first owner and block position instead of another allocation or pointer.
// At 64 KiB every block index in a 32-bit body fits into 16 bits.
#[derive(Clone, Copy)]
enum Place {
    Whole(u32),
    Block(u32, u16),
}
const _: () = assert!(u32::MAX as usize / BLOCK <= u16::MAX as usize);

#[derive(Default)]
pub(super) struct Arena {
    directory: HashMap<[u8; 32], Place>,
    pub(super) bodies: Vec<Arc<Body>>,
    pub used: u64,
}

impl Arena {
    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    pub fn whole(&self, id: u32) -> Bytes {
        self.view(id, 0, self.bodies[(id - 1) as usize].len)
    }

    pub fn view(&self, id: u32, start: u32, len: u32) -> Bytes {
        let body = self.bodies[(id - 1) as usize].clone();
        debug_assert!(start + len <= body.len);
        Bytes { body, start, len }
    }

    // A revision is always a whole body. Rule out a changed digest before
    // touching the old blocks, without acquiring another reference to them.
    pub fn matches(&self, id: u32, data: &Prepared<'_>) -> bool {
        let old = &self.bodies[(id - 1) as usize];
        old.hash == data.hash && old.matches(data.raw)
    }

    // Hashes select candidates. Equality is always checked against the actual bytes.
    pub fn intern(&mut self, data: Prepared<'_>, budget: u64) -> Result<u32> {
        let Prepared {
            raw,
            hash,
            keys,
            allocation,
        } = data;
        let len = raw.len() as u32;
        let old = self.directory.get(&hash).copied();
        if let Some(Place::Whole(id)) = old {
            let body = &self.bodies[(id - 1) as usize];
            if !body.matches(raw) {
                return Err(Error::DigestConflict);
            }
            return Ok(id);
        }

        if old.is_some() && (raw.is_empty() || !keys.is_empty()) {
            return Err(Error::DigestConflict);
        }
        let id = u32::try_from(self.bodies.len() + 1).map_err(|_| Error::Full)?;
        let mut blocks = SmallVec::<[Block; 1]>::with_capacity(raw.len().div_ceil(BLOCK));
        let mut pending = HashMap::new();
        let allocation = allocation.filter(|_| {
            old.is_none()
                && keys.iter().enumerate().all(|(i, key)| {
                    !self.directory.contains_key(key) && pending.insert(*key, i as u16).is_none()
                })
        });
        if allocation.is_none() {
            pending.clear();
        }
        let mut used = self.used;
        for (i, part) in raw.chunks(BLOCK).enumerate() {
            if let Some(data) = allocation {
                if !keys.is_empty() && keys[i] == hash {
                    return Err(Error::DigestConflict);
                }
                used += part.len() as u64;
                if used > budget {
                    return Err(Error::PayloadLimit);
                }
                blocks.push(Block::Region(data.clone(), i as u16));
                continue;
            }
            let prior = if keys.is_empty() {
                old
            } else {
                if keys[i] == hash {
                    return Err(Error::DigestConflict);
                }
                self.directory.get(&keys[i]).copied()
            };
            let existing = match prior {
                Some(Place::Whole(n)) => {
                    let b = &self.bodies[(n - 1) as usize];
                    if b.len as usize != part.len() {
                        return Err(Error::DigestConflict);
                    }
                    b.blocks.first()
                }
                Some(Place::Block(n, j)) => Some(&self.bodies[(n - 1) as usize].blocks[j as usize]),
                None if !keys.is_empty() => pending.get(&keys[i]).map(|&j| &blocks[j as usize]),
                None => None,
            };
            if let Some(block) = existing {
                if block.as_ref() != part {
                    return Err(Error::DigestConflict);
                }
                blocks.push(block.clone());
            } else {
                used += part.len() as u64;
                if used > budget {
                    return Err(Error::PayloadLimit);
                }
                blocks.push(Block::Single(Arc::from(part)));
                if !keys.is_empty() {
                    pending.insert(keys[i], i as u16);
                }
            }
        }
        // Only publish after all comparisons and budget checks succeed.
        self.used = used;
        self.bodies.push(Arc::new(Body { hash, blocks, len }));
        if !pending.is_empty() {
            self.directory
                .extend(pending.into_iter().map(|(k, i)| (k, Place::Block(id, i))));
        }
        self.directory.insert(hash, Place::Whole(id));
        Ok(id)
    }
}
