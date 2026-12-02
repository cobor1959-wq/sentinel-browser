# Sentinel MCP VM: MarkItDown (Microsoft, MIT). Turns PDF, Word, Excel,
# PowerPoint and HTML files into text. Offline: runs under sentinel-offline,
# so it cannot fetch URLs; it reads files from /workspace (read-only).
# Cloud extras (Azure Document Intelligence, speech-to-text, YouTube) are
# left out on purpose. The lock file is complete, so pip installs it with
# --no-deps (markitdown-mcp itself asks for markitdown[all]).
FROM python:3.12-slim-bookworm@sha256:44cf1793efa7c7a476bb0f2cff81443f4a072c90c1cb127e2924933daa3e8c64
COPY requirements.txt /tmp/requirements.txt
RUN pip install --no-cache-dir --no-deps --require-hashes --only-binary=:all: -r /tmp/requirements.txt \
 && rm /tmp/requirements.txt
COPY sentinel-offline /usr/local/bin/sentinel-offline
RUN mkdir -p /workspace
WORKDIR /workspace
ENTRYPOINT ["/usr/local/bin/sentinel-offline", "markitdown-mcp"]
