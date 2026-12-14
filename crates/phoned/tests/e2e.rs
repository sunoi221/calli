//! End-to-end test: daemon over a real control endpoint, mock backend, no
//! hardware. On Unix the default Unix socket path is exercised; a TCP endpoint
//! (the Windows default) is always tested as well.

use std::sync::Arc;
use std::time::Duration;
#[cfg(unix)]
use std::time::{SystemTime, UNIX_EPOCH};

use calli_core::{
    connect, CallBackend, Command, Endpoint, Event, MockBackend, Request, Response, ServerEvent,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[cfg(unix)]
fn unique_socket_endpoint() -> Endpoint {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir()
        .join(format!("calli-e2e-{}-{nanos}", std::process::id()))
        .join("phoned.sock");
    Endpoint::Unix(path)
}

fn tcp_endpoint() -> Endpoint {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind a free port");
    let address = listener.local_addr().expect("local address");
    drop(listener);
    Endpoint::Tcp(address)
}

#[cfg(unix)]
fn platform_endpoint() -> Endpoint {
    unique_socket_endpoint()
}

#[cfg(not(unix))]
fn platform_endpoint() -> Endpoint {
    tcp_endpoint()
}

async fn wait_for_endpoint(endpoint: &Endpoint) {
    for _ in 0..100 {
        if connect(endpoint).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("endpoint {endpoint} did not start accepting connections");
}

async fn send(endpoint: &Endpoint, id: u64, command: Command) -> Response {
    let stream = connect(endpoint).await.expect("connect");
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

/// Serialize the tests so the ephemeral port chosen for one test cannot be
/// reused by the other before its daemon has bound it.
fn test_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

#[tokio::test]
async fn mock_call_lifecycle() {
    let _guard = test_lock().lock().await;
    run_mock_call_lifecycle(platform_endpoint()).await;
}

#[tokio::test]
async fn mock_call_lifecycle_over_tcp() {
    let _guard = test_lock().lock().await;
    run_mock_call_lifecycle(tcp_endpoint()).await;
}

#[tokio::test]
async fn rejects_json_smuggled_in_http_body() {
    let _guard = test_lock().lock().await;
    let endpoint = tcp_endpoint();
    let backend: Arc<dyn CallBackend> = Arc::new(MockBackend::new());
    let server_endpoint = endpoint.clone();
    let server = tokio::spawn(async move { phoned::serve(server_endpoint, backend).await });

    wait_for_endpoint(&endpoint).await;

    // A cross-origin browser request can use a "simple" POST (text/plain) and
    // place a valid command line in the body. It must not be executed.
    let body = "{\"id\":9,\"cmd\":\"dial\",\"number\":\"+819012345678\"}\n";
    let http = format!(
        "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: text/plain\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let stream = connect(&endpoint).await.expect("connect");
    let mut reader = BufReader::new(stream);
    reader.get_mut().write_all(http.as_bytes()).await.unwrap();
    reader.get_mut().flush().await.unwrap();

    let mut line = String::new();
    tokio::time::timeout(Duration::from_secs(2), reader.read_line(&mut line))
        .await
        .expect("timed out waiting for the bad_request response")
        .unwrap();
    let response: Response = serde_json::from_str(line.trim()).expect("valid response");
    assert_eq!(response.error.unwrap().code, "bad_request");

    // The daemon closes the connection instead of continuing into the body.
    let mut rest = String::new();
    let read = tokio::time::timeout(Duration::from_secs(2), reader.read_line(&mut rest))
        .await
        .expect("timed out waiting for the connection to close")
        .unwrap();
    assert_eq!(read, 0, "expected EOF after a non-JSON line, got {rest:?}");

    let status = send(&endpoint, 10, Command::Status).await;
    assert!(status.ok);
    assert!(
        status.data.unwrap()["call"].is_null(),
        "the smuggled dial must not run"
    );

    server.abort();
}

async fn run_mock_call_lifecycle(endpoint: Endpoint) {
    let backend: Arc<dyn CallBackend> = Arc::new(MockBackend::new());
    let server_endpoint = endpoint.clone();
    let server = tokio::spawn(async move { phoned::serve(server_endpoint, backend).await });

    wait_for_endpoint(&endpoint).await;

    let status = send(&endpoint, 1, Command::Status).await;
    assert!(status.ok, "status failed: {status:?}");
    assert_eq!(status.data.unwrap()["backend"], "mock");

    let dial = send(
        &endpoint,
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
        &endpoint,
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
        &endpoint,
        30,
        Command::Dtmf {
            digits: "1;ATH".into(),
        },
    )
    .await;
    assert_eq!(bad.error.unwrap().code, "invalid_dtmf");
    let early = send(&endpoint, 31, Command::Dtmf { digits: "1".into() }).await;
    assert_eq!(early.error.unwrap().code, "not_active");

    // Watch must receive a pushed event when the call ends.
    let watch_stream = connect(&endpoint).await.unwrap();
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

    let hangup = send(&endpoint, 5, Command::Hangup).await;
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

    let calls = send(&endpoint, 6, Command::Calls).await;
    assert!(calls.ok);
    assert_eq!(calls.data.unwrap()["calls"].as_array().unwrap().len(), 0);

    server.abort();
    if let Some(path) = endpoint.unix_path() {
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
