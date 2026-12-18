use super::*;

#[test]
fn a_whole_file_can_also_be_a_block_in_either_arrival_order() -> Result<()> {
    let head = vec![0x55; BLOCK];
    let tail = b"last block";
    let payload = [head.as_slice(), head.as_slice(), tail.as_slice()].concat();
    let budget = (head.len() + tail.len()) as u64;
    for large_first in [true, false] {
        let mut p = Pool::with_limits(Limits {
            records: 32,
            payload_bytes: budget,
        })?;
        if large_first {
            p.put("large", "bytes", &payload)?;
        }
        let one = p.put("one", "bytes", &head)?;
        let two = p.put("two", "bytes", tail)?;
        let large = p.put("large", "bytes", &payload)?;
        let duplicate = p.put("copy", "bytes", &payload)?;
        assert_ne!(large, duplicate);
        assert_eq!(p.stats().unique_bytes, budget);
        assert_eq!(p.stats().bodies, 3);
        let a = p.bytes(one).unwrap();
        let b = p.bytes(two).unwrap();
        let whole = p.bytes(large).unwrap();
        let chunks: Vec<_> = whole.chunks().collect();
        assert_eq!(chunks.len(), 3);
        assert!(std::ptr::eq(chunks[0], chunks[1]));
        assert!(std::ptr::eq(chunks[0], a.chunks().next().unwrap()));
        assert!(std::ptr::eq(chunks[2], b.chunks().next().unwrap()));
        assert_eq!(p.put("one", "bytes", b"extra"), Err(Error::PayloadLimit));
        assert_eq!(p.head("one"), Some(one));
        assert_eq!(p.bytes(duplicate).unwrap().to_vec(), payload);
    }
    Ok(())
}

#[test]
fn a_rejected_body_cannot_publish_its_first_block() -> Result<()> {
    let mut p = Pool::with_limits(Limits {
        records: 16,
        payload_bytes: BLOCK as u64,
    })?;
    let payload = vec![0x11; BLOCK + 1];
    assert_eq!(
        p.put("stopped", "bytes", &payload),
        Err(Error::PayloadLimit)
    );
    assert_eq!(p.stats().unique_bytes, 0);
    assert_eq!(p.stats().bodies, 0);
    assert!(p.is_empty());
    let ok = p.put("ok", "bytes", &payload[..BLOCK])?;
    assert_eq!(p.bytes(ok).unwrap().len(), BLOCK);
    assert_eq!(p.stats().unique_bytes, BLOCK as u64);
    Ok(())
}

#[test]
fn edits_undo_shared_blocks_and_bit_coordinates() -> Result<()> {
    let mut p = Pool::new()?;
    let mut raw = vec![0x80; BLOCK + 1];
    let a = p.put("a", "bytes", &raw)?;
    assert_eq!(p.put("a", "bytes", &raw)?, a);
    let b = p.put("b", "bytes", &raw)?;
    assert_ne!(a, b);
    let at = p.len();
    raw[BLOCK] = 1;
    let edit = p.put("a", "bytes", &raw)?;
    assert_eq!(p.stats().unique_bytes, BLOCK as u64 + 2);
    let part = p.span(edit, BLOCK - 1..BLOCK + 1, Kind::Data, "tail", "bytes")?;
    let slice = p.bytes(part).unwrap();
    assert_eq!(slice.to_vec(), [0x80, 1]);
    assert_eq!(
        (slice.bit(7), slice.bit(8), slice.bit(16)),
        (Some(true), Some(true), None)
    );
    let child = p.span(part, 1..2, Kind::Data, "last", "byte")?;
    assert_eq!(
        p.bytes(child).unwrap().range(),
        BLOCK as u32..BLOCK as u32 + 1
    );
    assert_eq!(
        p.span(part, 1..3, Kind::Line, "", ""),
        Err(Error::InvalidRange)
    );
    p.remove("a")?;
    assert_eq!(p.stats().files, 1);
    raw[BLOCK] = 0x80;
    let undo = p.put("a", "bytes", &raw)?;
    assert_ne!(undo, a);
    assert_eq!(
        p.get(a).unwrap().range.unwrap().body,
        p.get(undo).unwrap().range.unwrap().body
    );
    assert_eq!(p.stats().bodies, 2);
    let q = Query {
        head: true,
        at: Some(at),
        ..Query::default()
    };
    assert_eq!(p.select(&q).collect::<Vec<_>>(), [b, a]);
    assert_eq!(p.count(&Query::parse("kind=file head").unwrap()), 2);
    drop(p);
    assert_eq!(slice.byte(1), Some(1));
    Ok(())
}

