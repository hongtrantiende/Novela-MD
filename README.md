# Novela-MD

Novela-MD is the clean-room rewrite track for Novela: a Rust core with a thin
Kotlin/Jetpack Compose Material 3 Android shell.

The goal is not to translate Novela-MD3 line by line. The goal is to preserve
the behaviour users rely on—Legado/Novela sources, bookshelf, explore, search,
book details, table of contents, reader, downloads, login/WebView, comics,
audio, video, TTS, backup and Web Server—while dropping the accumulated
multi-theme, blur/backdrop and legacy architecture debt.

## Architecture

- **Rust core:** source engine, HTTP, HTML/JSON/XPath parsing, JavaScript
  compatibility layer, crypto, cache, SQLite, search/explore/info/toc/content.
- **Kotlin/Compose Material 3:** one theme system, navigation, reader surface,
  Android lifecycle, WebView, TTS/media, notifications and file pickers.
- **Bridge:** UniFFI, with explicit callbacks for Android-only capabilities.
- **Errors:** network, HTTP status, parse rule, JS runtime, login required,
  VIP required, Cloudflare, unsupported API and cancelled are distinct states.
  Unsupported Legado APIs must fail loudly, never as silent empty results.

See [`docs/architecture.md`](docs/architecture.md) and
[`docs/migration-map.md`](docs/migration-map.md).

## Current slice

The first committed slice is the Rust workspace foundation:

- `novela-core`: shared domain types and error taxonomy.
- `novela-source`: tolerant Legado/Novela `BookSource` model, unknown-field
  preservation, explore-tab parsing, `{{key}}`/`{{page}}` rendering,
  validation and compatibility analysis.
- `novela-cli`: inspect one source JSON file or an array of sources.

```bash
cargo test --workspace
cargo run -p novela-cli -- inspect path/to/sources.json
```

## Non-goals for the first slices

- No five theme engines.
- No Liquid Glass or full-screen backdrop blur.
- No copying signing secrets, keystores or private configuration from
  Novela-MD3 into this public repository.
- No full UI before the source engine passes representative source tests.

## Licence

GPL-3.0-only. See [`LICENSE`](LICENSE).
