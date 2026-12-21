# Architecture

## Decision

Novela-MD uses a **Rust core + Kotlin/Compose Material 3 shell**.

Rust owns portable, performance-sensitive and testable behaviour. Kotlin owns
Android platform integration. Compose owns presentation only; screens do not
call HTTP, SQLite or source rules directly.

```text
Compose Material 3 UI
        |
Kotlin ViewModels / Android callbacks
        |
UniFFI bridge
        |
Rust core
  source engine | HTTP/cookies | HTML/JSON/XPath | QuickJS compat
  crypto        | SQLite       | cache/search     | reader state
```

## Crate plan

- `novela-core`: domain types, errors, reading state.
- `novela-source`: BookSource model and compatibility analysis.
- `novela-engine`: HTTP/cookies/headers/rate limits, HTML/CSS, JSONPath,
  XPath-subset and regex rules, QuickJS sandbox plus `java.*`, `source.*`,
  `cookie.*`, `cache.*` and measured `Packages.*` compatibility, crypto and
  five-milestone source orchestration. It stays one crate until a real
  boundary needs splitting.
- `novela-store`: SQLite schema, migrations, cache and progress.
- `novela-reader`: chapter pagination/position and content normalisation.
- `novela-cli`: source inspection and five-milestone source health checks.

Only crates with real code are added. Empty architecture crates are avoided.

## Source compatibility rules

1. Support `searchUrl`, JSON-array `exploreUrl`, `{{key}}` and `{{page}}`.
2. Support CSS, JSONPath, `&&`, `||`, replace regex `##`, `@js:`, `<js>` and
   `jsLib` in that order of measured source usage.
3. Normalise relative `bookUrl` and `chapterUrl` to absolute URLs.
4. Classify failures as dead source, rule error, login/VIP, Cloudflare,
   unsupported API or engine error.
5. Sandbox source JavaScript by time, memory and request budget. No raw file
   system, process, socket or reflection access.
6. Never log passwords, tokens, cookies or login info.
7. `NVS1:` encrypted source fields require a host-supplied `NVS1_KEY_HEX`
   environment value; the key and decrypted source plaintext are not stored
   in this public repository or health reports.
8. `java.evalWebView` is a host capability: Android supplies a real
   WebView; the CLI supplies a sandboxed QuickJS window/document shim that
   only covers self-contained scripts and fails loudly for real DOM work.

## Android shell rules

- Material 3 only in the first product track.
- Dynamic colour, light/dark; AMOLED after MVP.
- No Liquid Glass, no full-screen backdrop sampling, no five theme engines.
- Lazy lists use stable keys and light items.
- Reader starts with vertical scrolling; horizontal paging only after frame
  measurements justify it.
- WebView, TTS, media, notifications, file picker and Keystore stay Kotlin.

## Security rules

- This repository is public: no signing secrets or private configuration.
- Web Server requires pairing-token authentication, restricted Origin and
  separate read/write permissions.
- Login/cookie material is encrypted with Android Keystore; Rust receives it
  only in memory for the request that needs it.
