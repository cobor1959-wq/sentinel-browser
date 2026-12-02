# Sentinel MCP VM: Files (official MCP filesystem server, MIT).
# Offline: runs under sentinel-offline, so it has no network at all.
# It sees only /workspace, which the launcher binds to ~/SentinelWorkspace.
FROM node:24-bookworm-slim@sha256:f3690d9da7fcdea20facb2f14f08cbd0f6e442164d8b4bae44f11e850597b48f
WORKDIR /opt/server
COPY package.json package-lock.json ./
RUN npm ci --omit=dev --ignore-scripts && npm cache clean --force
COPY sentinel-offline /usr/local/bin/sentinel-offline
RUN mkdir -p /workspace
ENTRYPOINT ["/usr/local/bin/sentinel-offline", "node", "/opt/server/node_modules/@modelcontextprotocol/server-filesystem/dist/index.js", "/workspace"]
