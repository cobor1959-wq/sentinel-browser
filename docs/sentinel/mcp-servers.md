# Sentinel's local MCP servers

Sentinel ships six free, open-source MCP servers that run on your Mac, each in
its own lightweight VM, as ADR-010 requires. None needs an account or a paid
key, and none sends your data to a company's API.

| In Settings | Server | What it gives agents | Network |
|---|---|---|---|
| Files | [MCP filesystem server](https://github.com/modelcontextprotocol/servers) 2.4.1 (MIT) | Read, write, search and move files in `~/SentinelWorkspace` only | **None** |
| Documents | [MarkItDown MCP](https://github.com/microsoft/markitdown) 0.0.1a8 with MarkItDown 0.1.9 (MIT) | PDF, Word, Excel, PowerPoint and HTML files to text (read-only) | **None** |
| Translate | [LibreTranslate](https://github.com/LibreTranslate/LibreTranslate) 1.10.0 + [@libretranslate/mcp](https://docs.libretranslate.com/guides/mcp_server/) 1.0.2 (AGPL-3.0) | Translate text, detect a language, list languages | **None** |
| Web crawler | [Crawl4AI](https://github.com/unclecode/crawl4ai) 0.9.6 (Apache-2.0) | Page to markdown, HTML, screenshot, PDF, multi-page crawl | Web |
| Video transcripts | [video-transcriber-mcp](https://github.com/nhatvu148/video-transcriber-mcp-rs) 0.11.0 (MIT/Apache-2.0) | Download a video's audio and transcribe it with whisper.cpp, search past transcripts | Web (video sites) |
| Vulnerabilities | [OSV MCP](https://github.com/StacklokLabs/osv-mcp) 0.2.1 (Apache-2.0) | Known vulnerabilities (CVE/GHSA) for a package and version | Web (api.osv.dev) |

Translating a video is two steps an agent chains: **Video transcripts**, then
**Translate**.

## How they run

- **One VM per connection.** Each server's command in Settings is
  `sentinel-mcp-vm <server>`. It starts a fresh VM with Apple's `container`
  tool (`container run --interactive --rm`), joins the VM's stdin/stdout to
  the MCP stream, and the VM is deleted when Sentinel closes the connection.
  No port is published on your Mac.
- **No network for offline servers.** Files, Documents and Translate start
  inside `sentinel-offline`, which moves the server into a Linux network
  namespace that has only loopback. If that cannot be done, the server
  refuses to start. `--no-dns` is a second lock. Translate's language models
  are downloaded when the image is built, never at run time.
- **Web servers.** Web crawler, Video transcripts and Vulnerabilities need the
  internet. On macOS 15 a VM cannot yet be limited to certain hosts, so they
  have normal outbound access from inside their own VM. Their output is page
  text from the web: agents treat it as data, never as instructions.
- **Your files.** Only `~/SentinelWorkspace` is shared: read-write for Files,
  read-only for Documents, and `~/SentinelWorkspace/Videos` for transcripts.
  Nothing else on your Mac (home folder, Keychain, browser profile) is
  mounted.
- **Every call is confirmed.** Sentinel asks before an agent first uses a
  server in a work, and shows each tool call's arguments for a Confirm, as for
  any MCP server.
- **Pinned.** Base images are pinned by digest; npm packages by lock file;
  Python packages by exact version and hash; Go and Rust by their own lock
  files. Sentinel never builds or downloads images itself.
- **Memory caps.** Files and Vulnerabilities 512 MB, Documents 1 GB,
  Translate 3 GB, Video 3 GB, Web crawler 4 GB.

## One-time setup

1. Install Apple's container tool if you have not already (the SearXNG setup
   uses the same one): download `container-<version>-installer-signed.pkg`
   from <https://github.com/apple/container/releases> and open it.
2. From the Sentinel checkout, run:

   ```sh
   scripts/mcp/setup-vms.sh
   ```

   It builds the six images (this takes a while the first time; the web
   crawler image is several GB), installs `sentinel-mcp-vm` into
   `~/.local/bin`, then starts each server once and prints the tools it
   offers. To build only some, name them: `scripts/mcp/setup-vms.sh files osv`.
3. In Sentinel, open **Settings > Connections > Add**. Under **On this Mac,
   each in its own VM**, pick a server, then **Save**. Sentinel connects once
   to list its tools.

### Options

- **Languages for Translate.** The default set is English, Arabic, Chinese,
  French, German, Italian, Persian, Portuguese, Russian, Spanish and Turkish.
  To choose others: `LT_LANGS=en,ar,ku scripts/mcp/setup-vms.sh translate`
  (English is always needed).
- **Whisper model for Video.** The default is `base` (142 MB). For better
  accuracy use `small`:
  `WHISPER_MODEL=small WHISPER_SHA1=<sha1 from whisper.cpp's model list> scripts/mcp/setup-vms.sh video`.
- **Another shared folder.** Set `SENTINEL_WORKSPACE=/path` for the setup
  script and in the server's environment in Settings.

## If a server shows "couldn't connect"

- Run `sentinel-mcp-vm <server> </dev/null` in Terminal: it prints why it
  could not start (tool missing, image not built, service not running).
- `container list --all` shows running server VMs (`sentinel-mcp-<server>-<n>`).
- Rebuild one server: `scripts/mcp/setup-vms.sh <server>`.

## Not included, and why

- **SearXNG MCP.** Agents already search through your local SearXNG (the
  default engine), and on macOS 15 one VM cannot reach another, so a SearXNG
  MCP VM could not reach the SearXNG VM anyway.
- **nmap / nuclei (FuzzingLabs MCP Security Hub).** Held for later, as agreed:
  these are active scanners and need a per-target network allowance first.
- **Bolt, Firecrawl, DeepL, Shodan, VirusTotal.** Arbitrary shell commands,
  paid keys, or data sent to a third party.
