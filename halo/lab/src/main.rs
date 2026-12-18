//! Run separately from the terminal. Only generated, bounded samples enter this lab.
#![forbid(unsafe_code)]
mod peer;

use bytes::Bytes;
use datafusion::{
    arrow::{
        array::{Int64Array, UInt32Array},
        buffer::{Buffer as ArrowBuffer, ScalarBuffer},
        datatypes::{DataType, Field, Schema},
        record_batch::RecordBatch,
    },
    datasource::MemTable,
    prelude::SessionContext,
};
use halo_core::{Pool, ROWS, Samples, Sealed, Value};
use std::{sync::Arc, time::Instant};
use vortex::{
    VortexSessionDefault,
    array::{IntoArray, VortexSessionExecute, arrays::PrimitiveArray, validity::Validity},
    buffer::{Alignment, Buffer},
    compressor::BtrBlocksCompressor,
    session::VortexSession,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

// A strong owner travels with the exported pointer. No writer can reach a sealed page.
struct LowWord(Sealed);
impl AsRef<[u8]> for LowWord {
    fn as_ref(&self) -> &[u8] {
        bytemuck::cast_slice(self.0.batch().y)
    }
}

const PAGES: usize = 262_144 / ROWS;
fn value(i: usize) -> u32 {
    ((i / 16) % 97) as u32
}

fn columns(mut generate: impl FnMut(usize) -> u32) -> Result<Vec<Bytes>> {
    let mut p = Pool::new()?;
    let series = p.series("generated", Value::U64(0))?;
    for page in 0..PAGES {
        let data: [u64; ROWS] = std::array::from_fn(|i| generate(page * ROWS + i).into());
        p.push_batch(series, Samples::U64(&data[usize::from(page == 0)..]))?;
    }
    let mut cols = Vec::new();
    for page in p.sealed() {
        let ptr = page.batch().y.as_ptr();
        let bytes = Bytes::from_owner(LowWord(page));
        assert_eq!(bytes.as_ptr(), ptr.cast());
        cols.push(bytes);
    }
    assert_eq!(cols.len(), PAGES);
    Ok(cols) // Drop the entire pool before the first adapter reads any value.
}

async fn query(cols: &[Bytes]) -> Result<()> {
    let schema = Arc::new(Schema::new(vec![Field::new(
        "low_word",
        DataType::UInt32,
        false,
    )]));
    let start = Instant::now();
    let mut batches = Vec::new();
    for (page, bytes) in cols.iter().enumerate() {
        // The first row of page zero declares the series.
        let skip = usize::from(page == 0);
        let scalars = ScalarBuffer::<u32>::new(ArrowBuffer::from(bytes.clone()), skip, ROWS - skip);
        let array = UInt32Array::new(scalars, None);
        assert_eq!(
            array.values().as_ptr().cast::<u8>(),
            bytes[skip * 4..].as_ptr()
        );
        batches.push(RecordBatch::try_new(schema.clone(), vec![Arc::new(array)])?);
    }
    println!(
        "Arrow      {} sealed pages, {} borrowed values, pointer equality checked in {:?}",
        cols.len(),
        cols.len() * ROWS - 1,
        start.elapsed()
    );
    let session = SessionContext::new();
    session.register_table("halo", Arc::new(MemTable::try_new(schema, vec![batches])?))?;
    let sql = "SELECT SUM(CAST(low_word AS BIGINT)) AS total FROM halo WHERE low_word >= 64";
    let expected: i64 = (1..cols.len() * ROWS)
        .map(value)
        .filter(|&v| v >= 64)
        .map(i64::from)
        .sum();
    let t = Instant::now();
    let direct: i64 = cols
        .iter()
        .flat_map(|b| bytemuck::cast_slice::<u8, u32>(b))
        .skip(1)
        .copied()
        .filter(|&v| v >= 64)
        .map(i64::from)
        .sum();
    let elapsed = t.elapsed();
    assert_eq!(direct, expected);
    println!("Rust       direct sealed column scan {elapsed:?}, exact sum {direct}");
    let start = Instant::now();
    let result = session.sql(sql).await?.collect().await?;
    let elapsed = start.elapsed();
    let sum = result[0]
        .column(0)
        .as_any()
        .downcast_ref::<Int64Array>()
        .unwrap();
    assert_eq!(sum.value(0), expected);
    println!("DataFusion cold plan + collect {elapsed:?}, exact sum {expected}");
    Ok(())
}

fn compact(label: &str, cols: &[Bytes]) -> Result<()> {
    let session = VortexSession::default();
    let compressor = BtrBlocksCompressor::from_session(&session);
    let mut ctx = session.create_execution_ctx();
    let mut input = 0;
    let mut output = 0;
    let mut elapsed = std::time::Duration::ZERO;
    let mut decode = std::time::Duration::ZERO;
    // Skip the mixed page. This measures only encoded array buffers, never file size.
    for bytes in &cols[1..] {
        let raw = Buffer::<u32>::from_bytes_aligned(bytes.clone(), Alignment::new(64));
        assert_eq!(raw.as_ptr().cast::<u8>(), bytes.as_ptr());
        let arr = PrimitiveArray::new(raw, Validity::NonNullable).into_array();
        let t = Instant::now();
        let coded = compressor.compress(&arr, &mut ctx)?;
        elapsed += t.elapsed();
        input += arr.nbytes();
        output += coded.nbytes();
        let t = Instant::now();
        let values = coded.execute::<Buffer<u32>>(&mut ctx)?;
        decode += t.elapsed();
        assert_eq!(
            bytemuck::cast_slice::<u32, u8>(values.as_slice()),
            bytes.as_ref()
        );
    }
    println!(
        "Vortex     {label}, {input} -> {output} buffer bytes in {elapsed:?}, decode {decode:?}, every word verified"
    );
    Ok(())
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let send = match args.next().as_deref() {
        None => false,
        Some("--loopback") => true,
        Some("--receive") => return peer::receive(&args.next().ok_or("missing endpoint")?).await,
        _ => return Err("expected only --loopback or no arguments".into()),
    };
    let cols = columns(value)?;
    query(&cols).await?;
    compact("runs", &cols)?;
    // Full-width values as a control against the favorable repeated sample.
    let mut state = 1u32;
    let spread = columns(|_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    })?;
    compact("xorshift32", &spread)?;
    if send {
        peer::send(&cols[1]).await?;
    }
    Ok(())
}
