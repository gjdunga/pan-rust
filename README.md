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
- `pan_core::binary` — yEnc and uuencode decode, multipart assembly, CRC32 check.
- `pan_core::cache` — SQLite cache with migrations, cancel rollback, read state, jobs, and a writer thread (ADR 0006, ADR 0007).
- `pan_core::config` — `Config`, `ServerConfig`, `TlsMode`, `LogLevel`, `Preferences`, `AppPaths` (ADR 0004, ADR 0015, ADR 0016).
- `pan_core::connection` — per-Server Connection Limit gate with cancellable connection tasks (ADR 0006, ADR 0015).
- `pan_core::connection_limit` — `ConnectionLimit` (ADR 0015).
- `pan_core::headers` — `Header` and `Headers` (parse, unfold, case-insensitive lookup).
- `pan_core::import` — one-time Pan `~/.pan2` profile import without passwords (ADR 0004).
- `pan_core::message_id` — `MessageId` with validation.
- `pan_core::mime` — MIME transfer decoding, charset conversion, and multipart split.
- `pan_core::logging` — daily log files, log switch and level, secret redaction, failed Article body capture, recent log lines, and panic hook (ADR 0016).
- `pan_core::newsgroup` — `NewsgroupName` with validation.
- `pan_core::nntp` — async NNTP client with plain TCP, TLS, STARTTLS, AUTHINFO, headers, bodies, XOVER, and posting (ADR 0003).
- `pan_core::nntp_test_config` — safe parser for the ignored `test-nntp.csv` network test settings.
- `pan_core::numbers` — newsrc range set, `mark_one`, `mark_range`, `mark_str`, `to_string`, `clip` (from `pan/usenet-utils/numbers.*`).
- `pan_core::nzb` — NZB parsing and export stubs (ADR 0010, issue #2).
- `pan_core::par2` — PAR2 verify, repair, auto-check, and create with `par2rs` (ADR 0017).
- `pan_core::pgp` — OpenPGP sign, verify, encrypt, decrypt, profile keys, and keyring passphrases (ADR 0008, ADR 0018).
- `pan_core::scoring` — slrn score file parser, article filters, rules, and watch/ignore thread scoring.
- `pan_core::xref` — `Xref` targets, `Xref:` header parsing, lookup and removal (from `pan/data/xref.*`).

Tests include cases from Pan's C++ test suites (`numbers-test.cc`, `xref-test.cc`, `scorefile-test.cc`).

## Not ported yet

- NNTP task queue and data layer (`pan/tasks`, `pan/data-impl`).
- CLI commands beyond `numbers` and `xref`.
- GUI (`pan/gui`).

## Build and test

```sh
cargo test
cargo run -p pan-cli -- numbers "1-20,100"
cargo run -p pan-cli -- xref srv "Xref: news.example.org comp.lang.rust:1234"
```

## License

GPL-2.0-or-later, same as Pan.
