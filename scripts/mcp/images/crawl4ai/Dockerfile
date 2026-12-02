# Sentinel MCP VM: Crawl4AI (Apache-2.0). Crawls and scrapes pages into
# clean markdown with its own headless browser. Needs network to the sites
# it crawls. Its server binds the VM's own loopback only (no API token is
# set), and mcp-proxy (MIT) bridges its MCP endpoint to stdio, so nothing
# is published to your Mac. Hooks stay disabled (the image default).
FROM unclecode/crawl4ai:0.9.6@sha256:4603d7c4d69769673dfa1214fa9abbcac2a874d4d9af07d784782af528b65c68
USER root
COPY requirements.txt /tmp/requirements.txt
RUN python3 -m venv /opt/bridge \
 && /opt/bridge/bin/pip install --no-cache-dir --require-hashes --only-binary=:all: -r /tmp/requirements.txt \
 && rm /tmp/requirements.txt
COPY entrypoint.sh /usr/local/bin/sentinel-entrypoint.sh
ENV CRAWL4AI_HOOKS_ENABLED=false
USER appuser
ENTRYPOINT ["/usr/local/bin/sentinel-entrypoint.sh"]
