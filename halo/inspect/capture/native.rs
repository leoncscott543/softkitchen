//! File-backed bytes only. Image addresses, relocatable section offsets and
//! source coordinates never share an address space.
use super::{Capture, Evidence, Feed, Id, Kind, Relation, Result};
use gimli::{Dwarf, EndianSlice, RunTimeEndian, SectionId};
use iced_x86::{Decoder, DecoderOptions, Mnemonic};
use object::{Architecture, Object, ObjectSection, ObjectSymbol, SectionKind};
use std::{
    collections::HashMap,
    ops::Range,
    path::Path,
    sync::{
        Arc,
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::{Scope, ScopedJoinHandle},
};

const MAX_INSTRUCTIONS: usize = 100_000;

struct Region {
    id: Id,
    file: Range<usize>,
    va: u64,
}

pub(super) fn index(c: &Capture<'_>, id: Id, kind: Kind, bytes: &[u8]) -> Result<()> {
    let Ok(obj) = object::File::parse(bytes) else {
        c.feed.gap("artifact", "unknown-format")?;
        return Ok(());
    };
    index_object(c.feed, Some(c), id, kind, bytes, &obj)
}

/// At most two queued file handles plus the one currently being decoded.
/// The directory observer never sends on a full queue. Its file record
/// remains valid and carries an explicit gap if decoding fell behind.
pub(crate) struct Arrivals(SyncSender<(Id, Arc<Vec<u8>>)>);

impl Arrivals {
    pub(crate) fn start<'s, 'env: 's>(
        feed: &'s Feed,
        scope: &'s Scope<'s, 'env>,
    ) -> (Self, ScopedJoinHandle<'s, std::result::Result<(), String>>) {
        let (sender, receiver) = mpsc::sync_channel::<(Id, Arc<Vec<u8>>)>(2);
        let decoder = scope.spawn(move || {
            feed.produce(|| {
                let mut seen = Objects::default();
                for (id, bytes) in receiver {
                    if feed.stopping() {
                        break;
                    }
                    seen.observe(feed, id, &bytes).map_err(|e| e.to_string())?;
                    feed.flush();
                }
                Ok(())
            })
        });
        (Self(sender), decoder)
    }

    pub(crate) fn offer(
        &self,
        feed: &Feed,
        file: Id,
        bytes: &Arc<Vec<u8>>,
    ) -> std::result::Result<(), String> {
        if object::FileKind::parse(bytes.as_slice()).is_err() {
            return Ok(());
        }
        match self.0.try_send((file, bytes.clone())) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                coverage(feed, file, "native-queue-full").map_err(|e| e.to_string())
            }
            Err(TrySendError::Disconnected(_)) if feed.stopping() => Ok(()),
            Err(TrySendError::Disconnected(_)) => Err("object decoder stopped".into()),
        }
    }
}

/// A newly observed object is its own witness. It has no known compiler or
/// inputs. Never match an external debug path against a coincidental filename.
#[derive(Default)]
struct Objects(HashMap<u32, Id>);

impl Objects {
    fn observe(&mut self, feed: &Feed, file: Id, bytes: &[u8]) -> Result<()> {
        let Ok(obj) = object::File::parse(bytes) else {
            return Ok(());
        };
        let kind = match obj.kind() {
            object::ObjectKind::Relocatable => Kind::Object,
            object::ObjectKind::Dynamic | object::ObjectKind::Executable => Kind::Image,
            _ => return Ok(()),
        };
        let id = {
            let mut p = feed.pool.write().unwrap();
            let Some(span) = p.get(file).and_then(|r| r.range) else {
                return Ok(());
            };
            if let Some(&view) = self.0.get(&span.body) {
                p.connect(
                    view,
                    Relation::Represents,
                    file,
                    "same-bytes",
                    Some(file),
                    Evidence::Derived,
                )?;
                return Ok(());
            }
            let id = p.span(file, 0..bytes.len(), kind, "worktree bytes", "external")?;
            self.0.insert(span.body, id);
            id
        };
        if index_object(feed, None, id, kind, bytes, &obj).is_err() {
            coverage(feed, id, "index-incomplete")?;
        }
        Ok(())
    }
}

fn coverage(feed: &Feed, id: Id, reason: &str) -> Result<()> {
    let mut p = feed.pool.write().unwrap();
    let gap = p.add(
        Kind::Gap,
        "native coverage",
        reason,
        None,
        Evidence::Unknown,
    )?;
    p.connect(
        gap,
        Relation::Part,
        id,
        "coverage",
        Some(id),
        Evidence::Unknown,
    )?;
    Ok(())
}

