//! End-to-end test: daemon over a real Unix socket, mock backend, no hardware.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use calli_core::{CallBackend, Command, Event, MockBackend, Request, Response, ServerEvent};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

fn unique_socket_path() -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir()
        .join(format!("calli-e2e-{}-{nanos}", std::process::id()))
        .join("phoned.sock")
}

async fn wait_for_socket(path: &Path) {
    for _ in 0..100 {
        if path.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("socket {} did not appear", path.display());
}

async fn send(socket: &Path, id: u64, command: Command) -> Response {
    let stream = UnixStream::connect(socket).await.expect("connect");
    let mut reader = BufReader::new(stream);
    let request = Request { id, command };
    let mut line = serde_json::to_string(&request).unwrap();
    line.push('\n');
    reader.get_mut().write_all(line.as_bytes()).await.unwrap();
    reader.get_mut().flush().await.unwrap();

    let mut response = String::new();
    reader.read_line(&mut response).await.unwrap();
    serde_json::from_str(response.trim()).expect("valid response")
}

#[tokio::test]
async fn mock_call_lifecycle() {
    let socket = unique_socket_path();
    let backend: Arc<dyn CallBackend> = Arc::new(MockBackend::new());
    let server_socket = socket.clone();
    let server = tokio::spawn(async move { phoned::serve(server_socket, backend).await });

    wait_for_socket(&socket).await;

    let status = send(&socket, 1, Command::Status).await;
    assert!(status.ok, "status failed: {status:?}");
    assert_eq!(status.data.unwrap()["backend"], "mock");

    let dial = send(
        &socket,
        2,
        Command::Dial {
            number: "+819012345678".into(),
        },
    )
    .await;
    assert!(dial.ok, "dial failed: {dial:?}");
    let call = &dial.data.unwrap()["call"];
    assert_eq!(call["state"], "dialing");
    assert_eq!(call["direction"], "outgoing");

    // Only one call at a time.
    let busy = send(
        &socket,
        3,
        Command::Dial {
            number: "0312345678".into(),
        },
    )
    .await;
    assert!(!busy.ok);
    assert_eq!(busy.error.unwrap().code, "busy");

    // DTMF: invalid tones are rejected; the mock call is still dialing.
    let bad = send(
        &socket,
        30,
        Command::Dtmf {
            digits: "1;ATH".into(),
        },
    )
    .await;
    assert_eq!(bad.error.unwrap().code, "invalid_dtmf");
    let early = send(&socket, 31, Command::Dtmf { digits: "1".into() }).await;
    assert_eq!(early.error.unwrap().code, "not_active");

    // Watch must receive a pushed event when the call ends.
    let watch_stream = UnixStream::connect(&socket).await.unwrap();
    let mut watch_reader = BufReader::new(watch_stream);
    let watch_req = serde_json::to_string(&Request {
        id: 4,
        command: Command::Watch,
    })
    .unwrap();
    watch_reader
        .get_mut()
        .write_all(format!("{watch_req}\n").as_bytes())
        .await
        .unwrap();

    let mut ack = String::new();
    watch_reader.read_line(&mut ack).await.unwrap();
    let ack: Response = serde_json::from_str(ack.trim()).unwrap();
    assert!(ack.ok);

    let hangup = send(&socket, 5, Command::Hangup).await;
    assert!(hangup.ok, "hangup failed: {hangup:?}");
    assert_eq!(hangup.data.unwrap()["call"]["state"], "ended");

    let mut event_line = String::new();
    tokio::time::timeout(
        Duration::from_secs(2),
        watch_reader.read_line(&mut event_line),
    )
    .await
    .expect("timed out waiting for event")
    .unwrap();
    let event: ServerEvent = serde_json::from_str(event_line.trim()).unwrap();
    match event.event {
        Event::CallEnded(call) => assert_eq!(call.number, "+819012345678"),
        other => panic!("expected call_ended, got {other:?}"),
    }

    let calls = send(&socket, 6, Command::Calls).await;
    assert!(calls.ok);
    assert_eq!(calls.data.unwrap()["calls"].as_array().unwrap().len(), 0);

    server.abort();
    let _ = std::fs::remove_dir_all(socket.parent().unwrap());
}
