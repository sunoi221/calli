#!/usr/bin/env python3
"""Fake AT-command modem for trying the calli `modem` backend without hardware.

Usage:
    python3 scripts/fake-modem.py --listen 127.0.0.1:7777
    calli serve --backend modem --modem-port tcp:127.0.0.1:7777

Type `ring [number]` on this script's stdin to simulate an incoming call.
An outgoing call is "dialing" (stat 2) for 1.5 s, then active (stat 0).
"""
import argparse
import asyncio
import sys
import time

call = None  # dict(dir, stat, number, since)
writers = set()


def clcc():
    global call
    if call is None:
        return []
    if call["stat"] == 2 and time.time() - call["since"] > 1.5:
        call["stat"] = 0
    return [f'+CLCC: 1,{call["dir"]},{call["stat"]},0,0,"{call["number"]}",129']


def handle(command):
    global call
    if command == "AT+CLCC":
        return clcc() + ["OK"]
    if command.startswith("ATD") and command.endswith(";"):
        if call is not None:
            return ["ERROR"]
        call = {"dir": 0, "stat": 2, "number": command[3:-1], "since": time.time()}
        return ["OK"]
    if command in ("ATA",):
        if call is None or call["stat"] != 4:
            return ["ERROR"]
        call["stat"] = 0
        return ["OK"]
    if command in ("AT+CHUP", "ATH"):
        call = None
        return ["OK"]
    if command.startswith("AT+VTS="):
        if call is None or call["stat"] != 0:
            return ["ERROR"]
        print(f"tone {command[7:]}", flush=True)
        return ["OK"]
    if command == "ATI":
        return ["Fake", "Modem 1.0", "OK"]
    return ["OK"]


async def client(reader, writer):
    writers.add(writer)
    buffer = b""
    try:
        while data := await reader.read(256):
            buffer += data
            while b"\r" in buffer:
                line, buffer = buffer.split(b"\r", 1)
                command = line.decode(errors="replace").strip()
                if not command:
                    continue
                for reply in handle(command):
                    writer.write(f"\r\n{reply}\r\n".encode())
                await writer.drain()
    finally:
        writers.discard(writer)


async def stdin_loop():
    global call
    loop = asyncio.get_running_loop()
    while True:
        line = await loop.run_in_executor(None, sys.stdin.readline)
        if not line:
            return
        parts = line.split()
        if parts[:1] == ["ring"]:
            number = parts[1] if len(parts) > 1 else "0312345678"
            call = {"dir": 1, "stat": 4, "number": number, "since": time.time()}
            for w in list(writers):
                w.write(f'\r\nRING\r\n\r\n+CLIP: "{number}",129\r\n'.encode())
            print(f"ringing from {number}", flush=True)
        elif parts[:1] == ["hangup"]:
            call = None
            for w in list(writers):
                w.write(b"\r\nNO CARRIER\r\n")
            print("remote hung up", flush=True)


async def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--listen", default="127.0.0.1:7777")
    args = parser.parse_args()
    host, port = args.listen.rsplit(":", 1)
    server = await asyncio.start_server(client, host, int(port))
    print(f"fake modem on tcp:{args.listen} (type `ring [number]` or `hangup`)", flush=True)
    async with server:
        await asyncio.gather(server.serve_forever(), stdin_loop())


if __name__ == "__main__":
    asyncio.run(main())
