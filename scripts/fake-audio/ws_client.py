#!/usr/bin/env python3
"""Minimal WebSocket client for the calli fake-audio E2E check.

Connects to /ws, reports text and binary messages, and sends one 640-byte
microphone frame. No third-party Python packages are required.

Usage: ws_client.py PORT [SECONDS] [TOKEN]
The token defaults to $CALLI_AUDIO_TOKEN (the value given to `phone audio`).
"""

import base64
import hashlib
import os
import socket
import struct
import sys
import time
from urllib.parse import quote

host = "127.0.0.1"
port = int(sys.argv[1])
duration = float(sys.argv[2]) if len(sys.argv) > 2 else 2.0
token = sys.argv[3] if len(sys.argv) > 3 else os.environ.get("CALLI_AUDIO_TOKEN", "")
if not token:
    raise SystemExit("no token: pass it as the 3rd argument or set CALLI_AUDIO_TOKEN")
path = "/ws?token=" + quote(token, safe="")

sock = socket.create_connection((host, port), timeout=5)
key = base64.b64encode(os.urandom(16)).decode()
request = (
    f"GET {path} HTTP/1.1\r\n"
    f"Host: {host}:{port}\r\n"
    "Upgrade: websocket\r\n"
    "Connection: Upgrade\r\n"
    f"Sec-WebSocket-Key: {key}\r\n"
    "Sec-WebSocket-Version: 13\r\n\r\n"
)
sock.sendall(request.encode())

raw = b""
while b"\r\n\r\n" not in raw:
    raw += sock.recv(4096)
headers, pending = raw.split(b"\r\n\r\n", 1)
if b"101" not in headers.split(b"\r\n", 1)[0]:
    raise SystemExit(f"handshake failed: {headers[:200]!r}")

expected = base64.b64encode(
    hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()
).decode()
if expected.encode() not in headers:
    raise SystemExit("bad Sec-WebSocket-Accept")


def send_frame(opcode, payload):
    header = bytearray([0x80 | opcode])
    length = len(payload)
    if length < 126:
        header.append(0x80 | length)
    elif length < 65536:
        header.append(0x80 | 126)
        header += struct.pack("!H", length)
    else:
        header.append(0x80 | 127)
        header += struct.pack("!Q", length)
    mask = os.urandom(4)
    header += mask
    masked = bytes(byte ^ mask[i % 4] for i, byte in enumerate(payload))
    sock.sendall(bytes(header) + masked)


def recv_exact(n):
    global pending
    data = pending[:n]
    pending = pending[len(data):]
    while len(data) < n:
        chunk = sock.recv(n - len(data))
        if not chunk:
            raise EOFError
        data += chunk
    return data


def recv_frame():
    first = recv_exact(2)
    opcode = first[0] & 0x0F
    length = first[1] & 0x7F
    if length == 126:
        length = struct.unpack("!H", recv_exact(2))[0]
    elif length == 127:
        length = struct.unpack("!Q", recv_exact(8))[0]
    if first[1] & 0x80:
        mask = recv_exact(4)
        payload = bytes(
            byte ^ mask[i % 4] for i, byte in enumerate(recv_exact(length))
        )
    else:
        payload = recv_exact(length)
    return opcode, payload


texts = []
binaries = []
sent = False
sock.settimeout(0.5)
deadline = time.time() + duration
while time.time() < deadline:
    try:
        opcode, payload = recv_frame()
    except socket.timeout:
        continue
    except EOFError:
        break
    if opcode == 1:
        texts.append(payload.decode(errors="replace"))
    elif opcode == 2:
        binaries.append(payload)
        if not sent:
            send_frame(2, b"\x22" * 640)
            sent = True
    elif opcode == 8:
        break
    elif opcode == 9:
        send_frame(10, payload)

print(f"text messages: {len(texts)}")
for text in texts:
    print("  text:", text)
print(f"binary frames: {len(binaries)}")
if binaries:
    print(f"  first frame: {len(binaries[0])} bytes")
    print(f"  all 640 bytes: {all(len(frame) == 640 for frame in binaries)}")
print(f"sent microphone frame: {sent}")
sock.close()