#[test]
fn invalid_updates_leave_no_partial_head_or_bytes() -> Result<()> {
    let mut p = Pool::with_limits(Limits {
        records: 3,
        payload_bytes: 4,
    })?;
    let id = p.put("f", "c", &[1])?;
    assert_eq!(p.put("f", "c", &[2; 9]), Err(Error::PayloadLimit));
    assert_eq!(p.stats().unique_bytes, 1);
    assert_eq!(p.head("f"), Some(id));
    let last = p.put("f", "c", &[2])?;
    assert_eq!(p.remove("f"), Err(Error::Full));
    assert_eq!(p.head("f"), Some(last));
    assert_eq!(p.put("f", "c", &[2])?, last);
    assert_eq!(p.len(), 3);
    let mut other = Pool::new()?;
    let foreign = other.put("f", "c", b"")?;
    assert!(other.bytes(foreign).unwrap().is_empty());
    assert!(p.get(foreign).is_none());
    assert_eq!(
        other.connect(foreign, Relation::Part, id, "", None, Evidence::Observed),
        Err(Error::UnknownId)
    );
    assert_eq!(
        other.connect(
            foreign,
            Relation::Input,
            foreign,
            "",
            None,
            Evidence::Observed
        ),
        Err(Error::InvalidRelation)
    );
    assert_eq!(other.len(), 1);
    Ok(())
}

#[test]
fn both_indexes_point_to_the_same_claims_with_distinct_roles() -> Result<()> {
    let mut p = Pool::new()?;
    let a = p.put("a file", "c", b"1")?;
    let call = p.add(Kind::Action, "add", "operation", None, Evidence::Declared)?;
    for role in ["left", "right"] {
        p.connect(
            a,
            Relation::Input,
            call,
            role,
            Some(call),
            Evidence::Derived,
        )?;
    }
    assert_eq!(
        p.outgoing(a).collect::<Vec<_>>(),
        p.incoming(call).collect::<Vec<_>>()
    );
    let q = Query::parse("rel=input to=#2 from=1 scope=2 evidence=derived").unwrap();
    assert_eq!(
        p.select(&q)
            .map(|i| p.get(i).unwrap().name)
            .collect::<Vec<_>>(),
        ["right", "left"]
    );
    let claim = p.select(&q).next().unwrap();
    let note = p.add(Kind::Data, "correction", "note", None, Evidence::Declared)?;
    p.connect(
        note,
        Relation::Corrects,
        claim,
        "withdraw",
        Some(call),
        Evidence::Declared,
    )?;
    assert_eq!(p.incoming(claim).count(), 1);
    assert_eq!(p.count(&Query::parse("name=\"a file\"").unwrap()), 1);
    assert_eq!(p.count(&Query::parse("name=missing").unwrap()), 0);
    assert_eq!(p.count(&Query::parse("at=0").unwrap()), 0);
    assert!(Query::parse("kind=unknown").is_err());
    assert!(Query::parse("from=NaN").is_err());
    assert!(Query::parse("name=\"x").is_err());
    Ok(())
}

#[test]
fn typed_samples_are_distinct_and_published_in_aligned_pages() -> Result<()> {
    let mut p = Pool::new()?;
    let s = p.series("count", Value::I64(0))?;
    let other = p.series("count", Value::F64(0.0))?;
    assert_eq!(p.push(s, Value::U64(1)), Err(Error::InvalidType));
    for _ in 0..ROWS * 3 {
        p.push(s, Value::I64(-5))?;
    }
    let neg_zero = p.push(other, Value::F64(-0.0))?;
    let Some((_, Value::F64(v))) = p.get(neg_zero).unwrap().sample else {
        panic!()
    };
    assert!(v.is_sign_negative());
    assert_eq!(p.count(&Query::parse("series=1").unwrap()), ROWS * 3);
    assert_eq!(
        p.count(&Query::parse("kind=sample after=10 at=20").unwrap()),
        10
    );
    assert_eq!(p.len(), (ROWS * 3 + 3) as u32);
    let (_, first) = p.get(p.id(3).unwrap()).unwrap().sample.unwrap();
    assert_eq!(first, Value::I64(-5));
    for (i, page) in p.batches().enumerate() {
        assert_eq!(page.first as usize, i * ROWS + 1);
        assert_eq!(page.kinds.as_ptr() as usize % 64, 0);
        assert_eq!(page.nanos.as_ptr() as usize % 64, 0);
        assert_eq!(page.z.as_ptr() as usize % 64, 0);
        assert!(page.nanos.is_sorted());
        assert_eq!(page.kinds.len(), if i == 3 { 3 } else { ROWS });
    }
    Ok(())
}

