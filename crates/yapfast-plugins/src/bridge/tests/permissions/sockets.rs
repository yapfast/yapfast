use super::powerful::denied;
use super::powerful::powerful_plugin;
use super::*;

#[test]
fn an_endpoint_listens_on_loopback_behind_its_token_and_hands_requests_to_the_plugin() {
    use std::io::{Read, Write};
    let directory = tempfile::tempdir().expect("a directory");
    let plugin = powerful_plugin(directory.path(), &["net.listen"], "");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    shared.powerful.set_enabled(true).expect("saved");
    shared
        .grant(&plugin, Capability::NetListen, None)
        .expect("saved");
    let tasks = runtime();
    let (mut session, written, _inbound) = session_stub();
    tasks.block_on(async {
        session.on_call(
            &shared,
            21,
            plugin.clone(),
            HostCall {
                method: call::method::NET_LISTEN.to_owned(),
                payload: serde_json::Value::Null,
            },
        );
    });
    let (call, started) = returned(&next_frame(&written));
    assert_eq!(call, 21);
    let HostReturn::Ok(started) = started else {
        panic!("it listens: {started:?}");
    };
    let port = started["port"].as_u64().expect("a port") as u16;
    {
        let endpoints = shared.endpoints.lock().expect("the endpoints");
        let endpoint = endpoints.get(&plugin).expect("serving");
        assert!(
            endpoint
                .addresses
                .iter()
                .all(|address| address.ip().is_loopback()),
            "loopback only: {:?}",
            endpoint.addresses
        );
    }
    let token = shared.powerful.token(&plugin).expect("its token");
    let ask = move |headers: String| {
        std::thread::spawn(move || {
            let mut stream =
                std::net::TcpStream::connect(("127.0.0.1", port)).expect("a connection");
            stream
                .write_all(
                    format!("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\n{headers}Content-Length: 2\r\n\r\n{{}}")
                        .as_bytes(),
                )
                .expect("sent");
            let mut answer = String::new();
            stream.read_to_string(&mut answer).expect("an answer");
            answer
        })
    };
    let refused = ask(String::new()).join().expect("a client");
    assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    assert!(
        written.recv_timeout(Duration::from_millis(100)).is_err(),
        "the plugin never hears of a request without the token"
    );
    let client = ask(format!("Authorization: Bearer {token}\r\n"));
    let (call, incoming) = returned(&next_frame(&written));
    assert_eq!(call, 21, "a request is another answer to `net.listen`");
    let HostReturn::Ok(incoming) = incoming else {
        panic!("{incoming:?}");
    };
    assert_eq!(incoming["path"], "/mcp");
    assert!(
        !incoming["headers"].to_string().contains(&token),
        "the token isn't handed to the plugin"
    );
    let request = incoming["request"].as_u64().expect("its number");
    let answer = call_host(
        &shared,
        &plugin,
        call::method::NET_RESPOND,
        serde_json::json!({ "request": request, "text": "{\"ok\":true}" }),
    );
    assert_eq!(answer, HostReturn::Ok(serde_json::Value::Bool(true)));
    let answered = client.join().expect("a client");
    assert!(answered.starts_with("HTTP/1.1 200"), "{answered}");
    assert!(answered.ends_with("{\"ok\":true}"), "{answered}");
    drop(tasks);
}

