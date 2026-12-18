use halo_core::{
    BLOCK, Contents, Error, Evidence, Frozen, Id, Kind, Limits, Moment, Pool, ROWS, Relation,
    Result, Select,
};

#[test]
fn earlier_bytes_survive_a_rejected_save_a_gap_and_an_undo() -> Result<()> {
    let mut p = Pool::with_limits(Limits {
        records: 64,
        payload_bytes: 6,
    })?;
    let empty = p.moment();
    let old = p.put("main.c", "c", b"1+1")?;
    let twin = p.put("copy.c", "c", b"1+1")?;
    let held = p.moment();
    let Some(Contents::Live(lease)) = p.view().bytes(old)? else {
        panic!("missing live lease")
    };
    assert_eq!(p.put("main.c", "c", b"too large"), Err(Error::PayloadLimit));
    assert_eq!(p.moment(), held);
    let edited = p.put("main.c", "c", b"9+1")?;
    let gap = p.missing("main.c", "read-incomplete")?;
    let missing = p.moment();
    let gone = p.remove("main.c")?;
    let undo = p.put("main.c", "c", b"1+1")?;
    p.add(Kind::Data, "main.c", "unrelated", None, Evidence::Declared)?;

    assert!(p.at(empty)?.head("main.c").is_none());
    assert_eq!(p.at(empty)?.query(Select::Timeline)?.count(), 0);
    let view = p.at(held)?;
    assert_eq!(view.head("main.c").unwrap().id, old);
    assert_eq!(view.head("copy.c").unwrap().id, twin);
    assert_ne!(old, twin);
    assert_eq!(view.query(Select::To(old))?.count(), 0);
    assert!(view.read(edited).is_err());
    assert!(view.bytes(edited).is_err());
    assert!(view.location(edited).is_err());
    assert!(view.query(Select::From(edited)).is_err());
    assert!(view.query(Select::Since(missing)).is_err());
    let stopped = p.at(missing)?;
    assert_eq!(stopped.head("main.c").unwrap().evidence, Evidence::Unknown);
    assert!(stopped.bytes(gap)?.is_none());
    assert_eq!(
        p.at(Moment::through(gone))?.head("main.c").unwrap().kind,
        Kind::Removed
    );
    let live = p.view();
    assert_ne!(old, undo);
    assert_eq!(live.head("main.c").unwrap().id, undo);
    assert_eq!(
        live.query(Select::History("main.c"))?
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        [undo, gone, gap, edited, old]
    );
    assert_eq!(
        live.query(Select::State)?.map(|r| r.id).collect::<Vec<_>>(),
        [undo, twin]
    );
    assert_eq!(live.query(Select::Kind(Kind::Gap))?.count(), 1);
    assert_eq!(
        live.query(Select::Since(held))?.next_back().unwrap().id,
        edited
    );
    assert_eq!(p.bytes(undo).unwrap().body_hash(), lease.body_hash());
    drop(p);
    assert_eq!(lease.to_vec(), b"1+1");
    Ok(())
}

#[test]
fn a_claim_arrives_after_both_endpoints() -> Result<()> {
    let mut p = Pool::new()?;
    let file = p.put("main.c", "c", b"")?;
    let build = p.add(Kind::Build, "inspect", "c", None, Evidence::Observed)?;
    let action = p.add(Kind::Action, "clang", "compiler", None, Evidence::Observed)?;
    let held = p.moment();
    let claim = p.connect(
        file,
        Relation::Input,
        action,
        "argument",
        Some(build),
        Evidence::Declared,
    )?;
    let image = p.add(
        Kind::Image,
        "dinner",
        "image",
        Some(&[0xba, 2]),
        Evidence::Observed,
    )?;
    let code = p.instruction(image, 0x1234, 0..2, "mov", "x86_64")?;
    let past = p.at(held)?;
    assert!(past.bytes(file)?.unwrap().is_empty());
    assert!(past.read(claim).is_err());
    for sel in [
        Select::From(file),
        Select::To(action),
        Select::Scope(build),
        Select::Relation(Relation::Input),
    ] {
        assert!(past.query(sel)?.next().is_none());
        let r = p.view().query(sel)?.next().unwrap();
        assert_eq!(
            (r.id, r.name, r.evidence),
            (claim, "argument", Evidence::Declared)
        );
        let link = r.link.unwrap();
        assert_eq!(
            (link.from, link.relation, link.to, link.scope),
            (file, Relation::Input, action, Some(build))
        );
    }
    assert_eq!(p.view().location(code)?, Some((image, 0x1234)));
    assert_eq!(p.view().bytes(code)?.unwrap().bit(9), Some(true));
    Ok(())
}

