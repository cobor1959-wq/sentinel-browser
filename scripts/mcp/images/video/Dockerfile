# Sentinel MCP VM: Video transcripts (video-transcriber-mcp, MIT/Apache-2.0).
# Downloads a video's audio with yt-dlp, then turns speech into text with
# whisper.cpp inside this VM. Needs network only to reach the video site.
# Paid options (REMOTE_WHISPER_URL, OPENROUTER_API_KEY) are never set.
FROM rust:1.100-slim-bookworm@sha256:e7e97f5b70b6b2ddad4aa07a235d2cf56863618ea254483aebf9e93fbac6f3bc AS build
RUN apt-get update && apt-get install -y --no-install-recommends \
      cmake clang libclang-dev pkg-config libssl-dev git make g++ \
 && rm -rf /var/lib/apt/lists/*
RUN cargo install --locked video-transcriber-mcp --version 0.11.0 --root /opt/vt

FROM node:24-bookworm-slim@sha256:f3690d9da7fcdea20facb2f14f08cbd0f6e442164d8b4bae44f11e850597b48f AS node

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
# Whisper model baked in at build time, checked against whisper.cpp's
# published SHA-1. Use WHISPER_MODEL=small for better accuracy (466 MB).
ARG WHISPER_MODEL=base
ARG WHISPER_SHA1=465707469ff3a37a2b9b8d8f89f2f99de7299dac
RUN apt-get update && apt-get install -y --no-install-recommends \
      ffmpeg python3 python3-pip ca-certificates curl libgomp1 \
 && rm -rf /var/lib/apt/lists/*
COPY requirements.txt /tmp/requirements.txt
RUN pip3 install --no-cache-dir --break-system-packages --require-hashes --only-binary=:all: -r /tmp/requirements.txt \
 && rm /tmp/requirements.txt
ENV HOME=/data
RUN mkdir -p /data/.cache/video-transcriber-mcp/models /data/Downloads/video-transcripts \
 && curl -fsSL -o "/data/.cache/video-transcriber-mcp/models/ggml-${WHISPER_MODEL}.bin" \
      "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-${WHISPER_MODEL}.bin" \
 && echo "${WHISPER_SHA1}  /data/.cache/video-transcriber-mcp/models/ggml-${WHISPER_MODEL}.bin" | sha1sum -c -
# yt-dlp needs a JavaScript runtime for YouTube; use Node from the pinned image.
COPY --from=node /usr/local/bin/node /usr/local/bin/node
RUN printf -- '--js-runtimes node\n' > /etc/yt-dlp.conf
COPY --from=build /opt/vt/bin/video-transcriber-mcp /usr/local/bin/video-transcriber-mcp
WORKDIR /data
ENTRYPOINT ["/usr/local/bin/video-transcriber-mcp", "--transport", "stdio"]