#[test]
fn a_socket_opens_carries_bytes_and_closes_behind_the_powerful_gates() {
    let directory = tempfile::tempdir().expect("a directory");
    let plugin = powerful_plugin(directory.path(), &["net.socket"], r#","socket-local":true"#);
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    shared.powerful.set_enabled(true).expect("saved");
    shared
        .grant(&plugin, Capability::NetSocket, None)
        .expect("saved");
    let (mut session, written, _inbound) = session_stub();
    let rt = runtime();
    let port = rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut peer, _) = listener.accept().await.unwrap();
            let mut got = [0u8; 2];
            peer.read_exact(&mut got).await.unwrap();
            peer.write_all(&got).await.unwrap();
            let mut rest = Vec::new();
            let _ = peer.read_to_end(&mut rest).await;
        });
        port
    });
    let connect = HostCall {
        method: call::method::NET_CONNECT.to_owned(),
        payload: serde_json::json!({ "host": "127.0.0.1", "port": port }),
    };
    rt.block_on(async { session.on_call(&shared, 5, plugin.clone(), connect) });
    let news = |written: &std::sync::mpsc::Receiver<Frame>| -> serde_json::Value {
        match returned(&written.recv_timeout(Duration::from_secs(3)).expect("news")).1 {
            HostReturn::Ok(value) => value,
            other => panic!("news, not {other:?}"),
        }
    };
    let connected = news(&written);
    assert_eq!(connected["news"], "connected", "{connected}");
    let socket = connected["socket"].as_u64().expect("a socket number");
    let sent = rt.block_on(async {
        session.answer(
            &shared,
            &plugin,
            HostCall {
                method: call::method::NET_SEND.to_owned(),
                payload: serde_json::json!({ "socket": socket, "text": "hi" }),
            },
        )
    });
    assert!(matches!(sent, HostReturn::Ok(_)), "{sent:?}");
    let echoed = news(&written);
    assert_eq!(echoed["news"], "data", "{echoed}");
    assert_eq!(echoed["data_base64"], "aGk=");
    let closed = rt.block_on(async {
        session.answer(
            &shared,
            &plugin,
            HostCall {
                method: call::method::NET_CLOSE.to_owned(),
                payload: serde_json::json!({ "socket": socket }),
            },
        )
    });
    assert!(matches!(closed, HostReturn::Ok(_)));
    let last = news(&written);
    assert_eq!(last["news"], "closed", "{last}");
    // A connection that closed is no longer one to send on.
    for _ in 0..50 {
        if shared
            .sockets
            .lock()
            .unwrap()
            .get(&plugin)
            .is_none_or(BTreeMap::is_empty)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let after = rt.block_on(async {
        session.answer(
            &shared,
            &plugin,
            HostCall {
                method: call::method::NET_SEND.to_owned(),
                payload: serde_json::json!({ "socket": socket, "text": "again" }),
            },
        )
    });
    assert!(matches!(after, HostReturn::Error { .. }), "{after:?}");
}

