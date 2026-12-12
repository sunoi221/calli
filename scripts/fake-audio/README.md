# Fake audio E2E

Real calls and real PipeWire SCO nodes are not needed to exercise the
`phone audio` plumbing. This directory provides stand-ins for `pw-dump` and
`pw-cat`, plus a tiny WebSocket client.

What it verifies:

- `phone audio` serves the HTML page and upgrades `/ws`
- `phoned`'s `active` state starts the bridge
- 640-byte (20 ms, 16 kHz mono s16le) frames flow server → client
- microphone frames flow client → `pw-cat` playback
- ending the call stops the bridge

It does **not** verify real audio, HFP, or browser microphone permissions.
Those require the manual checklist in `docs/network-audio.md`.

## Run

From the repository root:

```sh
cargo build
export PATH="$PWD/scripts/fake-audio:$PATH"
export CALLI_SOCKET=/tmp/calli-fake-audio.sock
export CALLI_FAKE_PLAYBACK=/tmp/calli-fake-audio.pcm
export CALLI_AUDIO_TOKEN=test-token   # fixed token; random per start if unset
rm -f "$CALLI_SOCKET" "$CALLI_FAKE_PLAYBACK"

./target/debug/phoned --backend mock > /tmp/calli-phoned.log 2>&1 &
./target/debug/phone audio --listen 127.0.0.1:18765 > /tmp/calli-audio.log 2>&1 &
sleep 1
./target/debug/phone dial +819012345678 --yes
sleep 2
python3 scripts/fake-audio/ws_client.py 18765 2
./target/debug/phone hangup
wait
wc -c "$CALLI_FAKE_PLAYBACK"
```

Expected output includes:

```text
text messages: 1
  text: in call (audio bridge connected)
binary frames: ...
  all 640 bytes: True
sent microphone frame: True
```

and `640` bytes in the playback file.

The `pw-cat` stand-in emits silence, so the binary frames are zeros.
The mock backend auto-answers 1.5 seconds after `dial`.
