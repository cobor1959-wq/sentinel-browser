# Sentinel MCP VM: Translate. LibreTranslate (AGPL-3.0) with its official
# MCP server (@libretranslate/mcp, AGPL-3.0) in one VM.
# Language models are downloaded at build time; at run time the whole VM
# runs under sentinel-offline, so no text ever leaves your Mac.
FROM node:24-bookworm-slim@sha256:f3690d9da7fcdea20facb2f14f08cbd0f6e442164d8b4bae44f11e850597b48f AS node
WORKDIR /opt/mcp
COPY package.json package-lock.json ./
RUN npm ci --omit=dev --ignore-scripts && npm cache clean --force

FROM libretranslate/libretranslate:v1.10.0@sha256:6cf78d417741c979a12ba4f9731284b1e66066dc090c8c810174a442e0926ba2
# Languages to install, as ISO codes; English is always needed.
ARG LT_LANGS=en,ar,de,es,fa,fr,it,pt,ru,tr,zh
USER root
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /opt/mcp /opt/mcp
USER libretranslate
RUN ./venv/bin/python scripts/install_models.py --load_only_lang_codes "$LT_LANGS"
USER root
ENV LT_LANGS=${LT_LANGS} HOME=/home/libretranslate
COPY sentinel-offline /usr/local/bin/sentinel-offline
COPY entrypoint.sh /usr/local/bin/entrypoint.sh
ENTRYPOINT ["/usr/local/bin/sentinel-offline", "/usr/local/bin/entrypoint.sh"]
