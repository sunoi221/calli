//! Watching `phoned` for the call state that drives the audio bridge.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use calli_core::{
    connect as connect_endpoint, BoxStream, CallInfo, CallState, Command, Endpoint, Event, Request,
    Response, ServerEvent, StatusInfo,
};
use tokio::io::{split, AsyncBufReadExt, AsyncWriteExt, BufReader, ReadHalf, WriteHalf};
use tokio::sync::watch;

use crate::server::State;

/// Keep a `watch` connection to `phoned` and publish whether a call is active.
///
/// The loop reconnects forever: `calli audio` is expected to outlive daemon
/// restarts and calls.
pub async fn watch_calls(endpoint: Endpoint, active: watch::Sender<bool>, state: Arc<State>) {
    let mut warned = false;
    loop {
        match watch_once(&endpoint, &active, &state).await {
            Ok(()) => {}
            Err(error) => {
                if !warned {
                    eprintln!("audio: cannot use phoned: {error:#}");
                    warned = true;
                }
                state
                    .set_status(format!("phoned unavailable: {error}"))
                    .await;
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn watch_once(
    endpoint: &Endpoint,
    active: &watch::Sender<bool>,
    state: &State,
) -> Result<()> {
    let stream = connect_endpoint(endpoint)
        .await
        .with_context(|| format!("cannot connect to {endpoint}"))?;
    let (read_half, mut write_half) = split(stream);
    let mut lines = BufReader::new(read_half).lines();

    send(&mut write_half, 1, Command::Status).await?;
    let response = read_response(&mut lines).await?;
    let status: StatusInfo =
        serde_json::from_value(response.data.context("phoned returned no status payload")?)
            .context("invalid status payload from phoned")?;
    let call = status.call;
    let _ = active.send(call.as_ref().is_some_and(is_active_call));
    set_call_status(state, call.as_ref()).await;

    send(&mut write_half, 2, Command::Watch).await?;
    read_response(&mut lines).await?;

    loop {
        let line = lines
            .next_line()
            .await
            .context("failed to read from phoned")?
            .context("phoned closed the watch connection")?;
        if line.trim().is_empty() {
            continue;
        }
        let event: ServerEvent =
            serde_json::from_str(&line).context("invalid event from phoned")?;
        let call = match event.event {
            Event::CallUpdated(call) | Event::CallEnded(call) => call,
        };
        eprintln!(
            "audio: call state={} number={}",
            call.state.label(),
            call.number
        );
        let _ = active.send(is_active_call(&call));
        set_call_status(state, Some(&call)).await;
    }
}

async fn send(write_half: &mut WriteHalf<BoxStream>, id: u64, command: Command) -> Result<()> {
    let mut line = serde_json::to_vec(&Request { id, command })
        .context("failed to encode request for phoned")?;
    line.push(b'\n');
    write_half
        .write_all(&line)
        .await
        .context("failed to send request to phoned")?;
    write_half.flush().await.ok();
    Ok(())
}

async fn read_response(
    lines: &mut tokio::io::Lines<BufReader<ReadHalf<BoxStream>>>,
) -> Result<Response> {
    let line = lines
        .next_line()
        .await
        .context("failed to read from phoned")?
        .context("phoned closed the connection")?;
    let response: Response = serde_json::from_str(&line).context("invalid response from phoned")?;
    if !response.ok {
        let error = response
            .error
            .unwrap_or_else(|| calli_core::ErrorInfo::new("unknown", "no details"));
        bail!("phoned error[{}]: {}", error.code, error.message);
    }
    Ok(response)
}

fn is_active_call(call: &CallInfo) -> bool {
    call.state == CallState::Active
}

async fn set_call_status(state: &State, call: Option<&CallInfo>) {
    let status = match call {
        Some(call) if call.state == CallState::Active => {
            format!("in call with {} (audio active)", call.number)
        }
        Some(call) if call.state == CallState::Ended => "waiting for an active call".to_string(),
        Some(call) => format!("call {}: {}", call.number, call.state.label()),
        None => "waiting for an active call".to_string(),
    };
    state.set_status(status).await;
}
