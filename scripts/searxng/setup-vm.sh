#!/usr/bin/env bash
# One-time setup for Sentinel's local SearXNG search engine.
#
# Builds a container image from your SearXNG fork with Apple's `container`
# tool. Sentinel then starts that image in its own lightweight VM whenever
# SearXNG is the search engine, published on 127.0.0.1:8888 only.
#
# Run it again to rebuild after you change your fork.
#
# Usage:
#   scripts/searxng/setup-vm.sh            # clone or update the fork, then build
#   SEARXNG_SRC=~/code/searxng scripts/searxng/setup-vm.sh   # build an existing checkout
#   SEARXNG_REF=<commit or branch> scripts/searxng/setup-vm.sh   # build a pinned revision
set -euo pipefail

REPO_URL="${SEARXNG_REPO:-https://github.com/cobor1959-wq/searxng.git}"
REF="${SEARXNG_REF:-master}"
SRC="${SEARXNG_SRC:-$HOME/Library/Application Support/Sentinel/searxng-src}"
IMAGE="sentinel-searxng:local"
CONTAINER_NAME="sentinel-searxng"

say() { printf '\n==> %s\n' "$*"; }
die() { printf '\nError: %s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = "Darwin" ] || die "this script is for macOS."
[ "$(uname -m)" = "arm64" ] || die "Apple's container tool needs an Apple silicon Mac."
major="$(sw_vers -productVersion | cut -d. -f1)"
[ "$major" -ge 15 ] || die "macOS 15 or later is needed (you have $(sw_vers -productVersion))."
if [ "$major" -lt 26 ]; then
  echo "Note: Apple supports its container tool on macOS 26. On macOS $major it runs with"
  echo "networking limits, so this script checks at the end that SearXNG answers."
fi

CLI=""
for candidate in /usr/local/bin/container /opt/homebrew/bin/container; do
  if [ -x "$candidate" ]; then CLI="$candidate"; break; fi
done
if [ -z "$CLI" ]; then
  die "Apple's container tool is not installed.
  Download the signed installer (container-<version>-installer-signed.pkg) from
  https://github.com/apple/container/releases, open it, then run this script again."
fi
say "Using $("$CLI" --version 2>/dev/null || echo "$CLI")"

say "Starting the container service (the first time it may ask to install a Linux kernel: answer Y)"
"$CLI" system start

if [ -n "${SEARXNG_SRC:-}" ]; then
  [ -d "$SRC/.git" ] || die "SEARXNG_SRC=$SRC is not a git checkout."
  say "Building your checkout at $SRC"
else
  if [ -d "$SRC/.git" ]; then
    say "Updating $SRC"
    git -C "$SRC" fetch --quiet origin
  else
    say "Cloning $REPO_URL into $SRC"
    mkdir -p "$(dirname "$SRC")"
    git clone --quiet "$REPO_URL" "$SRC"
  fi
  git -C "$SRC" checkout --quiet --detach "origin/$REF" 2>/dev/null \
    || git -C "$SRC" checkout --quiet --detach "$REF"
fi
REVISION="$(git -C "$SRC" rev-parse HEAD)"
say "SearXNG revision $REVISION"

# The image copies searx/version_frozen.py, which SearXNG's own build makes
# with Python and its dependencies. Write the same file here instead.
COMMITTED="$(git -C "$SRC" show -s --format=%cd --date=format:%Y.%m.%d)"
SHORT="$(git -C "$SRC" rev-parse --short=7 HEAD)"
cat > "$SRC/searx/version_frozen.py" <<EOF
# SPDX-License-Identifier: AGPL-3.0-or-later
# pylint: disable=missing-module-docstring
# this file is generated automatically by Sentinel's setup-vm.sh

VERSION_STRING = "$COMMITTED+$SHORT"
VERSION_TAG = "$COMMITTED-$SHORT"
DOCKER_TAG = "$COMMITTED-$SHORT"
GIT_URL = "$REPO_URL"
GIT_BRANCH = "$REF"
EOF

# Build from a small staged copy in a path without spaces, with the Dockerfile
# at its root. Building the checkout in place ("Application Support", Dockerfile
# in container/) failed with "changes out of order" and an empty Dockerfile
# transfer. The image needs only these files.
STAGE="$(mktemp -d /tmp/sentinel-searxng-build.XXXXXX)"
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$STAGE/container"
cp "$SRC/requirements.txt" "$SRC/requirements-server.txt" "$STAGE/"
cp -R "$SRC/searx" "$STAGE/searx"
find "$STAGE/searx" -name __pycache__ -type d -prune -exec rm -rf {} +
cp "$SRC/container/entrypoint.sh" "$SRC/container/settings.template.yml" "$STAGE/container/"
cp "$SRC/container/Dockerfile" "$STAGE/Dockerfile"

say "Building $IMAGE (this takes a few minutes the first time)"
(
  cd "$STAGE"
  "$CLI" build \
    --tag "$IMAGE" \
    --file Dockerfile \
    --build-arg "CREATED=$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
    --build-arg "VERSION=$COMMITTED-$SHORT" \
    --build-arg "VCS_URL=$REPO_URL" \
    --build-arg "VCS_REVISION=$REVISION" \
    .
)

say "Trying it once"
"$CLI" delete --force "$CONTAINER_NAME" >/dev/null 2>&1 || true
"$CLI" run --detach --rm --name "$CONTAINER_NAME" \
  --publish 127.0.0.1:8888:8080 --memory 1G --cpus 2 "$IMAGE" >/dev/null
ok=""
for _ in $(seq 1 30); do
  if curl -fsS --max-time 2 "http://127.0.0.1:8888/healthz" >/dev/null 2>&1 \
    || curl -fsS --max-time 2 "http://127.0.0.1:8888/" >/dev/null 2>&1; then
    ok=1; break
  fi
  sleep 2
done
"$CLI" stop "$CONTAINER_NAME" >/dev/null 2>&1 || true
[ -n "$ok" ] || die "SearXNG did not answer on 127.0.0.1:8888. See: $CLI logs $CONTAINER_NAME"

say "Done. SearXNG $REVISION is ready."
echo "Sentinel starts it in its own VM when SearXNG is your search engine (the default)."
echo "Quit and reopen Sentinel to use it."
