use super::*;
use crate::{Query, Samples, Value};

#[test]
fn live_and_borrowed_scans_agree_at_every_kind_of_boundary() -> crate::Result<()> {
    let mut p = Pool::new()?;
    let file = p.put("main.c", "c", b"return 2;")?;
    p.put("copy.c", "c", b"return 2;")?;
    let line = p.span(file, 0..9, Kind::Line, "main.c:1", "source")?;
    let mut image = vec![0x90; BLOCK + 13];
    image[BLOCK] = 0xc3;
    let space = p.add(
        Kind::Image,
        "demo",
        "image",
        Some(&image),
        Evidence::Observed,
    )?;
    let mut ids = Vec::new();
    for i in [0, 2, 6, 4, BLOCK - 1] {
        ids.push(p.instruction(space, i as u64 + 10, i..i + 2, "nop", "x86_64")?);
    }
    let edge = p.connect(
        ids[4],
        Relation::Corresponds,
        line,
        "dwarf",
        Some(space),
        Evidence::Derived,
    )?;
    p.connect(
        ids[0],
        Relation::Corresponds,
        line,
        "dwarf",
        Some(space),
        Evidence::Derived,
    )?;
    p.missing("other", "locked")?;
    p.add(Kind::Gap, "other", "unsupported", None, Evidence::Unknown)?;
    let s = p.series("seq", Value::U64(0))?;
    let values: Vec<_> = (0..ROWS * 3)
        .map(|i| (i as u64).wrapping_mul(6364136223846793005))
        .collect();
    p.push_batch(s, Samples::U64(&values))?;
    let end = p.len();
    p.put("main.c", "c", b"return 3;")?;
    p.remove("copy.c")?;
    p.put("other", "txt", b"return 3;")?;
    let mut buf = vec![];
    let stats = p.freeze(&mut buf).unwrap();
    assert_eq!(stats.payload_bytes, p.stats().unique_bytes);
    assert!(stats.column_bytes < (ROWS * 31 * 2) as u64);
    let image = Frozen::open(&buf).unwrap();
    assert_eq!(image.stats(), stats);
    assert_eq!(image.epoch(), p.epoch());
    assert_eq!(image.len(), p.len());
    for n in 1..=p.len() {
        let id = p.id(n).unwrap();
        let a = p.get(id).unwrap();
        let b = image.get(id).unwrap();
        assert_eq!(
            (
                a.id, a.name, a.ty, a.evidence, a.nanos, a.kind, a.link, a.sample
            ),
            (
                b.id, b.name, b.ty, b.evidence, b.nanos, b.kind, b.link, b.sample
            )
        );
        assert_eq!(p.location(id), image.location(id));
        assert!(buf.as_ptr_range().contains(&b.name.as_ptr()));
        if let Some(data) = p.bytes(id) {
            let raw = image.bytes(id).unwrap();
            assert!(data.chunks().eq(raw.chunks()));
            for part in raw.chunks() {
                assert!(buf.as_ptr_range().contains(&part.as_ptr()));
            }
        } else {
            assert!(image.bytes(id).is_none());
        }
    }
    assert_eq!(
        image.bytes(ids[4]).unwrap().contiguous().unwrap(),
        &[0x90, 0xc3]
    );
    for raw in [
        "",
        "kind=file",
        "other",
        "kind=gap head",
        "head",
        "type=c head",
        "name=main.c",
        "kind=sample name=seq type=u64",
        "op=nop",
        "op=nop source=main.c:1",
        "source=notfound",
        "kind=instruction type=no",
        "kind=sample name=missing",
        "evidence=unknown",
        "rel=corresponds",
        "kind=link from=8",
        "to=3",
        "scope=5",
        "body=2",
        "scope=0",
        "body=0",
        "series=1",
        "kind=sample type=u64",
        &format!("series={}", s.id().number()),
    ] {
        for at in [
            0,
            1,
            edge.number() - 1,
            edge.number(),
            1024,
            2048,
            end,
            p.len(),
            u32::MAX,
        ] {
            for after in [0, at / 3, at] {
                let q = Query {
                    after,
                    at: Some(at),
                    ..Query::parse(raw).unwrap()
                };
                assert_eq!(p.count(&q), image.count(&q), "{raw} at {at} after {after}");
                assert_eq!(
                    p.aggregate(&q),
                    image.aggregate(&q),
                    "{raw} at {at} after {after}"
                );
                assert!(
                    p.select(&q).eq(image.select(&q)),
                    "{raw} at {at} after {after}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn hold_cannot_leak_future_evidence_or_overwrite_the_earlier_head() -> crate::Result<()> {
    let mut p = Pool::new()?;
    let file = p.put("a", "c", b"old")?;
    let body = p.span(file, 0..3, Kind::Line, "a:1", "source")?;
    let at = p.len();
    p.put("a", "rust", b"unpublished data")?;
    p.put("unpublished filename", "c", b"old")?;
    p.connect(
        file,
        Relation::Corresponds,
        body,
        "unpublished link",
        None,
        Evidence::Declared,
    )?;
    let mut buf = vec![];
    p.freeze_at(at, &mut buf).unwrap();
    assert!(!buf.windows(11).any(|s| s == b"unpublished"));
    let before = Frozen::open(&buf).unwrap();
    assert_eq!(
        before.select(&Query::parse("head").unwrap()).next(),
        Some(file)
    );
    assert_eq!(before.count(&Query::parse("source=a:1").unwrap()), 0);
    assert_eq!(before.len(), at);
    assert_eq!(before.stats().payload_bytes, 3);
    let mut old = vec![];
    p.freeze_at(0, &mut old).unwrap();
    assert!(Frozen::open(&old).unwrap().is_empty());
    Ok(())
}

fn resign(bytes: &mut [u8]) {
    let (body, hash) = bytes.split_at_mut(bytes.len() - 32);
    hash.copy_from_slice(&Sha256::digest(body));
}

#[test]
fn truncation_and_corrupt_directories_cannot_create_views() -> crate::Result<()> {
    let mut p = Pool::new()?;
    p.put("x", "test", b"payload")?;
    let mut buf = vec![];
    p.freeze(&mut buf).unwrap();
    for n in 0..buf.len() {
        assert!(Frozen::open(&buf[..n]).is_err());
    }
    for n in 0..buf.len() {
        let mut edit = buf.clone();
        edit[n] ^= 1;
        assert!(Frozen::open(&edit).is_err());
    }
    let footer = buf.len() - HASH - FOOTER;
    for n in [
        0,
        16,
        20,
        24,
        footer,
        footer + 8,
        footer + 16,
        footer + 24,
        footer + 32,
        footer + 40,
    ] {
        let mut edit = buf.clone();
        edit[n..n + 4].fill(255);
        resign(&mut edit);
        assert!(Frozen::open(&edit).is_err());
    }
    let mut bad = buf.clone();
    let start = u64_at(&buf, footer + 32) as usize;
    bad[start + 8] = 9;
    resign(&mut bad);
    assert!(Frozen::open(&bad).is_err());
    let mut fixed = [0; 37];
    assert!(p.freeze(&mut fixed[..]).is_err());
    assert_eq!(p.head("x"), p.id(1));
    Ok(())
}

#[test]
fn alternating_claims_count_correctly_across_odd_cuts() -> crate::Result<()> {
    let mut p = Pool::new()?;
    let img = p.add(
        Kind::Image,
        "demo",
        "x86",
        Some(&vec![0x90; 3072]),
        Evidence::Declared,
    )?;
    for i in 0..2101 {
        p.instruction(img, i as u64, i..i + 1, "nop", "x86")?;
    }
    let mut buf = vec![];
    p.freeze(&mut buf).unwrap();
    let image = Frozen::open(&buf).unwrap();
    for raw in [
        "op=nop type=x86",
        "kind=link",
        "rel=part",
        "kind=instruction type=part",
        "type=x86",
    ] {
        for after in [0, 5, 1024, 1025, 1209] {
            for cut in [1024, 1025, 1311, 2666, 2667, p.len()] {
                let q = Query {
                    at: Some(cut),
                    after,
                    ..Query::parse(raw).unwrap()
                };
                assert_eq!(image.count(&q), p.count(&q), "{raw} after {after} at {cut}");
                assert!(image.select(&q).eq(p.select(&q)));
                assert_eq!(image.aggregate(&q), p.aggregate(&q));
            }
        }
    }
    Ok(())
}
