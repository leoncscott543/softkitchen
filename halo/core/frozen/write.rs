//! Stream the immutable prefix directly to its destination. Temporary
//! storage grows with directories, never with the source payload bytes.
use super::{FrozenStats, Kind, MAGIC, Pool, ROWS, codec};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::{self, Write},
};

struct Sink<W> {
    out: W,
    hash: Sha256,
    pos: u64,
}

impl<W: Write> Write for Sink<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.out.write(buf)?;
        self.hash.update(&buf[..n]);
        self.pos += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

impl<W: Write> Sink<W> {
    fn word(&mut self, v: u32) -> io::Result<()> {
        self.write_all(&v.to_le_bytes())
    }
    fn offset(&mut self, v: u64) -> io::Result<()> {
        self.write_all(&v.to_le_bytes())
    }
    fn offsets(&mut self, values: &[u64]) -> io::Result<u64> {
        let start = self.pos;
        for &v in values {
            self.offset(v)?;
        }
        self.offset(start)?;
        Ok(start)
    }
}

impl Pool {
    /// Write a checked, little-endian image of the current reader.
    pub fn freeze(&self, out: impl Write) -> io::Result<FrozenStats> {
        self.freeze_at(self.len(), out)
    }

    /// A held export must never include a word, block or witness from the
    /// future, even if it would be invisible to a normal filtered query.
    pub fn freeze_at(&self, at: u32, out: impl Write) -> io::Result<FrozenStats> {
        let count = at.min(self.len());
        let (words, bodies) = self.visible(count);
        let mut w = Sink {
            out,
            hash: Sha256::new(),
            pos: 0,
        };
        w.write_all(MAGIC)?;
        w.offset(self.epoch())?;
        w.word(count)?;
        w.word(words as u32)?;
        w.word(bodies as u32)?;

        // The arena has already proven content equality. Physical identity
        // now suffices and no new hash of an individual block is needed.
        let mut blocks = HashMap::new();
        for id in 1..=bodies as u32 {
            let body = self.arena.whole(id);
            for b in body.chunks() {
                if let std::collections::hash_map::Entry::Vacant(entry) =
                    blocks.entry((b.as_ptr(), b.len()))
                {
                    entry.insert(w.pos);
                    w.write_all(b)?;
                }
            }
        }
        let payload = w.pos - super::HEADER as u64;
        let mut index = Vec::with_capacity(bodies);
        for id in 1..=bodies as u32 {
            let body = self.arena.whole(id);
            index.push(w.pos);
            w.word(body.len() as u32)?;
            for b in body.chunks() {
                w.offset(blocks[&(b.as_ptr(), b.len())])?;
            }
        }
        drop(blocks);
        let body_dir = w.offsets(&index)?;
        index.clear();
        for word in &self.words.words[..words] {
            index.push(w.pos);
            w.write_all(word.as_bytes())?;
        }
        let word_dir = w.offsets(&index)?;
        index.clear();
        let mut sorted: Vec<_> = (0..words as u32).collect();
        sorted.sort_unstable_by_key(|&key| &self.words.words[key as usize]);
        for key in sorted {
            w.word(key)?;
        }

        let runs = w.pos;
        for run in self.code.runs.iter().take_while(|r| r.first <= count) {
            w.word(run.first)?;
            w.word(run.space)?;
            w.offset(run.address)?;
        }
        let sources = w.pos;
        let mut lines: Vec<_> = self.by_line.keys().copied().collect();
        lines.sort_unstable();
        for line in lines {
            for &origin in &self.by_line[&line] {
                if origin > count {
                    break;
                }
                if let Some(witness) = self.witness(origin, line).filter(|&n| n <= count) {
                    w.word(line)?;
                    w.word(origin)?;
                    w.word(witness)?;
                }
            }
        }

        let pages = w.pos;
        for batch in self.batches().take((count as usize).div_ceil(ROWS)) {
            index.push(w.pos);
            let rows = (count - batch.first + 1).min(ROWS as u32) as usize;
            for field in codec::FIELDS {
                codec::encode(&mut w, rows, |i| batch.value(field, i))?;
            }
            // 0 is not a path, 1 is the last version, otherwise the next
            // version's ID. No search or mutable head table on replay.
            codec::encode(&mut w, rows, |i| {
                if !matches!(
                    batch.kinds[i],
                    Kind::File | Kind::Directory | Kind::Removed | Kind::Gap
                ) {
                    return 0;
                }
                let Some(ids) = self.versions.get(&batch.names[i]) else {
                    return 0;
                };
                let Ok(n) = ids.binary_search(&(batch.first + i as u32)) else {
                    return 0;
                };
                u64::from(
                    ids.get(n + 1)
                        .copied()
                        .filter(|&next| next <= count)
                        .unwrap_or(1),
                )
            })?;
        }
        let page_dir = w.offsets(&index)?;
        for offset in [body_dir, word_dir, runs, sources, pages, page_dir] {
            w.offset(offset)?;
        }
        w.out.write_all(&w.hash.finalize())?;
        w.out.flush()?;
        Ok(FrozenStats {
            rows: count,
            encoded_bytes: w.pos + 32,
            column_bytes: page_dir - pages,
            payload_bytes: payload,
        })
    }

    fn visible(&self, count: u32) -> (usize, usize) {
        if count == self.len() {
            return (self.words.words.len(), self.arena.len());
        }
        let mut words = 0;
        let mut bodies = 0;
        for n in 1..=count {
            let r = self.row(n);
            words = words.max(r.name.max(r.ty) as usize + 1);
            if !matches!(r.kind, Kind::Sample | Kind::Link) {
                bodies = bodies.max(r.data[0] as usize);
            }
        }
        (words, bodies)
    }
}