#[test]
fn indexed_plans_match_an_independent_scan_at_many_watermarks() -> Result<()> {
    let mut p = Pool::new()?;
    let mut x = 312u32;
    for i in 0..1000 {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        let n = format!("x{}", x % 9);
        if i % 13 == 0 {
            p.remove(&n)?;
        } else {
            p.put(&n, "rust", &x.to_le_bytes())?;
        }
    }
    for at in (0..=p.len() + 2).step_by(23) {
        for raw in [
            "kind=file",
            "type=rust",
            "name=x2",
            "kind=link type=revision",
            "from=13",
            "rel=revision to=1",
            "head",
            "head kind=file",
            "x4",
        ] {
            let q = Query {
                at: Some(at),
                after: at / 5,
                ..Query::parse(raw).unwrap()
            };
            let mut seen = std::collections::HashSet::new();
            let expected = (q.after + 1..=at.min(p.len()))
                .rev()
                .filter_map(|n| {
                    let id = p.id(n)?;
                    let r = p.get(id)?;
                    let current = r.link.is_none() && seen.insert(r.name);
                    (q.kind.is_none_or(|k| k == r.kind)
                        && q.name.as_ref().is_none_or(|s| s == r.name)
                        && q.ty.as_ref().is_none_or(|s| s == r.ty)
                        && q.from
                            .is_none_or(|n| r.link.is_some_and(|l| l.from.number == n))
                        && q.to
                            .is_none_or(|n| r.link.is_some_and(|l| l.to.number == n))
                        && q.relation
                            .is_none_or(|rel| r.link.is_some_and(|l| l.relation == rel))
                        && q.contains.as_ref().is_none_or(|s| r.name.contains(s))
                        && (!q.head || current))
                        .then_some(id)
                })
                .collect::<Vec<_>>();
            assert_eq!(p.count(&q), expected.len(), "{raw} at {at}");
            assert_eq!(p.select(&q).collect::<Vec<_>>(), expected, "{raw} at {at}");
        }
    }
    Ok(())
}

#[test]
fn address_bitmap_handles_holes_new_spaces_and_late_starts() -> Result<()> {
    let mut p = Pool::new()?;
    let bytes = [0x89, 0xc8].repeat(1024);
    let image = p.add(
        Kind::Image,
        "main",
        "image",
        Some(&bytes),
        Evidence::Observed,
    )?;
    let other = p.span(image, 128..168, Kind::Section, ".text", "code")?;
    let mut expected = vec![None; bytes.len()];
    let base = 0x1_0000_0020;
    // Missing starts in the first pass are backfilled in reverse order.
    let early = (0..1024).filter(|i| i % 11 != 0);
    let late = (0..1024).rev().filter(|i| i % 11 == 0);
    for i in early.chain(late) {
        let pos = i * 2;
        let pc = base + pos as u64;
        let op = p.instruction(image, pc, pos..pos + 2, "mov", "x86_64")?;
        expected[pos..pos + 2].fill(Some(op));
        assert_eq!(p.location(op), Some((image, pc)));
        if i == 256 {
            let id = p.instruction(other, base, 0..2, "mov", "x86_64")?;
            assert_eq!(p.code_at(other, base + 1), Some(id));
            assert_eq!(p.location(id), Some((other, base)));
            assert!(p.code_at(image, base).is_none());
        }
        if i % 113 == 0 {
            for (n, id) in expected.iter().enumerate() {
                assert_eq!(&p.code_at(image, base + n as u64), id);
            }
        }
    }
    assert_eq!(p.count(&Query::parse("op=mov type=x86_64").unwrap()), 1025);
    assert_eq!(p.code_at(image, base - 1), None);
    assert_eq!(p.code_at(image, base + bytes.len() as u64), None);
    let edge = p.instruction(other, u64::MAX - 2, 2..4, "mov", "x86_64")?;
    assert_eq!(p.code_at(other, u64::MAX - 1), Some(edge));
    assert_eq!(p.location(edge), Some((other, u64::MAX - 2)));
    assert_eq!(p.code_at(other, u64::MAX), None);
    let at = p.len();
    for addr in [
        base - 1,
        base,
        base + 1,
        base + 22,
        base + 2047,
        u64::MAX - 1,
    ] {
        assert_eq!(
            p.instruction(image, addr, 0..2, "mov", "x86_64"),
            Err(Error::InvalidRange)
        );
    }
    assert_eq!(
        p.instruction(image, 0, 3..3, "mov", "x86_64"),
        Err(Error::InvalidRange)
    );
    assert_eq!(
        p.span(image, 0..2, Kind::Instruction, "mov", "x86_64"),
        Err(Error::InvalidKind)
    );
    assert_eq!(p.len(), at);
    assert_eq!(p.location(image), None);
    Ok(())
}

