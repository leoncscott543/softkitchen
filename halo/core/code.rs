//! Instruction starts in one address space. Sequential decoding appends one
//! bit per start and one row number. Late discoveries stay in a sparse tree
//! so inserting a missing instruction never shifts the whole image.
use crate::{Error, Id, Kind, Pool, Result};
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
pub(super) struct Code {
    spaces: HashMap<u32, Space>,
    pub(super) runs: Vec<Run>,
}

// The file-to-address translation is constant until a new section or mapping.
// A run starts at an instruction ID. Links and unrelated records may intervene.
#[derive(Clone, Copy)]
pub(super) struct Run {
    pub(super) first: u32,
    pub(super) space: u32,
    pub(super) address: u64,
}

#[derive(Default)]
struct Space {
    windows: Vec<Window>,
    ids: Vec<u32>,
    end: u64,
    late: BTreeMap<u64, u32>,
}

// A mask describes 64 possible byte positions. Empty gaps consume no windows.
struct Window {
    base: u64,
    starts: u64,
    first: u32,
}

impl Space {
    fn push(&mut self, address: u64, end: u64, id: u32) {
        if address < self.end {
            self.late.insert(address, id);
            return;
        }
        match self.windows.last_mut() {
            Some(w) if address - w.base < 64 => w.starts |= 1 << (address - w.base),
            _ => self.windows.push(Window {
                base: address,
                starts: 1,
                first: self.ids.len() as u32,
            }),
        }
        self.ids.push(id);
        self.end = end;
    }

    fn preceding(&self, address: u64) -> Option<(u64, u32)> {
        let count = self.windows.partition_point(|w| w.base <= address);
        let dense = count.checked_sub(1).map(|i| {
            let w = &self.windows[i];
            let shift = 63 - (address - w.base).min(63);
            let starts = w.starts & (u64::MAX >> shift);
            // The low bit in every window is set at construction.
            let start = w.base + u64::from(63 - starts.leading_zeros());
            let index = w.first + starts.count_ones() - 1;
            (start, self.ids[index as usize])
        });
        if self.late.is_empty() {
            return dense;
        }
        dense.max(
            self.late
                .range(..=address)
                .next_back()
                .map(|(&a, &n)| (a, n)),
        )
    }
}

impl<const INDEXED: bool> Pool<INDEXED> {
    pub(super) fn index_pc(&mut self, id: Id, len: u32) {
        let (space, address) = self
            .location(id)
            .expect("published instruction has a location");
        self.code.spaces.entry(space.number()).or_default().push(
            address,
            address + u64::from(len),
            id.number(),
        );
    }

    /// Index an instruction in one coordinate space. A section and an image
    /// have different identities even if both start at address zero.
    pub fn instruction(
        &mut self,
        space: Id,
        address: u64,
        range: std::ops::Range<usize>,
        mnemonic: &str,
        isa: &str,
    ) -> Result<Id> {
        let key = self.check(space)?;
        if range.is_empty() {
            return Err(Error::InvalidRange);
        }
        let end = address
            .checked_add(range.len() as u64)
            .ok_or(Error::InvalidRange)?;
        if let Some(index) = self.code.spaces.get(&key) {
            // The last start before the proposed end suffices for disjoint ranges.
            if address < index.end
                && index.preceding(end - 1).is_some_and(|(a, n)| {
                    a >= address || address - a < u64::from(self.row(n).data[2])
                })
            {
                return Err(Error::InvalidRange);
            }
        }
        let id = self.span_inner(space, range, Kind::Instruction, mnemonic, isa)?;
        self.code
            .spaces
            .entry(key)
            .or_default()
            .push(address, end, id.number);
        if !self
            .code
            .runs
            .last()
            .is_some_and(|run| run.space == key && self.translate(run, id.number) == Some(address))
        {
            self.code.runs.push(Run {
                first: id.number,
                space: key,
                address,
            });
        }
        Ok(id)
    }

    pub fn code_at(&self, space: Id, address: u64) -> Option<Id> {
        let key = self.check(space).ok()?;
        let (start, id) = self.code.spaces.get(&key)?.preceding(address)?;
        (address - start < u64::from(self.row(id).data[2])).then(|| self.local(id))
    }

    fn translate(&self, run: &Run, n: u32) -> Option<u64> {
        let offset = self.row(n).data[1].checked_sub(self.row(run.first).data[1])?;
        run.address.checked_add(u64::from(offset))
    }

    pub fn location(&self, id: Id) -> Option<(Id, u64)> {
        let n = self.check(id).ok()?;
        if self.row(n).kind != Kind::Instruction {
            return None;
        }
        let count = self.code.runs.partition_point(|r| r.first <= n);
        let run = &self.code.runs[count.checked_sub(1)?];
        Some((self.local(run.space), self.translate(run, n)?))
    }

    /// Used address-index payload only. Excludes allocator and container overhead.
    pub fn address_bytes(&self) -> usize {
        self.code.runs.len() * size_of::<Run>()
            + self
                .code
                .spaces
                .values()
                .map(|s| {
                    s.windows.len() * size_of::<Window>()
                        + s.ids.len() * size_of::<u32>()
                        + s.late.len() * (size_of::<u64>() + size_of::<u32>())
                })
                .sum::<usize>()
    }
}
