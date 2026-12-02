#!/usr/bin/env python3
"""Checks that an MCP server answers over stdio and lists its tools.

Usage: smoke.py <timeout-seconds> <command> [args...]
Prints the tool names and exits 0, or explains what failed and exits 1.
"""
import json
import os
import select
import subprocess
import sys
import time


def main() -> int:
    timeout = float(sys.argv[1])
    command = sys.argv[2:]
    proc = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    deadline = time.monotonic() + timeout
    buffer = b""

    def send(message: dict) -> None:
        proc.stdin.write((json.dumps(message) + "\n").encode())
        proc.stdin.flush()

    def reply(wanted: int) -> dict:
        nonlocal buffer
        while True:
            while b"\n" in buffer:
                line, buffer = buffer.split(b"\n", 1)
                try:
                    message = json.loads(line)
                except ValueError:
                    continue
                if message.get("id") == wanted:
                    return message
            left = deadline - time.monotonic()
            if left <= 0:
                raise TimeoutError
            ready, _, _ = select.select([proc.stdout], [], [], left)
            if ready:
                chunk = os.read(proc.stdout.fileno(), 65536)
                if not chunk:
                    raise EOFError
                buffer += chunk

    try:
        send({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "sentinel-smoke", "version": "1"}}})
        info = reply(1).get("result", {}).get("serverInfo", {})
        send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        send({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}})
        tools = [tool["name"] for tool in reply(2).get("result", {}).get("tools", [])]
    except TimeoutError:
        print(f"  no answer within {timeout:.0f}s", file=sys.stderr)
        return 1
    except (EOFError, BrokenPipeError):
        print("  the server stopped before answering", file=sys.stderr)
        return 1
    finally:
        try:
            proc.stdin.close()
        except OSError:
            pass
        try:
            proc.wait(timeout=20)
        except subprocess.TimeoutExpired:
            proc.kill()
    if not tools:
        print("  the server listed no tools", file=sys.stderr)
        return 1
    print(f"  {info.get('name', '?')} {info.get('version', '')}: {', '.join(tools)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