#[test]
fn sends_wait_in_a_bounded_queue_and_a_close_still_gets_through() {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;

    let directory = tempfile::tempdir().expect("a directory");
    let plugin = powerful_plugin(directory.path(), &["net.socket"], r#","socket-local":true"#);
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    shared.powerful.set_enabled(true).expect("saved");
    shared
        .grant(&plugin, Capability::NetSocket, None)
        .expect("saved");
    let (mut session, written, _inbound) = session_stub();
    let rt = runtime();
    // Nothing accepts yet, so the WebSocket's handshake waits and the
    // connection writes none of what the plugin sends.
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let connect = HostCall {
        method: call::method::NET_CONNECT.to_owned(),
        payload: serde_json::json!({ "host": "127.0.0.1", "port": port, "websocket": "/" }),
    };
    rt.block_on(async { session.on_call(&shared, 5, plugin.clone(), connect) });
    let socket = *shared.sockets.lock().unwrap()[&plugin]
        .keys()
        .next()
        .expect("a connection");
    let mut ask = |method: &str, payload: serde_json::Value| {
        rt.block_on(async {
            session.answer(
                &shared,
                &plugin,
                HostCall {
                    method: method.to_owned(),
                    payload,
                },
            )
        })
    };
    let send = serde_json::json!({ "socket": socket, "text": "x" });
    for _ in 0..limits::MAX_SOCKET_QUEUED_SENDS {
        let sent = ask(call::method::NET_SEND, send.clone());
        assert!(matches!(sent, HostReturn::Ok(_)), "{sent:?}");
    }
    let refused = ask(call::method::NET_SEND, send.clone());
    assert!(
        matches!(&refused, HostReturn::Error { message } if message.contains("wait")),
        "{refused:?}"
    );
    let closed = ask(
        call::method::NET_CLOSE,
        serde_json::json!({ "socket": socket }),
    );
    assert!(matches!(closed, HostReturn::Ok(_)), "{closed:?}");
    let again = ask(
        call::method::NET_CLOSE,
        serde_json::json!({ "socket": socket }),
    );
    assert!(matches!(again, HostReturn::Ok(_)), "{again:?}");
    let still = ask(call::method::NET_SEND, send);
    assert!(matches!(still, HostReturn::Error { .. }), "{still:?}");
    // Now the far end answers: what waited is written in order, then the close.
    let texts = rt.block_on(async {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut peer = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let mut texts = 0;
        while let Some(Ok(message)) = peer.next().await {
            match message {
                Message::Text(_) => texts += 1,
                Message::Close(_) => break,
                _ => {}
            }
        }
        texts
    });
    assert_eq!(texts, limits::MAX_SOCKET_QUEUED_SENDS);
    let news = |written: &std::sync::mpsc::Receiver<Frame>| -> serde_json::Value {
        match returned(&written.recv_timeout(Duration::from_secs(3)).expect("news")).1 {
            HostReturn::Ok(value) => value,
            other => panic!("news, not {other:?}"),
        }
    };
    assert_eq!(news(&written)["news"], "connected");
    let last = news(&written);
    assert_eq!(last["news"], "closed", "{last}");
    assert_eq!(last["reason"], "the plugin closed it", "{last}");
}

#[test]
fn a_socket_without_its_capability_or_to_discord_is_refused() {
    let directory = tempfile::tempdir().expect("a directory");
    let plugin = powerful_plugin(directory.path(), &[], "");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let answer = call_host(
        &shared,
        &plugin,
        call::method::NET_CONNECT,
        serde_json::json!({ "host": "example.com", "port": 443 }),
    );
    assert!(denied(&answer).contains("net.socket"), "{answer:?}");

    let directory = tempfile::tempdir().expect("a directory");
    let plugin = powerful_plugin(directory.path(), &["net.socket"], "");
    let (wake, _notices) = notice_channel();
    let shared = super::shared(directory.path(), wake);
    shared.powerful.set_enabled(true).expect("saved");
    shared
        .grant(&plugin, Capability::NetSocket, None)
        .expect("saved");
    let answer = call_host(
        &shared,
        &plugin,
        call::method::NET_CONNECT,
        serde_json::json!({ "host": "gateway.discord.gg", "port": 443, "tls": true }),
    );
    match answer {
        HostReturn::Error { message } => assert!(message.contains("Discord"), "{message}"),
        other => panic!("refused, not {other:?}"),
    }
}

#[test]
fn switching_off_powerful_plugins_disconnects_a_socket_without_a_listener() {
    use tokio::io::AsyncReadExt;

    let directory = tempfile::tempdir().unwrap();
    let plugin = powerful_plugin(directory.path(), &["net.socket"], r#","socket-local":true"#);
    let (wake, _notices) = notice_channel();
    let mut bridge = bridge(directory.path(), wake);
    bridge.set_powerful_enabled(true).unwrap();
    bridge
        .shared
        .grant(&plugin, Capability::NetSocket, None)
        .unwrap();
    let (mut session, written, _inbound) = session_stub();
    let rt = runtime();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    rt.block_on(async {
        session.on_call(
            &bridge.shared,
            5,
            plugin,
            HostCall {
                method: call::method::NET_CONNECT.to_owned(),
                payload: serde_json::json!({ "host": "127.0.0.1", "port": port }),
            },
        );
    });
    let (_, answer) = returned(&next_frame(&written));
    assert!(matches!(answer, HostReturn::Ok(value) if value["news"] == "connected"));
    bridge.set_powerful_enabled(false).unwrap();
    assert!(bridge.shared.sockets.lock().unwrap().is_empty());
    rt.block_on(async {
        let (mut peer, _) = listener.accept().await.unwrap();
        let read = tokio::time::timeout(Duration::from_secs(2), peer.read(&mut [0])).await;
        assert_eq!(read.unwrap().unwrap(), 0);
    });
}
