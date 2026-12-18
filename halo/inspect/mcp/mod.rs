//! Local stdio only. The launcher chooses the root and whether to inspect a
//! trusted build. No request can open a path, start a process or change modes.
#[cfg(test)]
mod tests;
mod tools;

use super::Feed;
use halo_core::{Horizon, Reader};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Read, Write},
    sync::{atomic::Ordering, mpsc},
    thread,
    time::Duration,
};
use tools::Tool;

const MODERN: &str = "2026-07-28";
const LEGACY: &str = "2025-11-25";
const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const MAX_LINE: u64 = 64 * 1024;

#[derive(Default, PartialEq)]
enum Session {
    #[default]
    New,
    Initializing,
    Ready,
}

fn error(code: i32, message: &str) -> Value {
    json!({"code":code,"message":message})
}

fn failed(e: impl std::fmt::Display) -> Value {
    json!({"content":[{"type":"text","text":e.to_string()}],"isError":true})
}

pub(super) enum Input<'a> {
    Live(&'a Feed, &'a mut Reader),
    Saved(Horizon<'a>),
}

impl Input<'_> {
    // Discovery works immediately. Wait for the opening scan only when
    // someone asks for data. All queries run on the reader's own index.
    fn view(&mut self) -> Result<Horizon<'_>, &'static str> {
        let (feed, index) = match self {
            Self::Saved(view) => return Ok(*view),
            Self::Live(feed, index) => (feed, index),
        };
        while !feed.indexed.load(Ordering::Acquire) {
            if feed.stopping() || feed.done.load(Ordering::Acquire) {
                return Err("initial scan interrupted");
            }
            thread::park_timeout(Duration::from_millis(100));
        }
        index.advance(usize::MAX);
        Ok(index.pool().view())
    }
}

fn invoke<T: Tool>(
    input: &mut Input<'_>,
    args: &Value,
) -> Result<Value, Box<dyn std::error::Error>> {
    if !args.is_object()
        || args["select"]
            .as_object()
            .is_some_and(|o| o.values().any(Value::is_null))
    {
        return Err("Expected a tool arguments object with a valid selection".into());
    }
    let request = T::deserialize(args)?;
    let answer = request.execute(input.view()?)?;
    let data = serde_json::to_value(answer)?;
    let mut result = json!({"content":[{"type":"text","text":data.to_string()}],"isError":false});
    result["structuredContent"] = data;
    Ok(result)
}

fn call(input: &mut Input<'_>, params: &Value) -> Result<Value, Value> {
    let args = &params["arguments"];
    let result = match params["name"].as_str() {
        Some("halo_query") => invoke::<tools::Query>(input, args),
        Some("halo_read") => invoke::<tools::Read>(input, args),
        _ => return Err(error(-32602, "Unknown tool")),
    };
    Ok(result.unwrap_or_else(failed))
}

impl Session {
    fn request(
        &mut self,
        input: &mut Input<'_>,
        method: &str,
        params: &Value,
    ) -> Result<Value, Value> {
        let info = || json!({"name":"halo","version":crate::VERSION});
        let meta = &params["_meta"];
        let modern = meta.get(VERSION).is_some();
        if modern {
            let Some(version) = meta[VERSION].as_str() else {
                return Err(error(-32602, "Expected protocol version"));
            };
            if version != MODERN {
                return Err(
                    json!({"code":-32022,"message":"Unsupported protocol version",
                    "data":{"requested":version,"supported":[MODERN,LEGACY,"2025-06-18"]}}),
                );
            }
            if !meta["io.modelcontextprotocol/clientCapabilities"].is_object() {
                return Err(error(-32602, "Expected client capabilities"));
            }
        } else if method == "initialize" && *self == Self::New {
            let Some(version) = params["protocolVersion"].as_str() else {
                return Err(error(-32602, "Expected protocolVersion"));
            };
            if !params["capabilities"].is_object() || !params["clientInfo"].is_object() {
                return Err(error(-32602, "Expected capabilities and clientInfo"));
            }
            *self = Self::Initializing;
            let agreed = if version == "2025-06-18" {
                version
            } else {
                LEGACY
            };
            return Ok(
                json!({"protocolVersion":agreed,"serverInfo":info(),"capabilities":{"tools":{}}}),
            );
        } else if method != "ping" && *self != Self::Ready {
            return Err(error(
                -32602,
                "Supply MCP request metadata or complete initialization",
            ));
        }
        let mut result = match method {
            "server/discover" if modern => {
                json!({"supportedVersions":[MODERN], "capabilities":{"tools":{}},
                "_meta":{"io.modelcontextprotocol/serverInfo":info()}})
            }
            "ping" => json!({}),
            "tools/list" => tools::list(),
            "tools/call" => call(input, params)?,
            _ => return Err(error(-32601, "Method not found")),
        };
        if modern {
            result["resultType"] = json!("complete");
            // Typed clients require both cache fields to decode discovery and lists.
            if matches!(method, "server/discover" | "tools/list") {
                result["ttlMs"] = json!(0);
                result["cacheScope"] = json!("private");
            }
        }
        Ok(result)
    }

    fn reply(&mut self, input: &mut Input<'_>, line: &[u8]) -> Option<Value> {
        let invalid = |code, msg| Some(json!({"jsonrpc":"2.0","id":null,"error":error(code,msg)}));
        let Ok(req) = serde_json::from_slice::<Value>(line) else {
            return invalid(-32700, "Invalid JSON or request over 64 KiB");
        };
        if req["jsonrpc"] != "2.0" || !req["method"].is_string() {
            return invalid(-32600, "Invalid request");
        }
        let method = req["method"].as_str()?;
        let Some(id) = req.get("id") else {
            if method == "notifications/initialized" && *self == Self::Initializing {
                *self = Self::Ready;
            }
            return None;
        };
        if !(id.is_string() || id.is_i64() || id.is_u64()) {
            return invalid(-32600, "Expected an integer or string request ID");
        }
        let mut response = json!({"jsonrpc":"2.0","id":id});
        match self.request(input, method, &req["params"]) {
            Ok(value) => response["result"] = value,
            Err(e) => response["error"] = e,
        }
        Some(response)
    }
}

fn receive(input: &mut impl BufRead, send: mpsc::SyncSender<Vec<u8>>) -> io::Result<()> {
    loop {
        let mut line = Vec::new();
        let n = input
            .by_ref()
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        if n as u64 > MAX_LINE {
            if !line.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            line.clear();
        }
        if send.send(line).is_err() {
            break;
        }
    }
    Ok(())
}

pub(super) fn run(mut input: Input<'_>) -> io::Result<()> {
    // A blocked stdin must not prevent a stop signal or producer failure.
    let (send, receive_lines) = mpsc::sync_channel(4);
    thread::spawn(move || receive(&mut io::stdin().lock(), send));
    let mut session = Session::default();
    let mut output = io::stdout().lock();
    loop {
        let line = match &mut input {
            Input::Live(feed, index) => {
                if feed.stopping() || feed.done.load(Ordering::Acquire) {
                    break;
                }
                index.advance(256);
                receive_lines.recv_timeout(Duration::from_millis(100))
            }
            Input::Saved(_) => receive_lines.recv().map_err(Into::into),
        };
        match line {
            Ok(line) => {
                if let Some(response) = session.reply(&mut input, &line) {
                    serde_json::to_writer(&mut output, &response)?;
                    writeln!(output)?;
                    output.flush()?;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}
