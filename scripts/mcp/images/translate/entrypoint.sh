#!/bin/sh
# Starts LibreTranslate on the VM's loopback, waits until it answers, then
# runs the MCP server on stdio. Everything but the MCP stream goes to stderr.
set -eu
cd /app
./venv/bin/libretranslate --host 127.0.0.1 --port 5000 --load-only "$LT_LANGS" \
  --disable-web-ui --threads 2 >&2 2>&1 &
i=0
until ./venv/bin/python -c 'import urllib.request; urllib.request.urlopen("http://127.0.0.1:5000/languages", timeout=2)' 2>/dev/null; do
  i=$((i + 1)); [ "$i" -lt 240 ] || { echo "LibreTranslate did not start" >&2; exit 1; }
  sleep 0.5
done
export LIBRETRANSLATE_API_URL=http://127.0.0.1:5000
unset LIBRETRANSLATE_API_KEY
exec node /opt/mcp/node_modules/@libretranslate/mcp/dist/index.js
