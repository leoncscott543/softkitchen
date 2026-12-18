//! One private, append-only log from scripts/trace_python.py. The trace reports
//! pre-dispatch CPython events. It cannot establish native execution or timing.
use super::{Feed, source::Lines};
use halo_core::{
    Evidence::{Declared, Derived, Observed, Unknown},
    Id, Kind, Pool,
    Relation::{self, Corresponds, Input, Output, Part, Precedes},
};
use smallvec::SmallVec;
use std::{
    collections::HashMap,
    fmt::Write,
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

pub(super) struct Events {
    file: Option<BufReader<File>>,
    trace: Trace,
}

impl Events {
    pub(super) fn open(path: &Path) -> Result<Self, String> {
        if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err("Choose a regular CPython event log for --events".into());
        }
        let file = File::open(path).map_err(|e| format!("Cannot open event log: {e}"))?;
        Ok(Self {
            file: Some(BufReader::with_capacity(4096, file)),
            trace: Trace::default(),
        })
    }

    // A complete header can order entries the watcher independently finds.
    // Never open this name. Peeking does not bind the trace or consume bytes.
    pub(super) fn source_hint(&mut self) -> Option<PathBuf> {
        let bytes = self.file.as_mut()?.fill_buf().ok()?;
        let end = bytes.iter().take(512).position(|&b| b == b'\n')?;
        let line = std::str::from_utf8(&bytes[..end]).ok()?;
        let mut fields = line.split('\t');
        let ("CPY1", _, name) = (fields.next()?, fields.next()?, fields.next()?) else {
            return None;
        };
        (!matches!(name, "" | "." | "..") && !name.contains(['/', '\\']))
            .then(|| PathBuf::from(name))
    }

    pub(super) fn poll(&mut self, feed: &Feed, finished: bool) -> Result<(), String> {
        // All file I/O happens outside the pool lock, including at live EOF.
        let Some(file) = &mut self.file else {
            return Ok(());
        };
        loop {
            let buf = file
                .fill_buf()
                .map_err(|e| format!("Cannot read event log: {e}"))?;
            let n = buf.len();
            let consumed = self.trace.read as u64;
            if n == 0 {
                if !finished && file.get_ref().metadata().is_ok_and(|m| m.len() >= consumed) {
                    break;
                }
                self.trace
                    .ingest(&mut feed.pool.write().unwrap(), &[])
                    .map_err(|e| e.to_string())?;
            } else {
                self.trace
                    .ingest(&mut feed.pool.write().unwrap(), buf)
                    .map_err(|e| e.to_string())?;
                file.consume(n);
            }
            feed.flush();
            if self.trace.stopped {
                self.file = None;
                self.trace.source = None;
                break;
            }
            if !finished {
                break;
            }
        }
        Ok(())
    }
}

struct Source {
    file: Id,
    lines: Lines,
    spans: HashMap<usize, Id>,
}

impl Source {
    fn bind<const INDEXED: bool>(
        p: &Pool<INDEXED>,
        path: &str,
        digest: &str,
        cut: u32,
    ) -> Option<Self> {
        let file = p.head_at(path, cut)?;
        let b = p.bytes(file)?;
        let mut hash = String::with_capacity(64);
        for byte in b.body_hash() {
            write!(hash, "{byte:02x}").unwrap();
        }
        // Python counts bare CR as a newline. Halo indexes LF and CRLF.
        if b.len() > 1 << 20
            || !hash.eq_ignore_ascii_case(digest)
            || b.chunks()
                .flatten()
                .enumerate()
                .any(|(i, &v)| v == b'\r' && b.byte(i + 1) != Some(b'\n'))
        {
            return None;
        }
        Some(Self {
            file,
            lines: Lines::new(b),
            spans: HashMap::new(),
        })
    }

    fn line<const INDEXED: bool>(
        &mut self,
        p: &mut Pool<INDEXED>,
        n: usize,
    ) -> halo_core::Result<Option<Id>> {
        if let Some(&id) = self.spans.get(&n) {
            return Ok(Some(id));
        }
        let Some(range) = n.checked_sub(1).and_then(|i| self.lines.range(i)) else {
            return Ok(None);
        };
        let name = format!("{}:{n}", p.get(self.file).unwrap().name);
        let id = p.span(self.file, range, Kind::Line, &name, "source")?;
        self.spans.insert(n, id);
        Ok(Some(id))
    }
}

struct Step<'a> {
    line: usize,
    name: String,
    bytes: [u8; 2],
    value: Option<(Relation, &'a str, i64)>,
}

