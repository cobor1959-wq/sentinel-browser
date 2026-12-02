<p align="center">
  <img src=".github/assets/logo.png" width="112" height="112" alt="Sentinel" />
</p>

<h1 align="center">Sentinel</h1>

<p align="center">A private, security-first AI browser for macOS.</p>

Sentinel is a personal project. Its AI agents run behind a permission broker:
they get no files, no shell, no passwords and no direct network access. Every
sensitive step is checked against a typed policy, and every decision is
written to a tamper-evident audit log. Models run on this Mac through Ollama
by default (Local Only).

- Design and threat model: [docs/sentinel](docs/sentinel)
- Milestone 1, the research agent: [docs/sentinel/milestone-1.md](docs/sentinel/milestone-1.md)

## Build (macOS, Apple Silicon)

Needs Rust 1.95.0, Node 24.18 or newer, and pnpm 11.17.0.

```sh
pnpm install
cargo test -p sentinel-desktop --locked export_typescript_bindings
pnpm --dir desktop exec tauri build --bundles app
```

The app is written to `target/release/bundle/macos/Sentinel.app`. For the
research agent, install [Ollama](https://ollama.com) and pull a model, for
example `ollama pull llama3.2`.

## Licence

MPL-2.0, see [LICENSE](LICENSE). The bundled ad-block filter lists keep their
own licences, see [assets/blocker-seed/v1/NOTICE](assets/blocker-seed/v1/NOTICE).
