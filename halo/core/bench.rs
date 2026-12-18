//! Reproducible CPU measurements. No compiler, disk, network or terminal in timed loops.
use halo_core::{Evidence, Kind, Pool, Query, Samples, Value};
use std::{hint::black_box, time::Instant};

fn time(label: &str, n: usize, width: usize, mut op: impl FnMut(usize) -> u64) -> u64 {
    let mut times = Vec::with_capacity(n.div_ceil(width));
    let mut sum = 0u64;
    let start = Instant::now();
    for base in (0..n).step_by(width) {
        let stop = n.min(base + width);
        let t = Instant::now();
        for i in base..stop {
            sum = sum.wrapping_add(black_box(op(black_box(i))));
        }
        times.push(t.elapsed().as_nanos() as f64 / (stop - base) as f64);
    }
    let wall = start.elapsed().as_nanos() as f64 / n as f64;
    times.sort_unstable_by(f64::total_cmp);
    println!(
        "{label:<24} {wall:>9.2} avg    {:>9.2} p50    {:>9.2} p99 ns/op   n={n} window={width}",
        times[times.len() / 2],
        times[times.len() * 99 / 100]
    );
    sum
}

fn main() {
    let n = 1 << 20;
    let work = |i: usize| (i as u64).wrapping_mul(6364136223846793005) >> 56;
    let off = time("work alone", n, 256, work);
    let mut raw = Vec::with_capacity(n);
    let captured = time("work + u64 buffer", n, 256, |i| {
        let x = work(i);
        raw.push(x);
        x
    });
    assert_eq!(off, captured);
    let mut p = Pool::new().unwrap();
    let s = p.series("probe", Value::U64(0)).unwrap();
    let indexed = time("work + pool publish", n, 256, |i| {
        let x = work(i);
        p.push(s, Value::U64(x)).unwrap();
        x
    });
    assert_eq!(off, indexed);
    let stats = p.stats();
    println!(
        "{} published   {} bytes of columns   {} bytes of postings   {} expected",
        stats.records - 1,
        stats.column_bytes,
        p.posting_bytes(),
        n
    );
    assert_eq!(stats.records as usize - 1, n);
    for (label, mask) in [("get hot", 255), ("get scattered", n - 1)] {
        time(label, n, 256, |i| {
            let id = p
                .id(2 + (i.wrapping_mul(2654435761) & mask) as u32)
                .unwrap();
            match p.get(id).unwrap().sample.unwrap().1 {
                Value::U64(x) => x,
                _ => unreachable!(),
            }
        });
    }
    let query = Query::parse("kind=sample").unwrap();
    time("count indexed", n, 256, |_| {
        p.count(black_box(&query)) as u64
    });
    time("frame of 32 IDs", 100_000, 64, |_| {
        p.select(black_box(&query))
            .take(32)
            .map(|i| u64::from(i.number()))
            .sum()
    });
    let data: Vec<_> = p
        .batches()
        .flat_map(|batch| batch.y.iter().copied())
        .skip(1)
        .collect();
    assert!(raw.iter().copied().eq(data.iter().map(|&n| u64::from(n))));
    let sum = time("full column scan", 50, 1, |_| {
        p.batches()
            .map(|batch| batch.y.iter().map(|&v| u64::from(v)).sum::<u64>())
            .sum()
    });
    assert_eq!(sum, off * 50);
    drop(p);

    let mut p = Pool::new().unwrap();
    let batch = p.series("batched", Value::U64(0)).unwrap();
    let mut times = Vec::new();
    let t = Instant::now();
    for chunk in raw.chunks_exact(1024) {
        let start = Instant::now();
        p.push_batch(batch, Samples::U64(black_box(chunk))).unwrap();
        times.push(start.elapsed().as_nanos() as f64 / 1024.);
    }
    let wall = t.elapsed().as_nanos() as f64 / n as f64;
    times.sort_unstable_by(f64::total_cmp);
    println!(
        "batch publish only       {wall:>9.2} avg    {:>9.2} p50    {:>9.2} p99 ns/value   n={n} batch=1024",
        times[times.len() / 2],
        times[times.len() * 99 / 100]
    );
    assert_eq!(p.count(&query), n);
    assert!(
        p.batches()
            .flat_map(|b| b.y.iter().copied())
            .skip(1)
            .eq(data.iter().copied())
    );
    drop(p);
    let mut p = Pool::new().unwrap();
    let n = 100_000;
    let code = [0x89, 0xc8].repeat(n);
    let space = p
        .add(
            Kind::Image,
            "synthetic",
            "x86_64",
            Some(&code),
            Evidence::Declared,
        )
        .unwrap();
    time("instruction + links", n, 128, |i| {
        let offset = i * 2;
        u64::from(
            p.instruction(space, offset as u64, offset..offset + 2, "mov", "x86_64")
                .unwrap()
                .number(),
        )
    });
    time("lookup by PC", n, 128, |i| {
        p.code_at(space, ((i * 7919) % n * 2 + 1) as u64)
            .unwrap()
            .number()
            .into()
    });
    time("instruction to PC", n, 128, |i| {
        let id = p.id((i * 2 + 2) as u32).unwrap();
        p.location(id).unwrap().1
    });
    println!("{} bytes of address indexes", p.address_bytes());
    let moves = Query::parse("op=mov type=x86_64").unwrap();
    assert_eq!(p.count(&moves), n);
    time("32 matching instructions", 20_000, 32, |_| {
        p.select(black_box(&moves))
            .take(32)
            .map(|id| u64::from(id.number()))
            .sum()
    });
    time("newest 32 incoming", n, 128, |_| {
        p.incoming(space)
            .take(32)
            .map(|i| u64::from(i.number()))
            .sum()
    });
    let stats = p.stats();
    println!(
        "{} instructions   {} column bytes   {} posting bytes   {} payload bytes",
        n,
        stats.column_bytes,
        p.posting_bytes(),
        stats.unique_bytes
    );
    drop(p);
    edits();
}

// Keep names, inputs and access order fixed. Include hashing, version edges
// and updating current file heads. The 64-byte input is smaller than one block.
fn edits() {
    const N: usize = 65_536;
    let names: Vec<_> = (0..1024).map(|i| format!("src/{i:04}.c")).collect();
    for (label, cycle) in [("new file bodies", N), ("reused file bodies", 2048)] {
        let mut p = Pool::new().unwrap();
        time(label, N, 128, |i| {
            let mut raw = [0; 64];
            raw[..8].copy_from_slice(&((i % cycle) as u64).to_le_bytes());
            let id = p.put(&names[i % names.len()], "c", &raw).unwrap();
            u64::from(id.number())
        });
        let stats = p.stats();
        assert_eq!(stats.unique_bytes, (64 * cycle) as u64);
        assert_eq!(stats.files, names.len());
        assert_eq!(stats.records as usize, 2 * N - names.len());
        let q = Query::parse("kind=file head").unwrap();
        assert_eq!(p.count(&q), names.len());
    }
}
