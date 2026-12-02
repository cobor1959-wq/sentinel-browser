#!/usr/bin/env bash
# One-time setup for Sentinel's local MCP servers (ADR-010).
#
# Builds one container image per server with Apple's `container` tool,
# installs the `sentinel-mcp-vm` launcher into ~/.local/bin, then starts each
# server once in its own VM and checks that it lists its tools. Every image
# is pinned: base images by digest, packages by exact version and hash.
#
# Usage:
#   scripts/mcp/setup-vms.sh                  # all six servers
#   scripts/mcp/setup-vms.sh files osv        # only these
#   LT_LANGS=en,ar,fr scripts/mcp/setup-vms.sh translate   # pick languages
#   WHISPER_MODEL=small WHISPER_SHA1=<sha1> scripts/mcp/setup-vms.sh video
#
# Run it again to rebuild after changing a server's files here.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ALL=(files markitdown translate osv crawl4ai video)
WORKSPACE="${SENTINEL_WORKSPACE:-$HOME/SentinelWorkspace}"
LAUNCHER_DIR="$HOME/.local/bin"

say() { printf '\n==> %s\n' "$*"; }
die() { printf '\nError: %s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = "Darwin" ] || die "this script is for macOS."
[ "$(uname -m)" = "arm64" ] || die "Apple's container tool needs an Apple silicon Mac."
major="$(sw_vers -productVersion | cut -d. -f1)"
[ "$major" -ge 15 ] || die "macOS 15 or later is needed (you have $(sw_vers -productVersion))."
command -v python3 >/dev/null || die "python3 is needed for the check (install Xcode's command line tools)."

CLI=""
for candidate in /usr/local/bin/container /opt/homebrew/bin/container; do
  if [ -x "$candidate" ]; then CLI="$candidate"; break; fi
done
[ -n "$CLI" ] || die "Apple's container tool is not installed.
  Download container-<version>-installer-signed.pkg from
  https://github.com/apple/container/releases, open it, then run this script again."
say "Using $("$CLI" --version 2>/dev/null || echo "$CLI")"

if [ "$#" -gt 0 ]; then servers=("$@"); else servers=("${ALL[@]}"); fi
for id in "${servers[@]}"; do
  [ -d "$HERE/images/$id" ] || die "unknown server '$id'. Use: ${ALL[*]}"
done

say "Starting the container service"
"$CLI" system start

say "Installing the launcher into $LAUNCHER_DIR"
mkdir -p "$LAUNCHER_DIR" "$WORKSPACE/Videos"
install -m 755 "$HERE/sentinel-mcp-vm" "$LAUNCHER_DIR/sentinel-mcp-vm"
echo "Shared folder for Files, MarkItDown and Video: $WORKSPACE"

build_args() {
  case "$1" in
    translate) [ -z "${LT_LANGS:-}" ] || printf '%s\n' --build-arg "LT_LANGS=$LT_LANGS" ;;
    video)
      [ -z "${WHISPER_MODEL:-}" ] || printf '%s\n' --build-arg "WHISPER_MODEL=$WHISPER_MODEL"
      [ -z "${WHISPER_SHA1:-}" ] || printf '%s\n' --build-arg "WHISPER_SHA1=$WHISPER_SHA1" ;;
  esac
}

check_seconds() {
  case "$1" in crawl4ai|translate) echo 300 ;; *) echo 120 ;; esac
}

ok=(); failed=()
for id in "${servers[@]}"; do
  say "Building sentinel-mcp-$id:local (the first build can take several minutes)"
  # Build from a staged copy in a path without spaces, Dockerfile at its root
  # (the same fix the SearXNG setup needed).
  stage="$(mktemp -d "/tmp/sentinel-mcp-$id.XXXXXX")"
  cp -R "$HERE/images/$id/." "$stage/"
  cp "$HERE/sentinel-offline" "$stage/sentinel-offline"
  args=()
  while IFS= read -r line; do [ -n "$line" ] && args+=("$line"); done < <(build_args "$id")
  if ! (cd "$stage" && "$CLI" build --tag "sentinel-mcp-$id:local" --file Dockerfile \
        ${args[@]+"${args[@]}"} .); then
    rm -rf "$stage"; failed+=("$id (build)"); continue
  fi
  rm -rf "$stage"

  say "Starting $id once in its own VM and listing its tools"
  if python3 "$HERE/smoke.py" "$(check_seconds "$id")" "$LAUNCHER_DIR/sentinel-mcp-vm" "$id"; then
    ok+=("$id")
  else
    failed+=("$id (check)")
  fi
done

say "Summary"
[ "${#ok[@]}" -eq 0 ] || echo "Ready:  ${ok[*]}"
if [ "${#failed[@]}" -gt 0 ]; then
  echo "Failed: ${failed[*]}"
  echo "If a build failed with 'read-only file system', restart the image builder and run again:"
  echo "  $CLI builder stop && $CLI builder delete && $CLI builder start --cpus 4 --memory 8G"
fi
case ":$PATH:" in
  *":$LAUNCHER_DIR:"*) ;;
  *) echo "Note: $LAUNCHER_DIR is not on your PATH. Sentinel still finds the launcher there." ;;
esac
echo "In Sentinel, open Settings > Connections > Add, pick a server under 'On this Mac', then Save."
[ "${#failed[@]}" -eq 0 ]
