#!/bin/sh
# Starts the OSV server on the VM's own loopback, then bridges it to stdio.
# Everything but the MCP stream goes to stderr.
set -eu
MCP_TRANSPORT=streamable-http osv-mcp -addr 127.0.0.1:8080 >&2 2>&1 &
i=0
until python3 -c 'import socket; socket.create_connection(("127.0.0.1", 8080), 1)' 2>/dev/null; do
  i=$((i + 1)); [ "$i" -lt 60 ] || { echo "osv-mcp did not start" >&2; exit 1; }
  sleep 0.5
done
exec mcp-proxy --transport streamablehttp http://127.0.0.1:8080/mcp
