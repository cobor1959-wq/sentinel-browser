# Sentinel MCP VM: OSV vulnerability lookup (Stacklok, Apache-2.0).
# Needs network to api.osv.dev only. The server speaks HTTP, so mcp-proxy
# (MIT) bridges it to stdio inside the same VM; nothing is published.
FROM golang:1.27-bookworm@sha256:ce59b41415e2524ae99926fe1f37ce48ba8c194dcbd2a56a65436cdcefa2bd34 AS build
ENV CGO_ENABLED=0 GOFLAGS=-trimpath GOTOOLCHAIN=auto
RUN go install github.com/StacklokLabs/osv-mcp/cmd/server@v0.2.1

FROM python:3.12-slim-bookworm@sha256:44cf1793efa7c7a476bb0f2cff81443f4a072c90c1cb127e2924933daa3e8c64
COPY requirements.txt /tmp/requirements.txt
RUN pip install --no-cache-dir --require-hashes --only-binary=:all: -r /tmp/requirements.txt \
 && rm /tmp/requirements.txt
COPY --from=build /go/bin/server /usr/local/bin/osv-mcp
COPY entrypoint.sh /usr/local/bin/entrypoint.sh
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
