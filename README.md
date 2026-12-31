# pan-rs

Rust port of the GNOME Pan Usenet newsreader, targeting Windows and Linux.

## Layout

- `crates/pan-core/` — portable Rust library: core data types, networking, config, cache, and import.
- `crates/pan-cli/` — `pan-rs` command line tool.
- Upstream GNOME Pan C/C++ source is kept locally in `src/` for reference only. It is not tracked by this repo.

## Build order

We build the app in four phases, in this order. Each phase goes through tickets and has unit and integration tests that run and pass before the next phase starts.

1. Core — data types, MIME and binary decode, config, SQLite cache, Pan profile import, NZB and PAR2 engines, scoring and filter rules, PGP, logging and diagnostics.
2. Network — Tokio NNTP client, TLS, connection tasks, cancellation.
3. CLI — `pan-rs` commands that use the core and network layers.
4. Shell — egui desktop app with snapshots and Cancel/Stop.

## First release scope

Full Pan feature parity, plus **PAR2** verify and repair and **NZB** download jobs. That includes PGP, spellcheck, notifications, embedded HTML, custom actions, multiple instances, and logging with debug diagnostics. Each **Server** has a **Connection Limit** to match the provider plan. See `docs/adr/0009-first-release-scope.md`, `docs/adr/0015-per-server-connection-limit.md`, and `docs/adr/0016-logging-and-diagnostics.md`.

## Future work

- Evaluate a pure-Rust SQLite replacement in a later version (issue #1).
- NZB export to SABnzbd and NZBGet in a later version (issue #2). Stubs go in the NZB module.
- Explore Flatpak packaging for Linux (issue #3).

## Testing

Copy `test-nntp.example.csv` to `test-nntp.csv` and fill in one NNTP server. `test-nntp.csv` is ignored by git. Network integration tests read that one file and skip when it is missing. Read tests need `group`. Posting tests also need `allow_post=1` and `post_group`.

## Packaging

Phase 4 builds release files on GitHub Actions for Linux and Windows.

- Linux: `.tar.gz`, AppImage, and `.deb`.
- Windows: `.zip` and NSIS installer.
- Flatpak: check feasibility in issue #3 before we decide.

## Ported so far

- `pan_core::article` — `Article` (Message-ID, headers, body bytes).
- `pan_core::article_number` — `ArticleNumber` and `ArticleCount` (from `pan/general/article_number.*`).
- `pan_core::config` — `Config`, `ServerConfig`, `TlsMode`, `LogLevel`, `Preferences`, `AppPaths` (ADR 0004, ADR 0015, ADR 0016).
- `pan_core::connection_limit` — `ConnectionLimit` (ADR 0015).
- `pan_core::headers` — `Header` and `Headers` (parse, unfold, case-insensitive lookup).
- `pan_core::message_id` — `MessageId` with validation.
- `pan_core::logging` — daily log files, log switch and level, secret redaction, failed Article body capture, recent log lines, and panic hook (ADR 0016).
- `pan_core::newsgroup` — `NewsgroupName` with validation.
- `pan_core::numbers` — newsrc range set, `mark_one`, `mark_range`, `mark_str`, `to_string`, `clip` (from `pan/usenet-utils/numbers.*`).
- `pan_core::xref` — `Xref` targets, `Xref:` header parsing, lookup and removal (from `pan/data/xref.*`).

Tests are copied from Pan's C++ test suites (`numbers-test.cc`, `xref-test.cc`).

## Not ported yet

- NNTP client and server config (`pan/tasks`, `pan/data-impl`).
- MIME, uuencode, yEnc decoding (`pan/usenet-utils/mime-utils.cc`, `pan/tasks/decoder.cc`).
- GUI (`pan/gui`).

## Build and test

```sh
cargo test
cargo run -p pan-cli -- numbers "1-20,100"
cargo run -p pan-cli -- xref srv "Xref: news.example.org comp.lang.rust:1234"
```

## License

GPL-2.0-or-later, same as Pan.
