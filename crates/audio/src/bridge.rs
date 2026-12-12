//! Running `pw-cat` for the phone-facing side of a call.

use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;

use crate::nodes;
use crate::server::{AudioConfig, State};
use crate::{isolate, BYTES_PER_FRAME, SAMPLE_RATE};

/// A running pair of `pw-cat` processes for one call.
pub struct Bridge {
    capture_task: JoinHandle<()>,
    playback_task: JoinHandle<()>,
    isolate_task: Option<JoinHandle<()>>,
}

impl Bridge {
    /// Start capturing from the phone and playing audio back to it.
    pub async fn start(config: &AudioConfig, state: Arc<State>) -> Result<Self> {
        let nodes = nodes::discover(
            config.capture_node.as_deref(),
            config.playback_node.as_deref(),
        )
        .await?;
        eprintln!("audio: recording from {}", nodes.capture);
        eprintln!("audio: playing to     {}", nodes.playback);

        let capture = spawn_pw_cat(&nodes.capture, false)?;
        let playback = spawn_pw_cat(&nodes.playback, true)?;

        let capture_task = tokio::spawn(capture_loop(capture, state.capture_sender()));

        let (playback_tx, playback_rx) = mpsc::channel::<Vec<u8>>(64);
        state.set_playback(Some(playback_tx)).await;
        let playback_task = tokio::spawn(playback_loop(playback, playback_rx));

        let isolate_task = if config.local_audio {
            None
        } else {
            Some(tokio::spawn(isolate_loop(
                nodes.capture.clone(),
                nodes.playback.clone(),
            )))
        };

        Ok(Self {
            capture_task,
            playback_task,
            isolate_task,
        })
    }

    /// Stop both `pw-cat` processes.
    ///
    /// The children are started with `kill_on_drop`, so aborting the tasks is
    /// enough to release the HFP stream.
    pub async fn stop(self) {
        self.capture_task.abort();
        self.playback_task.abort();
        if let Some(task) = self.isolate_task {
            task.abort();
        }
        let _ = self.capture_task.await;
        let _ = self.playback_task.await;
    }
}

/// Keep the call stream away from the PC's speakers and microphone.
///
/// WirePlumber re-creates these links when nodes change, so re-check while the
/// call is up. The browser is the intended audio endpoint.
async fn isolate_loop(capture: String, playback: String) {
    let mut announced = false;
    let mut ticker = tokio::time::interval(Duration::from_secs(2));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        match isolate::detach_local_audio(&capture, &playback).await {
            Ok(0) => {}
            Ok(removed) => {
                if !announced {
                    announced = true;
                    eprintln!(
                        "audio: detached {removed} local audio link(s); use --local-audio to keep them"
                    );
                }
            }
            Err(error) => eprintln!("audio: cannot detach local audio: {error:#}"),
        }
    }
}

