# SearXNG as Sentinel's search engine

Sentinel's default search engine is a local [SearXNG](https://github.com/cobor1959-wq/searxng)
running in its own lightweight VM on your Mac. Every tab, the New Tab field and
the launcher search with it unless you pick another engine in
**Settings > Search**, or use the `sx` / `!sx` shortcut for one search.

## How it runs

- **Its own VM.** Sentinel uses Apple's [`container`](https://github.com/apple/container)
  tool, which runs each container in a separate lightweight VM (Apple
  silicon; supported on macOS 26, runs with networking limits on macOS 15). SearXNG never runs inside the browser process.
- **Loopback only.** The VM's port is published on `127.0.0.1:8888` and
  nowhere else. The browser reaches it at `http://127.0.0.1:8888/`, the one
  plain-HTTP search origin Sentinel accepts.
- **Nothing from the host.** No folders, sockets or credentials are mounted
  into the VM. Memory is capped at 1 GB and CPUs at 2.
- **Internet access.** The VM itself can reach the internet, because asking
  other search engines is SearXNG's job. Your queries leave the Mac from the
  VM, not from the browser.
- **Lifecycle.** While SearXNG is the chosen engine, Sentinel checks every 10
  seconds that it answers and starts the VM if not. When you choose another
  engine, or quit Sentinel, it stops the VM it started.
- **No build at runtime.** Sentinel never builds or downloads the image. You
  build it once with the setup script, so the third-party code it runs is the
  revision of your fork you chose.

## One-time setup

1. Install Apple's container tool: download
   `container-<version>-installer-signed.pkg` from
   <https://github.com/apple/container/releases> and open it.
2. From the Sentinel checkout, run:

   ```sh
   scripts/searxng/setup-vm.sh
   ```

   It clones your fork into `~/Library/Application Support/Sentinel/searxng-src`,
   builds the image `sentinel-searxng:local`, and tries it once. To build a
   checkout you already have, set `SEARXNG_SRC=/path/to/searxng`. To pin a
   revision, set `SEARXNG_REF=<commit>`.
3. Quit and reopen Sentinel.

Run the script again whenever you change your fork.

## If search shows "can't connect"

- `container list --all` shows whether `sentinel-searxng` is running.
- `container logs sentinel-searxng` shows SearXNG's own log.
- Sentinel's diagnostics log lines starting `searxng-vm:` say why it could
  not start (tool missing, image not built, or the start command's error).

## Interim limits

- The VM is managed through Apple's `container` command-line tool, not yet
  through Sentinel's own per-agent VM helper (the Swift Containerization
  helper from the handoff). When that helper lands, SearXNG moves onto it
  with no change on the browser side.
- Agents that search (the Work feature) also use your chosen engine, so they
  search through SearXNG too.
- An existing profile that had customised its search shortcuts keeps its
  saved list, which has no `sx` shortcut; SearXNG is still selectable as the
  engine.
