# Sentinel's local MCP servers

Sentinel can run MCP servers on your Mac, each in its own lightweight VM, as
ADR-010 requires. It ships one: Files. The same pattern (an image under
`scripts/mcp/images/<server>`, a line in `sentinel-mcp-vm`, a preset in
Settings) is how more are added later.

| In Settings | Server | What it gives agents | Network |
|---|---|---|---|
| Files | [MCP filesystem server](https://github.com/modelcontextprotocol/servers) 2.4.1 (MIT) | Read, write, search and move files in `~/SentinelWorkspace` only | **None** |

## How they run

- **One VM per connection.** Each server's command in Settings is
  `sentinel-mcp-vm <server>`. It starts a fresh VM with Apple's `container`
  tool (`container run --interactive --rm`), joins the VM's stdin/stdout to
  the MCP stream, and the VM is deleted when Sentinel closes the connection.
  No port is published on your Mac.
- **No network.** Files starts inside `sentinel-offline`, which moves the
  server into a Linux network namespace that has only loopback. If that cannot be done, the server
  refuses to start. `--no-dns` is a second lock.
- **Your files.** Only `~/SentinelWorkspace` is shared: read-write, for Files.
  Nothing else on your Mac (home folder, Keychain, browser profile) is
  mounted.
- **Every call is confirmed.** Sentinel asks before an agent first uses a
  server in a work, and shows each tool call's arguments for a Confirm, as for
  any MCP server.
- **Pinned.** The base image is pinned by digest and npm packages by lock
  file. Sentinel never builds or downloads images itself.
- **Memory caps.** Files 512 MB.

## One-time setup

1. Install Apple's container tool if you have not already (the SearXNG setup
   uses the same one): download `container-<version>-installer-signed.pkg`
   from <https://github.com/apple/container/releases> and open it.
2. From the Sentinel checkout, run:

   ```sh
   scripts/mcp/setup-vms.sh
   ```

   It builds the image, installs `sentinel-mcp-vm` into
   `~/.local/bin`, then starts the server once and prints the tools it
   offers.
3. In Sentinel, open **Settings > Connections > Add**. Under **On this Mac,
   each in its own VM**, pick a server, then **Save**. Sentinel connects once
   to list its tools.

### Options

- **Another shared folder.** Set `SENTINEL_WORKSPACE=/path` for the setup
  script and in the server's environment in Settings.

## If a server shows "couldn't connect"

- Run `sentinel-mcp-vm <server> </dev/null` in Terminal: it prints why it
  could not start (tool missing, image not built, service not running).
- `container list --all` shows running server VMs (`sentinel-mcp-<server>-<n>`).
- Rebuild one server: `scripts/mcp/setup-vms.sh <server>`.

## Not included, and why

- **Web crawler (Crawl4AI), Video transcripts (whisper.cpp), Translate
  (LibreTranslate), Documents (MarkItDown) and Vulnerabilities (OSV).** Built
  and pinned in PR #17's first commit, then dropped: these services are freely
  available online and are heavy to run locally. They can be brought back from
  that commit.
- **SearXNG MCP.** Agents already search through your local SearXNG (the
  default engine), and on macOS 15 one VM cannot reach another, so a SearXNG
  MCP VM could not reach the SearXNG VM anyway.
- **nmap / nuclei (FuzzingLabs MCP Security Hub).** Held for later, as agreed:
  these are active scanners and need a per-target network allowance first.
- **Bolt, Firecrawl, DeepL, Shodan, VirusTotal.** Arbitrary shell commands,
  paid keys, or data sent to a third party.
