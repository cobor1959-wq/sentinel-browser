#!/bin/sh
# Starts Crawl4AI (redis + server under supervisord, as appuser) on the
# VM's own loopback with a fresh random API token, waits for it, then
# bridges its MCP endpoint to stdio. Everything but the MCP stream goes to
# stderr. Nothing is published outside the VM.
set -eu
CRAWL4AI_API_TOKEN="$(python3 -c 'import secrets; print(secrets.token_hex(32))')"
export CRAWL4AI_API_TOKEN
export GUNICORN_BIND=127.0.0.1:11235
bash /app/entrypoint.sh >&2 2>&1 &
i=0
until curl -fsS --max-time 2 http://127.0.0.1:11235/health >/dev/null 2>&1; do
  i=$((i + 1)); [ "$i" -lt 240 ] || { echo "Crawl4AI did not start" >&2; exit 1; }
  sleep 0.5
done
exec /opt/bridge/bin/mcp-proxy --headers Authorization "Bearer $CRAWL4AI_API_TOKEN" \
  http://127.0.0.1:11235/mcp/sse