#[test]
fn batch_type_capacity_and_leases_survive_page_boundaries() -> Result<()> {
    let mut p = Pool::with_limits(Limits {
        records: 150_000,
        payload_bytes: 0,
    })?;
    let a = p.series("a", Value::U64(0))?;
    assert_eq!(p.push_batch(a, Samples::U64(&[]))?, None);
    assert_eq!(
        p.push_batch(a, Samples::I64(&[-1])),
        Err(Error::InvalidType)
    );
    assert_eq!(p.len(), 1);
    let values = (0..ROWS * 2)
        .map(|n| ((n as u64) << 33) | n as u64)
        .collect::<Vec<_>>();
    let (start, end) = p.push_batch(a, Samples::U64(&values))?.unwrap();
    assert_eq!(start.number(), 2);
    assert_eq!(end.number(), 1 + values.len() as u32);
    assert_eq!(p.get(start).unwrap().nanos, p.get(end).unwrap().nanos);
    for (i, v) in values.iter().enumerate() {
        assert_eq!(
            p.get(p.id(i as u32 + 2).unwrap()).unwrap().sample,
            Some((a.id(), Value::U64(*v)))
        );
    }
    assert_eq!(p.posting_bytes(), 32);
    let lease = p.sealed().next().unwrap();
    assert_eq!(p.sealed().count(), 2);
    let ptr = lease.batch().y.as_ptr();
    assert_eq!(ptr as usize % 64, 0);
    let b = p.series("b", Value::I64(0))?;
    let floats = p.series("floats", Value::F64(0.))?;
    let nan = f64::from_bits(0x7ff8_0000_0000_abcd);
    let (id, last) = p.push_batch(floats, Samples::F64(&[-0.0, nan]))?.unwrap();
    for (n, x) in [(id, -0.0), (last, nan)] {
        let Some((_, Value::F64(y))) = p.get(n).unwrap().sample else {
            panic!()
        };
        assert_eq!(x.to_bits(), y.to_bits());
    }
    let mut expect = Vec::new();
    // Exercise a sparse tail, a dense container and a second high word.
    for _ in 0..600 {
        p.push_batch(a, Samples::U64(&[9; 65]))?;
        let (first, last) = p.push_batch(b, Samples::I64(&[-1; 85]))?.unwrap();
        expect.extend(first.number()..=last.number());
    }
    let before = p.len();
    assert_eq!(
        p.push_batch(b, Samples::I64(&vec![1; 100_000])),
        Err(Error::Full)
    );
    assert_eq!(p.len(), before);
    for (after, at) in [
        (0, before),
        (4099, 65535),
        (65534, 65537),
        (65536, before),
        (before, 0),
    ] {
        for filter in ["name=b kind=sample", "type=i64 kind=sample", "kind=sample"] {
            let q = Query {
                after,
                at: Some(at),
                ..Query::parse(filter).unwrap()
            };
            let got = p.select(&q).rev().map(Id::number).collect::<Vec<_>>();
            if filter == "kind=sample" {
                assert_eq!(got.len(), p.count(&q));
            } else {
                assert!(
                    got.into_iter()
                        .eq(expect.iter().copied().filter(|&n| n > after && n <= at))
                );
            }
        }
    }
    drop(p);
    assert_eq!(ptr, lease.batch().y.as_ptr());
    assert_eq!(lease.batch().y[ROWS - 1], (ROWS - 2) as u32);
    assert_eq!(lease.batch().z[ROWS - 1], (ROWS - 2) as u32 * 2);
    Ok(())
}

