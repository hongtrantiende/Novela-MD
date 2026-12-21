# Novela-MD3 → Novela-MD migration map

Baseline measured on 2026-12-21: Novela-MD3 `main` at `7e9ac3b`, with about
465,466 Kotlin/Java lines across `app`, `modules/book` and `modules/rhino`.
Novela-MD converts behaviour feature by feature; it does not transliterate
those lines.

## Acceptance rule for every slice

A slice is done only when it has code, automated tests or a reproducible
manual check, a build result, known limitations and a rollback path. “Looks
finished” is not acceptance.

## Slices

### 0. Foundation and source inspection — done

- Rust workspace, domain errors, BookSource model, validation, compatibility
  report and CLI.
- Acceptance: `cargo test --workspace`; CLI inspects the real 56-source set
  without losing unknown fields.

### 1. Source engine CLI — in progress

- HTTP/cookies/headers/rate limit.
- CSS and JSON rules, `&&`, `||`, `##`, URL normalisation.
- QuickJS with measured `java.*`/`Packages.*` compatibility.
- Five milestones per source: Search → Info → Toc → Content → Explore.
- Acceptance: the current 56-source set is run through all five milestones;
  every non-pass is classified with evidence as source/rule failure,
  login/VIP, Cloudflare, dead domain, unsupported host API or engine gap.
  NVS1 sources are decrypted only from a host-supplied environment key.

### 2. Android Material 3 spike

- Kotlin/Compose Material 3 shell calling Rust through UniFFI.
- HTTPS, SQLite, HTML parse and QuickJS proof on a real arm64 phone.
- Acceptance: APK/`.so` size, startup and frame behaviour measured.

### 3. Text-novel MVP

- Bookshelf, Explore, Search, Book Info, Toc, Reader, Sources, Settings.
- Import sources, cache chapters, save progress.
- Acceptance: daily reading works without Novela-MD3 fallback for text novels.

### 4. Login and WebView

- `loginUi`, `loginUrl`, `loginCheckJs`, cookie jar, verification WebView,
  source health checks and multi-chapter download.
- Acceptance: login-required sources are distinguishable from broken rules.

### 5. Comics, RSS, audio and video

- One media type at a time, each with its own playback/reader acceptance.
- Video must prove stream playback on a real device before it is advertised.

### 6. TTS, backup, Web Server and release

- HttpTTS/local TTS integration, backup/restore, authenticated Web Server,
  signing through CI secrets and release automation.
- Acceptance: no secrets in repo; Web Server rejects unauthenticated writes.

## Explicitly not migrated

- Five theme engines and their branching component layer.
- Liquid Glass/full-screen backdrop blur.
- Dead legacy screens and frozen architecture debt.
- Signing material or private configuration from Novela-MD3.