#[test]
fn sessions_positions_and_ids_cannot_be_interchanged() -> Result<()> {
    let mut p = Pool::new()?;
    let mut other = Pool::new()?;
    let zero = p.moment();
    let a = p.directory(".")?;
    let b = other.directory(".")?;
    let here = p.moment();
    assert_eq!(zero.to_string().parse::<Moment>()?, zero);
    assert_eq!(here.to_string().parse::<Moment>()?, here);
    assert_eq!(a.to_string().parse::<Id>()?, a);
    assert!(here.to_string().parse::<Id>().is_err());
    assert!(a.to_string().parse::<Moment>().is_err());
    for bad in [
        "",
        "1",
        "#1",
        "0000000000000000#+1",
        "0000000000000000#0",
        "0000000000000000#01",
        "0000000000000000#4294967296",
        "000000000000000g#1",
    ] {
        assert!(bad.parse::<Id>().is_err(), "{bad}");
    }
    assert!(p.at(format!("{:016x}@2", p.epoch()).parse()?).is_err());
    assert!(p.at(other.moment()).is_err());
    let v = p.view();
    assert!(v.read(b).is_err());
    assert!(v.bytes(b).is_err());
    assert!(v.query_before(Select::State, Some(b)).is_err());
    for sel in [
        Select::From(b),
        Select::To(b),
        Select::Scope(b),
        Select::Since(other.moment()),
    ] {
        assert!(v.query(sel).is_err());
    }
    Ok(())
}

#[test]
fn pages_agree_with_a_fresh_scan_at_the_original_cut() -> Result<()> {
    use std::collections::HashMap;
    let mut p = Pool::new()?;
    for i in 0..ROWS + 30 {
        p.put(&format!("{}.c", i % 83), "c", &i.to_le_bytes())?;
    }
    let at = p.moment();
    for i in 0..83 {
        p.remove(&format!("{i}.c"))?;
    }
    let mut heads = HashMap::new();
    let mut files = Vec::new();
    for n in 1..=at.cut() {
        let row = p.get(p.id(n).unwrap()).unwrap();
        if row.kind == Kind::File {
            heads.insert(row.name, row.id);
            files.push(row.id);
        }
    }
    let mut state = heads.into_values().collect::<Vec<_>>();
    state.sort_by_key(|id| id.number());
    for (sel, mut expected) in [(Select::State, state), (Select::Kind(Kind::File), files)] {
        expected.reverse();
        let mut seen = Vec::new();
        loop {
            let mut page = p
                .at(at)?
                .query_before(sel, seen.last().copied())?
                .take(13)
                .peekable();
            if page.peek().is_none() {
                break;
            }
            seen.extend(page.map(|r| r.id));
            assert!(seen.len() <= expected.len());
        }
        assert_eq!(seen, expected);
    }
    Ok(())
}

