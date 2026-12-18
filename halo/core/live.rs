//! One producer, one independently advancing index. Only immutable handles
//! and new address translations cross the boundary. No reader owns a lock
//! on the source. The producer never builds the reader's posting lists.
use super::{Index, Kind, Limits, Page, Pool, ROWS, Result, bytes::Body, code::Run};
use smallvec::SmallVec;
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
    mpsc,
};

/// The acquisition side retains the directories needed for revisions,
/// content deduplication and instruction overlap checks.
pub type CapturePool = Pool<false>;

struct Change {
    through: u32,
    pages: SmallVec<[Page; 1]>,
    words: SmallVec<[Arc<str>; 2]>,
    bodies: SmallVec<[Arc<Body>; 1]>,
    heads: SmallVec<[u32; 1]>,
    runs: Vec<Run>,
    used: u64,
    logical: u64,
    files: usize,
    path_gaps: usize,
}

pub(super) struct Port {
    sender: mpsc::Sender<Change>,
    read: Arc<AtomicU32>,
    rows: u32,
    words: usize,
    bodies: usize,
    runs: usize,
    pub heads: SmallVec<[u32; 1]>,
}

/// A stable prefix and its private indexes. Holding a batch, running an
/// aggregate or dropping the reader requires no cooperation from capture.
pub struct Reader {
    receiver: mpsc::Receiver<Change>,
    read: Arc<AtomicU32>,
    pool: Pool,
}

impl Pool {
    pub fn stream(limits: Limits) -> Result<(CapturePool, Reader)> {
        let pool = Self::with_limits(limits)?;
        let mut source = CapturePool::empty(limits, pool.epoch);
        let (sender, receiver) = mpsc::channel();
        let read = Arc::new(AtomicU32::new(0));
        source.port = Some(Port {
            sender,
            read: read.clone(),
            rows: 0,
            words: 0,
            bodies: 0,
            runs: 0,
            heads: SmallVec::new(),
        });
        Ok((
            source,
            Reader {
                receiver,
                read,
                pool,
            },
        ))
    }
}

impl CapturePool {
    /// Path ordinals never move. Capture the length and row watermark together,
    /// then resolve each input separately, even if a later save arrived.
    pub fn path_count(&self) -> usize {
        self.paths.len()
    }

    pub fn file_at(
        &self,
        ordinal: usize,
        through: u32,
    ) -> Option<(Arc<str>, (super::Id, super::Bytes))> {
        let key = *self.paths.get(ordinal)?;
        let versions = self.versions.get(&key)?;
        let end = versions.partition_point(|&n| n <= through);
        let id = self.local(*versions[..end].last()?);
        if self.row(id.number()).kind != Kind::File {
            return None;
        }
        Some((
            self.words.words[key as usize].clone(),
            (id, self.bytes(id)?),
        ))
    }

    /// Publish a consistent prefix after a complete edit. Empty commits
    /// do nothing. The number of nonempty commits is bounded by the row limit.
    pub fn publish(&mut self) {
        let Some(port) = self.port.as_mut() else {
            return;
        };
        if port.rows == self.len {
            return;
        }
        let change = Change {
            through: self.len,
            pages: self.pages[port.rows as usize / ROWS..]
                .iter()
                .map(Page::lease)
                .collect(),
            words: self.words.words[port.words..].iter().cloned().collect(),
            bodies: self.arena.bodies[port.bodies..].iter().cloned().collect(),
            heads: std::mem::take(&mut port.heads),
            runs: self.code.runs[port.runs..].to_vec(),
            used: self.arena.used,
            logical: self.logical,
            files: self.files,
            path_gaps: self.path_gaps,
        };
        port.rows = self.len;
        port.words = self.words.words.len();
        port.bodies = self.arena.bodies.len();
        port.runs = self.code.runs.len();
        if port.sender.send(change).is_err() {
            self.port = None;
        }
    }

    /// Coalesce a busy stream while the reader is elsewhere. Call publish
    /// explicitly on a quiet interval or before returning from the producer.
    pub fn publish_ready(&mut self) {
        if self
            .port
            .as_ref()
            .is_some_and(|p| self.len - p.rows >= 256 || p.rows == p.read.load(Ordering::Relaxed))
        {
            self.publish();
        }
    }
}

impl Reader {
    pub fn pool(&self) -> &Pool {
        &self.pool
    }