#[test]
fn paging_does_not_move_the_head_cut() -> Result<()> {
    let mut p = Pool::new()?;
    let first = p.put("item 2", "source", b"1")?;
    let q = Query::parse("kind=file head").unwrap();
    let cut = p.len();
    let last = p.put("item 2", "source", b"2")?;
    assert_eq!(p.head_at("item 2", 0), None);
    assert_eq!(p.head_at("item 2", cut), Some(first));
    assert_eq!(p.head_at("item 2", u32::MAX), Some(last));
    assert_eq!(p.select_through(&q, cut).count(), 0);
    let old = Query { at: Some(cut), ..q };
    assert_eq!(p.select_through(&old, cut).collect::<Vec<_>>(), [first]);
    Ok(())
}

#[test]
fn new_contiguous_buffers_are_adopted_and_partial_revisions_keep_only_the_delta() -> Result<()> {
    use std::{borrow::Cow, sync::Arc};
    let mut p = Pool::new()?;
    let mut raw = vec![7u8; BLOCK + 1];
    raw[BLOCK] = 9;
    let old = Arc::new(raw);
    let first = p.put_prepared("first", "test", Prepared::shared(&old)?)?;
    let bytes = p.bytes(first).unwrap();
    assert_eq!(bytes.contiguous().unwrap().as_ptr(), old.as_ptr());
    let tail = bytes.slice(BLOCK - 1..BLOCK + 1).unwrap();
    assert_eq!(
        tail.contiguous().unwrap().as_ptr(),
        old[BLOCK - 1..].as_ptr()
    );
    assert!(matches!(tail.as_slice(), Cow::Borrowed(_)));
    let duplicate = Arc::new((*old).clone());
    let copy = p.put_prepared("second", "test", Prepared::shared(&duplicate)?)?;
    assert_eq!(Arc::strong_count(&duplicate), 1);
    assert_eq!(
        p.bytes(copy).unwrap().contiguous().unwrap().as_ptr(),
        old.as_ptr()
    );
    let mut edit = (*old).clone();
    edit[BLOCK] = 8;
    let changed = Arc::new(edit);
    let now = p.put_prepared("first", "test", Prepared::shared(&changed)?)?;
    assert_eq!(Arc::strong_count(&changed), 1);
    let edited = p.bytes(now).unwrap();
    assert_eq!(edited.chunks().next().unwrap().as_ptr(), old.as_ptr());
    assert!(edited.contiguous().is_none());
    assert_eq!(
        &*edited.slice(BLOCK - 1..BLOCK + 1).unwrap().as_slice(),
        &[7, 8]
    );
    assert_eq!(p.stats().unique_bytes, BLOCK as u64 + 2);
    let small = Arc::new(vec![4; 42]);
    let id = p.put_prepared("small", "test", Prepared::shared(&small)?)?;
    assert_eq!(p.bytes(id).unwrap().as_slice().as_ptr(), small.as_ptr());
    let repeated = Arc::new(vec![6u8; BLOCK * 2]);
    let id = p.put_prepared("repeat", "test", Prepared::shared(&repeated)?)?;
    let body = p.bytes(id).unwrap();
    assert!(body.contiguous().is_none());
    let mut chunks = body.chunks();
    assert_eq!(
        chunks.next().unwrap().as_ptr(),
        chunks.next().unwrap().as_ptr()
    );
    assert_eq!(Arc::strong_count(&repeated), 1);
    Ok(())
}