#[test]
fn saved_and_live_moments_agree_across_blocks_pages_and_late_links() -> Result<()> {
    use halo_core::{Samples, Value};
    let mut p = Pool::new()?;
    let mut body = vec![1; BLOCK + 3];
    body[BLOCK] = 0xab;
    let file = p.put("a", "c", &body)?;
    let build = p.add(Kind::Build, "build", "c", None, Evidence::Observed)?;
    let action = p.add(Kind::Action, "a", "cc", None, Evidence::Declared)?;
    let early = p.moment();
    p.connect(
        file,
        Relation::Input,
        action,
        "a",
        Some(build),
        Evidence::Observed,
    )?;
    let s = p.series("a", Value::U64(0))?;
    p.push_batch(s, Samples::U64(&[1; ROWS]))?;
    p.put("b", "c", b"")?;
    let image = p.add(Kind::Image, "a", "x86", Some(&body), Evidence::Observed)?;
    let code = p.instruction(image, 1024, BLOCK - 1..BLOCK + 1, "op", "x86")?;
    let before = p.moment();
    let missing = p.missing("a", "file changing")?;
    let gap = p.moment();
    p.remove("a")?;
    p.put("a", "c", b"restored")?;
    let mut data = Vec::new();
    p.freeze(&mut data).unwrap();
    let saved = Frozen::open(&data).unwrap();
    assert_eq!(p.moment(), saved.moment());
    for at in [early, before, gap, p.moment()] {
        let live = p.at(at)?;
        let held = saved.at(at)?;
        assert_eq!(live.head("a").unwrap().id, held.head("a").unwrap().id);
        assert!(held.head("absent").is_none());
        for sel in [
            Select::State,
            Select::History("a"),
            Select::History("absent"),
            Select::Timeline,
            Select::Since(early),
            Select::Kind(Kind::Sample),
            Select::Relation(Relation::Input),
            Select::From(file),
            Select::To(action),
            Select::Scope(build),
        ] {
            for cursor in [None, p.id(at.cut()), Some(file)] {
                let ids = |v: halo_core::Horizon<'_>| -> Result<Vec<_>> {
                    Ok(v.query_before(sel, cursor)?.map(|r| r.id).collect())
                };
                assert_eq!(ids(live)?, ids(held)?, "{sel:?} at {at}, before {cursor:?}");
            }
        }
    }
    let old = saved.at(early)?;
    assert!(old.at(before).is_err());
    assert!(old.read(code).is_err());
    assert!(old.query(Select::From(code)).is_err());
    assert!(old.query_before(Select::State, Some(code)).is_err());
    assert!(saved.at(Pool::new()?.moment()).is_err());
    assert_eq!(saved.view().location(code)?, Some((image, 1024)));
    let b = saved.view().bytes(code)?.unwrap();
    assert_eq!(b.to_vec(), [1, 0xab]);
    assert_eq!(b.bit(15), Some(true));
    assert_eq!(b.bit(16), None);
    let bytes = old.bytes(file)?.unwrap();
    assert_eq!(
        bytes.slice(BLOCK - 1..BLOCK + 1).unwrap().to_vec(),
        b.to_vec()
    );
    assert!(bytes.slice(0..body.len() + 1).is_none());
    assert!(saved.at(gap)?.bytes(missing)?.is_none());
    Ok(())
}

#[test]
#[ignore = "CPU measurement. Use --release --ignored --nocapture"]
fn read_budget() -> Result<()> {
    use halo_core::{Samples, Value};
    use std::{hint::black_box, time::Instant};
    let mut p = Pool::new()?;
    p.put("main.c", "c", b"1+1")?;
    let series = p.series("x", Value::U64(0))?;
    let batch = [1; ROWS];
    for _ in 0..2048 {
        p.push_batch(series, Samples::U64(&batch))?;
    }
    let held = p.moment();
    p.put("main.c", "c", b"9+1")?;
    let v = p.at(held)?;
    println!(
        "{} column bytes, {} posting bytes",
        p.stats().column_bytes,
        p.posting_bytes()
    );
    for n in [256, 1 << 21] {
        let start = Instant::now();
        for i in 0..1_000_000u32 {
            let id = p.id(3 + i.wrapping_mul(2654435761) % n).unwrap();
            black_box(v.read(black_box(id))?.sample);
        }
        println!(
            "{n} rows, {:.2} ns/read",
            start.elapsed().as_nanos() as f64 / 1e6
        );
    }
    for (sel, runs) in [(Select::Timeline, 100_000), (Select::State, 100_000)] {
        let start = Instant::now();
        for _ in 0..runs {
            let sum = v
                .query(black_box(sel))?
                .take(32)
                .map(|r| u64::from(r.id.number()))
                .sum::<u64>();
            assert!(black_box(sum) > 0);
        }
        println!(
            "{sel:?}, {runs} pages, {} ns/page",
            start.elapsed().as_nanos() / runs
        );
    }
    drop(p);
    let mut files = Pool::new()?;
    for n in 0..32_768 {
        files.put(&format!("{n}.c"), "c", b"x")?;
    }
    let at = files.moment();
    for n in 0..100 {
        files.remove(&format!("{n}.c"))?;
    }
    let view = files.at(at)?;
    let mut before = None;
    let start = Instant::now();
    for _ in 0..256 {
        before = Some(
            view.query_before(Select::State, before)?
                .nth(31)
                .unwrap()
                .id,
        );
    }
    assert_eq!(before.unwrap().number(), 32_768 - 256 * 32 + 1);
    println!(
        "32768 paths, 256 held pages, {} ns/page, {} posting bytes",
        start.elapsed().as_nanos() / 256,
        files.posting_bytes()
    );
    Ok(())
}