fn index_object(
    feed: &Feed,
    captured: Option<&Capture<'_>>,
    id: Id,
    kind: Kind,
    bytes: &[u8],
    obj: &object::File<'_>,
) -> Result<()> {
    let limit = if captured.is_some() {
        MAX_INSTRUCTIONS
    } else {
        8192
    };
    let mut text = Vec::new();
    for (i, s) in obj.sections().enumerate() {
        if feed.stopping() {
            return Ok(());
        }
        if i == 4096 {
            coverage(feed, id, "section-limit")?;
            break;
        }
        let Some((offset, len)) = s.file_range() else {
            continue;
        };
        if len == 0 || offset.saturating_add(len) > bytes.len() as u64 {
            continue;
        }
        let file = offset as usize..(offset + len) as usize;
        let code = s.kind() == SectionKind::Text;
        let section = feed.pool.write().unwrap().span(
            id,
            file.clone(),
            Kind::Section,
            s.name().ok().filter(|s| s.len() <= 4096).unwrap_or("?"),
            if code { "code" } else { "data" },
        )?;
        if code {
            text.push(Region {
                id: section,
                file,
                va: s.address(),
            });
        }
    }
    if kind == Kind::Object {
        for (i, symbol) in obj.symbols().enumerate() {
            if feed.stopping() {
                return Ok(());
            }
            if i == limit.min(50_000) {
                coverage(feed, id, "symbol-limit")?;
                break;
            }
            if !symbol.is_definition() {
                continue;
            }
            let Some(index) = symbol.section_index() else {
                continue;
            };
            let s = obj.section_by_index(index)?;
            let Some((off, size)) = s.file_range() else {
                continue;
            };
            let Some(pos) = symbol.address().checked_sub(s.address()) else {
                continue;
            };
            if pos >= size || off.saturating_add(size) > bytes.len() as u64 {
                continue;
            }
            let start = (off + pos) as usize;
            let len = symbol.size().min(size - pos) as usize;
            feed.pool.write().unwrap().span(
                id,
                start..start + len,
                Kind::Symbol,
                symbol
                    .name()
                    .ok()
                    .filter(|s| s.len() <= 4096)
                    .unwrap_or("?"),
                "object",
            )?;
        }
    }
    let bits = match obj.architecture() {
        Architecture::X86_64 => 64,
        Architecture::I386 => 32,
        _ => {
            coverage(feed, id, "unsupported-isa")?;
            return Ok(());
        }
    };
    let mut index = DecoderIndex {
        feed,
        remaining: limit,
        bits,
        opcodes: HashMap::new(),
    };
    let source = captured.filter(|_| kind == Kind::Image);
    if let Some(source) = source {
        // DWARF maps the final linked image. No matching debug record means
        // no source attribution, even for identical symbols in another object.
        let base = obj.relative_address_base();
        let mut spans = locations(obj, source)?;
        spans.sort_unstable_by_key(|s| s.0.start);
        for (va, line) in spans {
            if index.remaining == 0 || feed.stopping() {
                break;
            }
            let Some(section) = text
                .iter()
                .find(|s| s.va <= va.start && va.end - s.va <= s.file.len() as u64)
            else {
                continue;
            };
            let Some(address) = va.start.checked_sub(base) else {
                continue;
            };
            let file = section.file.start + (va.start - section.va) as usize;
            let end = file + (va.end - va.start) as usize;
            let code = Code {
                space: id,
                address,
                file,
                line: Some(line),
            };
            index.decode(code, &bytes[file..end])?;
        }
        if index.remaining == limit {
            coverage(feed, id, "no-project-dwarf")?;
        }
    } else {
        for region in text {
            if index.remaining == 0 || feed.stopping() {
                break;
            }
            let image = kind == Kind::Image;
            let address = if image {
                let Some(start) = region.va.checked_sub(obj.relative_address_base()) else {
                    continue;
                };
                start
            } else {
                0
            };
            let code = Code {
                space: if image { id } else { region.id },
                address,
                file: if image { region.file.start } else { 0 },
                line: None,
            };
            index.decode(code, &bytes[region.file])?;
        }
    }
    if index.remaining == 0 {
        coverage(feed, id, "instruction-limit")?;
    }
    Ok(())
}

struct Code {
    space: Id,
    address: u64,
    file: usize,
    line: Option<Id>,
}

struct DecoderIndex<'a> {
    feed: &'a Feed,
    bits: u32,
    remaining: usize,
    opcodes: HashMap<Mnemonic, String>,
}