fn step<'a>(fields: &[&'a str], next: u32) -> Option<Step<'a>> {
    let [seq, line, offset, op, pair, function, rest @ ..] = fields else {
        return None;
    };
    let line = line.parse().ok()?;
    let offset = offset.parse::<u32>().ok()?;
    if seq.parse::<u32>().ok()? != next
        || offset % 2 != 0
        || pair.len() != 4
        || !pair.bytes().all(|b| b.is_ascii_hexdigit())
        || op.is_empty()
        || function.is_empty()
        || !op
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b == b'_' || b.is_ascii_digit())
    {
        return None;
    }
    let value = match rest {
        [] => None,
        [dir, name, raw] if !name.is_empty() => {
            let relation = match (*dir, *op, *name) {
                ("in", "LOAD_NAME", _) if *function == "<module>" => Input,
                ("out", "STORE_NAME", _) if *function == "<module>" => Output,
                ("in", "LOAD_CONST" | "LOAD_SMALL_INT", "constant")
                | ("in", "LOAD_FAST" | "LOAD_FAST_BORROW", _) => Input,
                ("out", "STORE_FAST", _) | ("out", "RETURN_VALUE" | "RETURN_CONST", "return") => {
                    Output
                }
                _ => return None,
            };
            Some((relation, *name, raw.parse().ok()?))
        }
        _ => return None,
    };
    Some(Step {
        line,
        name: format!("{next:05} {op} {function}+{offset} L{line}"),
        bytes: u16::from_str_radix(pair, 16).ok()?.to_be_bytes(),
        value,
    })
}

#[derive(Default)]
struct Trace {
    read: usize,
    partial: Vec<u8>,
    cut: u32,
    run: Option<Id>,
    source: Option<Source>,
    previous: Option<Id>,
    steps: u32,
    stopped: bool,
}

impl Trace {
    fn gap<const INDEXED: bool>(
        &self,
        p: &mut Pool<INDEXED>,
        reason: &str,
    ) -> halo_core::Result<()> {
        let id = p.add(Kind::Gap, reason, "events", None, Unknown)?;
        if let Some(run) = self.run {
            p.connect(id, Part, run, "coverage", Some(run), Unknown)?;
        }
        Ok(())
    }

    fn stop<const INDEXED: bool>(
        &mut self,
        p: &mut Pool<INDEXED>,
        reason: &str,
    ) -> halo_core::Result<()> {
        self.stopped = true;
        self.gap(p, reason)
    }

    // The first byte fixes the lookup boundary, even across a split header.
    // An empty batch means the caller has confirmed a final or truncated EOF.
    fn ingest<const INDEXED: bool>(
        &mut self,
        p: &mut Pool<INDEXED>,
        input: &[u8],
    ) -> halo_core::Result<()> {
        if self.read == 0 {
            self.cut = p.len();
        }
        if input.is_empty() {
            return self.stop(p, "truncated CPython trace");
        }
        for part in input.split_inclusive(|&byte| byte == b'\n') {
            self.read += part.len();
            if self.read > 2 << 20 || self.partial.len() + part.len() > 512 {
                return self.stop(p, "CPython trace limit");
            }
            self.partial.extend_from_slice(part);
            if part.ends_with(b"\n") {
                let mut line = std::mem::take(&mut self.partial);
                line.pop();
                match self.row(p, &line) {
                    Err(halo_core::Error::PayloadLimit) => {
                        return self.stop(p, "CPython payload limit");
                    }
                    result => result?,
                }
                line.clear();
                self.partial = line;
                if self.stopped {
                    break;
                }
            }
        }
        Ok(())
    }