#[test]
fn source_joins_wait_for_the_first_witness_at_each_cut() -> Result<()> {
    let mut p = Pool::new()?;
    let f = p.put("dinner.c", "c", b"a + b")?;
    let line = p.span(f, 0..5, Kind::Line, "dinner.c:1", "source")?;
    let image = p.add(
        Kind::Image,
        "bin",
        "x86",
        Some(&[0x90; 8]),
        Evidence::Observed,
    )?;
    let mut ops = Vec::new();
    for i in 0..3 {
        ops.push(p.instruction(image, i as u64, i..i + 1, "nop", "x86")?);
    }
    let late_cut = p.len();
    // A type with the same name must never serve as a line.
    let other = p.add(Kind::Type, "dinner.c:1", "basic", None, Evidence::Derived)?;
    p.connect(
        ops[1],
        Relation::Corresponds,
        other,
        "type",
        Some(image),
        Evidence::Derived,
    )?;
    let first = p.connect(
        ops[2],
        Relation::Corresponds,
        line,
        "dwarf",
        Some(image),
        Evidence::Derived,
    )?;
    p.connect(
        ops[0],
        Relation::Corresponds,
        line,
        "dwarf",
        Some(image),
        Evidence::Derived,
    )?;
    p.connect(
        ops[2],
        Relation::Corresponds,
        line,
        "dwarf",
        Some(image),
        Evidence::Derived,
    )?;
    let mut q = Query::parse("op=nop type=x86 source=dinner.c:1").unwrap();
    assert_eq!(p.select(&q).collect::<Vec<_>>(), [ops[2], ops[0]]);
    assert_eq!(
        p.select_at(&q, first.number()).collect::<Vec<_>>(),
        [ops[2]]
    );
    assert_eq!(
        p.arrivals(&q, late_cut, p.len()).collect::<Vec<_>>(),
        [ops[2], ops[0]]
    );
    assert_eq!(p.arrivals(&q, 0, late_cut).count(), 0);
    assert_eq!(
        p.arrivals(&q, first.number(), p.len()).collect::<Vec<_>>(),
        [ops[0]]
    );
    assert_eq!(p.aggregate(&q).bytes, 2);
    q.at = Some(late_cut);
    assert_eq!(p.count(&q), 0);
    assert_eq!(p.arrivals(&q, 0, p.len()).count(), 0);
    q.at = None;
    q.after = ops[0].number();
    assert_eq!(p.count(&q), 1);
    q.name = Some("never seen".into());
    assert_eq!(p.arrivals(&q, 0, p.len()).count(), 0);
    Ok(())
}

#[test]
fn dense_and_scattered_aggregates_match_their_ranges() -> Result<()> {
    let mut p = Pool::new()?;
    let s = p.series("probe", Value::U64(0))?;
    p.push_batch(s, Samples::U64(&vec![u64::MAX; ROWS * 2]))?;
    for i in 0..ROWS + 8 {
        p.put(&format!("name{i}"), "copy", b"abc")?;
    }
    let end = p.len();
    p.put("name4", "c", b"defg")?;
    p.remove("name0")?;
    for text in [
        "",
        "kind=sample name=probe type=u64",
        "type=copy kind=file",
        "kind=file head",
        "kind=file type=u64",
        "series=1",
        "kind=link",
        "kind=file name=name4",
        "type=copy evidence=observed",
    ] {
        for cut in [0, 4, 1030, end, p.len()] {
            let q = Query {
                at: Some(cut),
                after: cut / 4,
                ..Query::parse(text).unwrap()
            };
            let mut expected = Aggregate::default();
            for n in q.after + 1..=cut {
                let r = p.get(p.id(n).unwrap()).unwrap();
                if q.kind.is_none_or(|kind| kind == r.kind)
                    && q.ty.as_ref().is_none_or(|ty| ty == r.ty)
                    && q.name.as_ref().is_none_or(|name| name == r.name)
                    && q.evidence.is_none_or(|e| e == r.evidence)
                    && q.series
                        .is_none_or(|v| r.sample.is_some_and(|(id, _)| id.number() == v))
                    && (!q.head || p.head_at(r.name, cut) == Some(r.id))
                {
                    expected.include(r.nanos, r.range.map_or(0, |r| u64::from(r.len)));
                }
            }
            assert_eq!(p.aggregate(&q), expected, "{text} at {cut}");
            assert_eq!(p.count(&q), expected.rows, "{text} at {cut}");
        }
    }
    Ok(())
}