impl DecoderIndex<'_> {
    fn decode(&mut self, code: Code, bytes: &[u8]) -> Result<()> {
        let feed = self.feed;
        let bits = self.bits;
        let mut decoder = Decoder::with_ip(bits, bytes, code.address, DecoderOptions::NONE);

        while decoder.can_decode() && self.remaining != 0 {
            if feed.stopping() {
                break;
            }
            let first = decoder.position();
            let insn = decoder.decode();
            if insn.is_invalid() {
                break;
            }
            let name = self
                .opcodes
                .entry(insn.mnemonic())
                .or_insert_with(|| format!("{:?}", insn.mnemonic()).to_ascii_lowercase());
            let mut p = feed.pool.write().unwrap();
            let id = if let Some(existing) = p.code_at(code.space, insn.ip()) {
                if p.location(existing) != Some((code.space, insn.ip())) {
                    break;
                }
                existing
            } else {
                let range = code.file + first..code.file + decoder.position();
                p.instruction(
                    code.space,
                    insn.ip(),
                    range,
                    name,
                    if bits == 64 { "x86_64" } else { "x86" },
                )?
            };
            if let Some(line) = code.line {
                p.connect(
                    id,
                    Relation::Corresponds,
                    line,
                    "dwarf",
                    Some(code.space),
                    Evidence::Derived,
                )?;
            }
            self.remaining -= 1;
            if self.remaining % 64 == 0 {
                p.publish_ready();
            }
        }
        Ok(())
    }
}
fn locations(obj: &object::File<'_>, c: &Capture<'_>) -> Result<Vec<(Range<u64>, Id)>> {
    let endian = if obj.is_little_endian() {
        RunTimeEndian::Little
    } else {
        RunTimeEndian::Big
    };
    let dwarf = Dwarf::load(|section: SectionId| {
        let data = obj
            .section_by_name(section.name())
            .and_then(|s| s.data().ok())
            .unwrap_or_default();
        Ok::<_, gimli::Error>(EndianSlice::new(data, endian))
    })?;
    let mut out = Vec::new();
    let mut units = dwarf.units();
    while let Some(header) = units.next()? {
        let unit = dwarf.unit(header)?;
        let Some(program) = unit.line_program.clone() else {
            continue;
        };
        let mut rows = program.rows();
        let mut start = 0;
        let mut candidates = Vec::new();
        while let Some((header, row)) = rows.next_row()? {
            if c.feed.stopping() {
                return Ok(out);
            }
            let address = row.address();
            if address > start {
                for line in candidates.drain(..) {
                    out.push((start..address, line));
                }
            }
            if row.end_sequence() || address < start {
                candidates.clear();
            }
            start = address;
            if row.end_sequence() {
                continue;
            }
            let (Some(file), Some(line)) = (row.file(header), row.line()) else {
                continue;
            };
            let name = dwarf
                .attr_string(&unit, file.path_name())?
                .to_string_lossy();
            let dir = file
                .directory(header)
                .map(|d| dwarf.attr_string(&unit, d))
                .transpose()?;
            let dir = dir
                .as_ref()
                .map(|s| s.to_string_lossy())
                .unwrap_or_default();
            let path = Path::new(dir.as_ref()).join(name.as_ref());
            if path.is_absolute() {
                continue;
            }
            let path = path
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            let path = path.trim_start_matches("./");
            if let Some(id) = c.line(path, line.get() as usize)? {
                if !candidates.contains(&id) {
                    candidates.push(id);
                }
            }
        }
    }
    Ok(out)
}

#[test]
fn saturated_decoder_keeps_the_original_file_and_records_missing_coverage() {
    use halo_core::{Limits, Query};
    let (feed, mut index) = Feed::pair(Limits::default()).unwrap();
    let (tx, _rx) = mpsc::sync_channel(0);
    let queue = Arrivals(tx);
    let mut raw = vec![0; 64];
    raw[..6].copy_from_slice(b"\x7fELF\x02\x01");
    let file = feed
        .pool
        .write()
        .unwrap()
        .put("opaque", "binary", &raw)
        .unwrap();
    queue.offer(&feed, file, &Arc::new(raw)).unwrap();
    feed.flush();
    index.advance(usize::MAX);
    let p = index.pool();
    assert_eq!(p.head("opaque"), Some(file));
    let gap = p
        .select(&Query::parse("kind=gap type=native-queue-full").unwrap())
        .next()
        .unwrap();
    assert_eq!(
        p.get(p.incoming(file).next().unwrap())
            .unwrap()
            .link
            .unwrap()
            .from,
        gap
    );
    assert_eq!(p.stats().path_gaps, 0);
}