fn spawn_pw_cat(target: &str, playback: bool) -> Result<Child> {
    let mut command = Command::new("pw-cat");
    command
        .arg(if playback { "--playback" } else { "--record" })
        // Raw PCM keeps pw-cat from probing stdin for a file header before it
        // creates the stream. Without it a playback stream only appears after
        // the first bytes arrive, and the phone stays silent until then.
        .arg("--raw")
        .arg("--format")
        .arg("s16")
        .arg("--rate")
        .arg(SAMPLE_RATE.to_string())
        .arg("--channels")
        .arg("1")
        .arg("--latency")
        .arg("20ms")
        .arg("--target")
        .arg(target)
        .arg("-")
        .stdin(if playback {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(if playback {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stderr(Stdio::inherit())
        .kill_on_drop(true);
    command
        .spawn()
        .context("failed to start `pw-cat`; is PipeWire installed?")
}

async fn capture_loop(mut child: Child, frames: broadcast::Sender<Vec<u8>>) {
    let Some(stdout) = child.stdout.take() else {
        return;
    };
    capture_frames(stdout, frames).await;
    let _ = child.kill().await;
}

async fn capture_frames<R>(mut reader: R, frames: broadcast::Sender<Vec<u8>>)
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut frame = vec![0u8; BYTES_PER_FRAME];
    loop {
        match reader.read_exact(&mut frame).await {
            Ok(_) => {
                // No listeners is fine: the frame is simply dropped.
                let _ = frames.send(frame.clone());
            }
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => {
                eprintln!("audio: capture failed: {error}");
                break;
            }
        }
    }
}

async fn playback_loop(mut child: Child, mut frames: mpsc::Receiver<Vec<u8>>) {
    let Some(mut stdin) = child.stdin.take() else {
        return;
    };

    // Feed the phone on a steady 20 ms cadence. Frames arrive over the network
    // in bursts, so keep a short queue (200 ms) and send it in order; only old
    // frames beyond that budget are dropped. Silence keeps the stream alive
    // while the browser is idle.
    const MAX_QUEUED: usize = 10;

    let mut ticker = tokio::time::interval(Duration::from_millis(20));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let silence = vec![0u8; BYTES_PER_FRAME];
    let mut pending = FrameQueue::new(MAX_QUEUED);
    let mut from_client: u64 = 0;
    let mut from_silence: u64 = 0;
    let mut reported: u64 = 0;
    let started = tokio::time::Instant::now();

    loop {
        ticker.tick().await;
        while let Ok(frame) = frames.try_recv() {
            pending.push(frame);
        }
        let frame = match pending.pop() {
            Some(frame) => {
                from_client += 1;
                frame
            }
            None => {
                from_silence += 1;
                silence.clone()
            }
        };
        if let Err(error) = stdin.write_all(&frame).await {
            eprintln!("audio: playback failed: {error}");
            break;
        }
        if from_client + from_silence - reported >= 50 {
            reported = from_client + from_silence;
            eprintln!(
                "audio: playback fed {from_client} client frames and {from_silence} silence frames in {:.1}s",
                started.elapsed().as_secs_f64()
            );
        }
    }
    drop(stdin);
    let _ = child.wait().await;
}

/// A tiny jitter buffer: keep the most recent `capacity` frames, in order.
struct FrameQueue {
    frames: std::collections::VecDeque<Vec<u8>>,
    capacity: usize,
}

impl FrameQueue {
    fn new(capacity: usize) -> Self {
        Self {
            frames: std::collections::VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    fn push(&mut self, frame: Vec<u8>) {
        if self.frames.len() == self.capacity {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }

    fn pop(&mut self) -> Option<Vec<u8>> {
        self.frames.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn emits_complete_frames_only() {
        let data = vec![7u8; BYTES_PER_FRAME * 2 + 3];
        let (tx, mut rx) = broadcast::channel(4);
        let keep_open = tx.clone();
        capture_frames(&data[..], tx).await;

        assert_eq!(rx.recv().await.unwrap(), vec![7u8; BYTES_PER_FRAME]);
        assert_eq!(rx.recv().await.unwrap(), vec![7u8; BYTES_PER_FRAME]);
        assert!(matches!(
            rx.try_recv(),
            Err(broadcast::error::TryRecvError::Empty)
        ));
        drop(keep_open);
    }

    #[tokio::test]
    async fn frame_queue_keeps_order_and_drops_the_oldest() {
        let mut queue = FrameQueue::new(3);
        for n in 0..5u8 {
            queue.push(vec![n; BYTES_PER_FRAME]);
        }
        assert_eq!(queue.pop(), Some(vec![2; BYTES_PER_FRAME]));
        assert_eq!(queue.pop(), Some(vec![3; BYTES_PER_FRAME]));
        assert_eq!(queue.pop(), Some(vec![4; BYTES_PER_FRAME]));
        assert_eq!(queue.pop(), None);
    }

    #[tokio::test]
    async fn frame_queue_returns_every_frame_below_capacity() {
        let mut queue = FrameQueue::new(5);
        for n in 0..4u8 {
            queue.push(vec![n; BYTES_PER_FRAME]);
        }
        for n in 0..4u8 {
            assert_eq!(queue.pop(), Some(vec![n; BYTES_PER_FRAME]));
        }
        assert_eq!(queue.pop(), None);
    }
}