    fn row<const INDEXED: bool>(
        &mut self,
        p: &mut Pool<INDEXED>,
        raw: &[u8],
    ) -> halo_core::Result<()> {
        const BAD: &str = "malformed CPython trace";
        let Ok(text) = std::str::from_utf8(raw) else {
            return self.stop(p, BAD);
        };
        if text.chars().any(|c| c.is_control() && c != '\t') {
            return self.stop(p, BAD);
        }
        // Nine columns at most. Keep a tenth to reject trailing input.
        let fields: SmallVec<[&str; 10]> = text.split('\t').take(10).collect();
        let Some(run) = self.run else {
            let ["CPY1", version, path, hash] = fields.as_slice() else {
                return self.stop(p, BAD);
            };
            if !version.starts_with("3.")
                || matches!(*path, "" | "." | "..")
                || path.contains(['/', '\\'])
                || hash.len() != 64
                || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return self.stop(p, BAD);
            }
            let name = format!("CPython {version} {path}");
            let id = p.add(Kind::Operation, &name, "run", Some(raw), Declared)?;
            self.run = Some(id);
            self.source = Source::bind(p, path, hash, self.cut);
            if let Some(src) = &self.source {
                p.connect(src.file, Input, id, "source-sha256", Some(id), Derived)?;
            } else {
                self.gap(p, "CPython source absent, digest differs or bare CR")?;
            }
            return Ok(());
        };
        if let ["end", count, status] = fields.as_slice() {
            if count.parse::<u32>().ok() != Some(self.steps) {
                return self.stop(p, BAD);
            }
            self.stopped = true;
            return match *status {
                "ok" if self.steps > 0 => {
                    let name = format!("CPython trace complete, {count} events");
                    let end = p.add(Kind::Data, &name, "trace-end", Some(raw), Declared)?;
                    p.connect(end, Part, run, "status", Some(run), Declared)?;
                    Ok(())
                }
                "limit" => self.gap(p, "CPython trace limit"),
                "interrupted" => self.gap(p, "CPython trace interrupted"),
                _ => self.gap(p, BAD),
            };
        }
        if self.steps >= 16_384 {
            return self.stop(p, "CPython trace limit");
        }
        let Some(op) = step(&fields, self.steps + 1) else {
            return self.stop(p, BAD);
        };
        self.steps += 1;
        let bytes = Some(op.bytes.as_slice());
        let id = p.add(Kind::Operation, &op.name, "execution", bytes, Observed)?;
        let scope = Some(run);
        p.connect(id, Part, run, "opcode", scope, Observed)?;
        if let Some(previous) = self.previous.replace(id) {
            p.connect(previous, Precedes, id, "trace-order", scope, Observed)?;
        }
        if let Some(src) = &mut self.source {
            if let Some(line) = src.line(p, op.line)? {
                p.connect(id, Corresponds, line, "cpython", scope, Derived)?;
            } else {
                self.gap(p, &format!("{} has no source line", op.name))?;
            }
        }
        if let Some((rel, key, n)) = op.value {
            // The integer is reported. Its little-endian encoding is our choice.
            let name = format!("{key} = {n}");
            let value = p.add(Kind::Data, &name, "i64le", Some(&n.to_le_bytes()), Derived)?;
            let (from, to) = if rel == Input {
                (value, id)
            } else {
                (id, value)
            };
            p.connect(from, rel, to, key, scope, Observed)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::source;
    use super::*;
    use halo_core::Query;

    const RAW: &[u8] = b"def f(x):\r\n    return x";
    const HEADER: &[u8] = b"CPY1\t3.11.9\tmain.py\t870998ee0f9f2938fcede5fa6a6660ac3e7985e9070fbe36dccbd38338f20094\n";
    const LOAD: &[u8] = b"1\t2\t2\tLOAD_FAST\t7c00\tf\tin\tx\t-7\n";
    const RETURN: &[u8] = b"2\t2\t4\tRETURN_VALUE\t5300\tf\tout\treturn\t-7\nend\t2\tok\n";

    fn query(p: &Pool, q: &str) -> Vec<Id> {
        p.select(&Query::parse(q).unwrap()).rev().collect()
    }

    #[test]
    fn split_trace_keeps_its_exact_input_through_edit_and_undo() {
        let mut p = Pool::new().unwrap();
        let file = p.put("main.py", "utf8", RAW).unwrap();
        p.put("copy.py", "utf8", RAW).unwrap();
        let mut t = Trace::default();
        t.ingest(&mut p, &HEADER[..4]).unwrap();
        p.put("main.py", "utf8", b"pass").unwrap();
        t.ingest(&mut p, &HEADER[4..]).unwrap();
        let undo = p.put("main.py", "utf8", RAW).unwrap();
        t.ingest(&mut p, &LOAD[..LOAD.len() - 1]).unwrap();
        assert!(query(&p, "type=execution").is_empty());
        t.ingest(&mut p, b"\n").unwrap();
        let cut = p.len();
        for byte in RETURN.chunks(1) {
            t.ingest(&mut p, byte).unwrap();
        }
        let ops = query(&p, "type=execution");
        assert_eq!(ops.len(), 2);
        assert_eq!(p.bytes(ops[0]).unwrap().to_vec(), [0x7c, 0]);
        let line = query(&p, "kind=line")[0];
        assert_eq!(p.bytes(line).unwrap().to_vec(), b"    return x");
        assert_eq!(source::origin(&p, ops[1], p.len()), Some((file, line)));
        assert!(source::witnesses(&p, undo, 1, 11..RAW.len(), p.len()).is_empty());
        let prior = source::witnesses(&p, file, 1, 11..RAW.len(), cut);
        assert_eq!(prior.len(), 1);
        assert_eq!(prior[0].target, ops[0]);
        let claim = prior[0].claim.unwrap();
        assert!(p.outgoing(ops[0]).any(|id| id == claim));
        assert_eq!(p.get(claim).unwrap().link.unwrap().scope, t.run);
        let order = p.get(query(&p, "rel=precedes")[0]).unwrap().link.unwrap();
        assert_eq!((order.from, order.to), (ops[0], ops[1]));
        let values = query(&p, "type=i64le");
        assert_eq!(values.len(), 2);
        assert_eq!(p.bytes(values[0]).unwrap().to_vec(), (-7i64).to_le_bytes());
        assert_eq!(p.get(values[0]).unwrap().evidence, Derived);
        assert_eq!(query(&p, "rel=input name=x").len(), 1);
        assert_eq!(query(&p, "rel=output name=return").len(), 1);
        assert_eq!(query(&p, "type=trace-end").len(), 1);
        assert!(query(&p, "kind=gap").is_empty());
    }

    #[test]
    fn missing_input_never_rebinds_to_a_later_match() {
        let mut p = Pool::new().unwrap();
        p.put("main.py", "utf8", b"different").unwrap();
        p.put("copy.py", "utf8", RAW).unwrap();
        let mut t = Trace::default();
        t.ingest(&mut p, HEADER).unwrap();
        p.put("main.py", "utf8", RAW).unwrap();
        t.ingest(&mut p, LOAD).unwrap();
        t.ingest(&mut p, RETURN).unwrap();
        assert_eq!(query(&p, "type=execution").len(), 2);
        assert!(query(&p, "rel=corresponds").is_empty());
        assert_eq!(query(&p, "kind=gap type=events").len(), 1);
    }

    #[test]
    fn borrowed_locals_and_small_constants_keep_their_distinct_input_roles() {
        for (op, name, pair) in [
            ("LOAD_FAST_BORROW", "x", "5600"),
            ("LOAD_SMALL_INT", "constant", "5e01"),
        ] {
            let mut row = ["1", "5", "4", op, pair, "f", "in", name, "1"];
            assert_eq!(step(&row, 1).unwrap().value, Some((Input, name, 1)));
            row[6] = "out";
            assert!(step(&row, 1).is_none());
        }
    }

    #[test]
    fn name_values_belong_only_to_the_script_module() {
        for (op, dir, relation) in [("LOAD_NAME", "in", Input), ("STORE_NAME", "out", Output)] {
            let mut row = ["1", "1", "2", op, "6500", "<module>", dir, "x", "42"];
            assert_eq!(step(&row, 1).unwrap().value, Some((relation, "x", 42)));
            row[5] = "OtherNamespace";
            assert!(step(&row, 1).is_none());
        }
    }

    #[test]
    fn ambiguous_line_endings_and_payload_pressure_preserve_the_file() {
        let mut p = Pool::with_limits(halo_core::Limits {
            records: 16,
            payload_bytes: 3,
        })
        .unwrap();
        let file = p.put("main.py", "utf8", b"x\ry").unwrap();
        let digest = "029adb4e81fda56ca4173173940e5c2015e946d72ea36dc52a16db3cc3b1c810";
        assert!(Source::bind(&p, "main.py", digest, p.len()).is_none());
        let mut t = Trace::default();
        t.ingest(&mut p, HEADER).unwrap();
        assert!(t.stopped);
        assert_eq!(query(&p, "kind=gap type=events").len(), 1);
        assert_eq!(p.head("main.py"), Some(file));
        assert_eq!(p.bytes(file).unwrap().to_vec(), b"x\ry");
    }

    #[test]
    fn broken_input_leaves_a_gap_and_the_valid_prefix() {
        for bad in [
            b"" as &[u8],
            b"\xff\n",
            b"end\t2\tok\n",
            b"end\t1\tlimit\n",
            b"end\t1\tinterrupted\n",
            LOAD,
            &[b'x'; 513],
            b"2\t1\t2\tCALL\tFFFF\tf\tin\tx\t1\n",
        ] {
            let mut p = Pool::new().unwrap();
            p.put("main.py", "utf8", RAW).unwrap();
            let mut t = Trace::default();
            for part in [HEADER, LOAD, bad] {
                t.ingest(&mut p, part).unwrap();
            }
            assert!(t.stopped);
            assert_eq!(query(&p, "kind=gap type=events").len(), 1);
            assert_eq!(query(&p, "type=execution").len(), 1);
            assert!(query(&p, "type=trace-end").is_empty());
        }
    }
}
