use super::*;

fn ready() -> (Feed, Reader) {
    let (feed, index) = Feed::pair(halo_core::Limits::default()).unwrap();
    feed.indexed.store(true, Ordering::Release);
    (feed, index)
}

#[test]
fn discovery_and_initialization_are_independent() {
    let (feed, mut index) = ready();
    let mut input = Input::Live(&feed, &mut index);
    let mut session = Session::New;
    let mut send = |id: Option<&str>, method: &str, params: Value| {
        let mut message = json!({"jsonrpc":"2.0","method":method,"params":params});
        if let Some(id) = id {
            message["id"] = json!(id);
        }
        session.reply(&mut input, message.to_string().as_bytes())
    };
    let modern = |v| json!({"_meta":{VERSION:v, "io.modelcontextprotocol/clientCapabilities":{}}});
    let result = send(Some("discover"), "server/discover", modern(MODERN)).unwrap();
    assert_eq!(result["id"], "discover");
    assert_eq!(result["result"]["supportedVersions"], json!([MODERN]));
    let wrong = send(Some("v"), "tools/list", modern("1900-01-01")).unwrap();
    assert_eq!(wrong["error"]["code"], -32022);
    let bare = send(Some("bare"), "tools/list", json!({})).unwrap();
    assert_eq!(bare["error"]["code"], -32602);

    let hello = send(
        Some("hello"),
        "initialize",
        json!({
            "protocolVersion":LEGACY, "capabilities":{}, "clientInfo":{"name":"test","version":"1"}
        }),
    )
    .unwrap();
    assert_eq!(hello["result"]["protocolVersion"], LEGACY);
    assert!(send(None, "notifications/initialized", json!({})).is_none());
    assert!(send(None, "notifications/cancelled", json!({"requestId":"done"})).is_none());
    let tools = send(Some("list"), "tools/list", json!({})).unwrap();
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 2);
    assert!(tools["result"].get("ttlMs").is_none());
    assert!(tools["result"].get("cacheScope").is_none());
    let unknown = send(
        Some("tool"),
        "tools/call",
        json!({"name":"run","arguments":{}}),
    )
    .unwrap();
    assert_eq!(unknown["error"]["code"], -32602);
    let ping = send(Some("p"), "ping", json!({})).unwrap();
    assert_eq!(ping["result"], json!({}));
}

#[test]
fn invalid_inputs_never_fall_back_to_live_or_another_session() {
    let (feed, mut index) = ready();
    let mut input = Input::Live(&feed, &mut index);
    let id = feed
        .pool
        .write()
        .unwrap()
        .put("a", "bytes", b"a")
        .unwrap()
        .to_string();
    feed.flush();
    let mut other = halo_core::Pool::new().unwrap();
    let foreign = other.put("a", "bytes", b"b").unwrap().to_string();
    for args in [
        json!({"path":"a", "id":id}),
        json!({"id":foreign}),
        json!({"id":1}),
        json!({"path":"a", "at":null}),
        json!({"path":"a","at":other.moment().to_string()}),
        json!({"path":"a", "offset":2}),
        json!({"path":"a","limit":4097}),
        json!({"id":id,"execute":true}),
        json!({}),
        json!([id]),
    ] {
        assert!(invoke::<tools::Read>(&mut input, &args).is_err(), "{args}");
    }
    for args in [
        json!({"select":"state","at":null}),
        json!({"select":"state","before":id}),
        json!({"select":{"from":foreign}}),
        json!({"select":{"state":null}}),
        json!({"select":{"relation":"invented"}}),
        json!({"select":"state","limit":0}),
        json!({"select":"state","limit":65}),
        json!({"select":"timeline","root":".."}),
    ] {
        assert!(invoke::<tools::Query>(&mut input, &args).is_err(), "{args}");
    }
    let valid = invoke::<tools::Read>(&mut input, &json!({"id":id})).unwrap();
    assert_eq!(valid["structuredContent"]["data"]["text"], "a");
}

#[test]
fn oversized_or_malformed_input_cannot_consume_the_next_message() {
    let mut wire = vec![b'x'; MAX_LINE as usize + 1];
    wire.extend_from_slice(b"tail\n{\n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n");
    let (send, lines) = mpsc::sync_channel(3);
    receive(&mut wire.as_slice(), send).unwrap();
    let (feed, mut index) = ready();
    let mut input = Input::Live(&feed, &mut index);
    let mut server = Session::Ready;
    let replies: Vec<_> = lines
        .iter()
        .map(|line| server.reply(&mut input, &line).unwrap())
        .collect();
    assert_eq!(replies[0]["error"]["code"], -32700);
    assert_eq!(replies[1]["error"]["code"], -32700);
    assert_eq!(replies[2]["id"], 1);
    assert_eq!(replies[2]["result"], json!({}));
}