    /// Apply a bounded number of commits before servicing input again.
    pub fn advance(&mut self, max_commits: usize) -> usize {
        let mut n = 0;
        for change in self.receiver.try_iter().take(max_commits) {
            let p = &mut self.pool;
            p.pages.truncate(p.len as usize / ROWS);
            p.pages.extend(change.pages);
            for s in change.words {
                p.words.keys.insert(s.clone(), p.words.words.len() as u32);
                p.words.words.push(s);
                p.words.names.push(Index::default());
                p.words.types.push(Index::default());
            }
            p.arena.bodies.extend(change.bodies);
            p.arena.used = change.used;
            p.logical = change.logical;
            p.files = change.files;
            p.path_gaps = change.path_gaps;
            p.code.runs.extend(change.runs);
            let start = p.len + 1;
            p.len = change.through;
            let mut zero = start - 1;
            while zero < p.len {
                let id = zero + 1;
                let r = p.row(id);
                if r.kind == Kind::Sample {
                    // The series ID fixes the name and type. Read only two
                    // columns while locating the end of a homogeneous run.
                    let i = zero as usize % ROWS;
                    let b = p.pages[zero as usize / ROWS].batch(id - i as u32);
                    let extra = b.kinds[i + 1..]
                        .iter()
                        .zip(&b.x[i + 1..])
                        .take_while(|&(&kind, &series)| kind == Kind::Sample && series == r.data[0])
                        .count();
                    zero = id + extra as u32;
                    p.index_samples(r.name, r.ty, id, zero);
                } else {
                    p.index(id, r);
                    if r.kind == Kind::Instruction {
                        p.index_pc(p.local(id), r.data[2]);
                    }
                    zero = id;
                }
            }
            for id in change.heads {
                p.remember_version(p.row(id).name, id);
            }
            n += 1;
        }
        if n != 0 {
            self.read.store(self.pool.len, Ordering::Relaxed);
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Evidence, Query, Samples, Value};

    #[test]
    fn a_held_prefix_never_holds_the_writer() -> Result<()> {
        let (mut writer, mut reader) = Pool::stream(Limits::default())?;
        let first = writer.put("dinner.c", "c", b"2")?;
        let s = writer.series("pressure", Value::U64(0))?;
        writer.publish();
        assert_eq!(reader.advance(1), 1);
        let held = reader.pool().batches().next().unwrap();
        let addr = held.x.as_ptr();
        assert_eq!(addr, writer.batches().next().unwrap().x.as_ptr());
        let bytes = reader.pool().bytes(first).unwrap();
        assert_eq!(
            bytes.chunks().next().unwrap().as_ptr(),
            writer
                .bytes(first)
                .unwrap()
                .chunks()
                .next()
                .unwrap()
                .as_ptr()
        );
        let n = if cfg!(miri) { 16 } else { ROWS * 32 };
        let join = std::thread::spawn(move || -> Result<_> {
            let next = writer.put("dinner.c", "c", b"10")?;
            let at = writer.file_at(0, first.number()).unwrap();
            assert_eq!(at.1.0, first);
            writer.publish();
            for _ in 0..n / 16 {
                writer.push_batch(s, Samples::U64(&[42; 16]))?;
                writer.publish_ready();
            }
            writer.publish();
            Ok((next, writer.len()))
        });
        assert_eq!(held.kinds, &[Kind::File, Kind::Series]);
        let (next, len) = join.join().unwrap()?;
        assert_eq!(held.x, &[1, 0]);
        assert_eq!(reader.pool().head("dinner.c"), Some(first));
        assert_eq!(reader.advance(1), 1);
        assert_eq!(reader.pool().head("dinner.c"), Some(next));
        assert_eq!(reader.pool().len(), 4);
        reader.advance(usize::MAX);
        assert_eq!(reader.pool().batches().next().unwrap().x.as_ptr(), addr);
        assert_eq!(reader.pool().len(), len);
        assert_eq!(
            reader.pool().count(&Query::parse("kind=sample").unwrap()),
            n
        );
        assert_eq!(reader.pool().incoming(first).count(), 1);
        assert_eq!(bytes.byte(0), Some(b'2'));
        Ok(())
    }

    #[test]
    fn handoff_keeps_code_runs_and_distinguishes_path_gaps() -> Result<()> {
        let (mut writer, mut index) = Pool::stream(Limits::default())?;
        let gap = writer.missing("file", "late")?;
        writer.add(Kind::Gap, "file", "decoder", None, Evidence::Unknown)?;
        let image = writer.add(
            Kind::Image,
            "fixture",
            "x86",
            Some(&[0x90; 12]),
            Evidence::Observed,
        )?;
        for n in [0, 4, 2, 6, 10] {
            let id = writer.instruction(image, 100 + n as u64, n..n + 2, "op", "x86")?;
            writer.publish();
            index.advance(1);
            assert_eq!(index.pool().location(id), writer.location(id));
            assert_eq!(index.pool().code_at(image, 101 + n as u64), Some(id));
        }
        assert_eq!(index.pool().head("file"), Some(gap));
        let view = index.pool().view();
        assert_eq!(
            view.query(crate::Select::State)?
                .map(|r| r.id)
                .collect::<Vec<_>>(),
            [gap]
        );
        assert_eq!(
            index
                .pool()
                .select(&Query::parse("head").unwrap())
                .collect::<Vec<_>>(),
            [gap]
        );
        drop(index);
        writer.put("file", "c", b"saved")?;
        writer.publish();
        assert_eq!(writer.stats().files, 1);
        Ok(())
    }
}
