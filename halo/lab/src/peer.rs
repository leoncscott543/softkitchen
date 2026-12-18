//! Optional two-process loopback. No project paths, discovery, background service or remote endpoint.
use super::{ROWS, Result, value};
use std::{
    process::Command,
    time::{Duration, Instant},
};
use tokio::time::{sleep, timeout};
use zenoh::{
    Config, Wait,
    shm::{ShmProviderBuilder, ZShm},
};

const LIMIT: Duration = Duration::from_secs(10);
const TRIALS: usize = 101;
const COLUMN: &str = "halo/lab/column";
const ACK: &str = "halo/lab/ack";
const LOCAL: &str = "tcp/127.0.0.1:";

fn config(connect: Option<&str>) -> Result<Config> {
    let mut conf = Config::from_json5(
        r#"{
        mode: "peer",
        listen: {endpoints: ["tcp/127.0.0.1:0"]},
        scouting: {multicast: {enabled:false}, gossip: {enabled:false}},
        transport: {shared_memory: {enabled:true, transport_optimization: {enabled:false}}}
    }"#,
    )?;
    if let Some(addr) = connect {
        let port = addr
            .strip_prefix(LOCAL)
            .ok_or("loopback only")?
            .parse::<u16>()?;
        conf.insert_json5("connect/endpoints", &format!(r#"["{LOCAL}{port}"]"#))?;
        conf.insert_json5("listen/endpoints", "[]")?;
    }
    Ok(conf)
}

pub(super) async fn receive(endpoint: &str) -> Result<()> {
    let session = timeout(LIMIT, zenoh::open(config(Some(endpoint))?).into_future()).await??;
    let reply = session.declare_publisher(ACK).await?;
    let sub = session.declare_subscriber(COLUMN).await?;
    let expected: Vec<_> = (ROWS..ROWS * 2).map(value).collect();
    let raw = bytemuck::cast_slice::<u32, u8>(&expected);
    for _ in 0..TRIALS {
        let sample = timeout(LIMIT, sub.recv_async()).await??;
        let shm = sample
            .payload()
            .as_shm()
            .ok_or("transport copied the payload")?;
        if shm.as_ref() != raw {
            return Err("peer received different bytes".into());
        }
        reply.put("ok").await?;
    }
    session.close().await?;
    Ok(())
}

pub(super) async fn send(raw: &[u8]) -> Result<()> {
    let session = timeout(LIMIT, zenoh::open(config(None)?).into_future()).await??;
    let address = session
        .info()
        .locators()
        .await
        .into_iter()
        .map(|l| l.to_string())
        .find(|addr| addr.starts_with(LOCAL))
        .ok_or("no loopback listener")?;
    let ack = session.declare_subscriber(ACK).await?;
    let publisher = session.declare_publisher(COLUMN).await?;
    let backend = ShmProviderBuilder::default_backend(raw.len() * 2).wait()?;
    let mut buf = backend
        .alloc(raw.len())
        .wait()
        .map_err(|e| format!("SHM allocation: {e:?}"))?;
    let start = Instant::now();
    buf.as_mut().copy_from_slice(raw);
    let copy = start.elapsed();
    let owned: ZShm = buf.into();
    let mut child = Command::new(std::env::current_exe()?)
        .args(["--receive", &address])
        .spawn()?;
    let result: Result<()> = async {
        let deadline = Instant::now() + LIMIT;
        while !publisher.matching_status().await?.matching() {
            if Instant::now() > deadline || child.try_wait()?.is_some() {
                return Err("no local reader".into());
            }
            sleep(Duration::from_millis(5)).await;
        }
        let mut times = Vec::with_capacity(TRIALS);
        for _ in 0..TRIALS {
            let t = Instant::now();
            publisher.put(owned.clone()).await?;
            let reply = timeout(LIMIT, ack.recv_async()).await??;
            times.push(t.elapsed().as_nanos());
            if reply.payload().to_bytes().as_ref() != b"ok" {
                return Err("bad acknowledgement".into());
            }
        }
        times.sort_unstable();
        println!(
            "Zenoh      {} B, one copy into SHM {copy:?}, {TRIALS} publish + child verify + ack, p50 {} ns, p99 {} ns",
            raw.len(),
            times[TRIALS / 2],
            times[TRIALS * 99 / 100]
        );
        Ok(())
    }
    .await;
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    if !status.success() {
        return Err("loopback peer failed".into());
    }
    session.close().await?;
    Ok(())
}
