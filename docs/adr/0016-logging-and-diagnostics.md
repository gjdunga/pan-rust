# Logging and diagnostics

We use the `tracing` crate family (`tracing`, `tracing-subscriber`, `tracing-appender`) as the one logging interface. It is pure Rust and works on Linux and Windows.

## Log files

Logs go to a `logs` folder under the app data directory: `~/.local/share/pan-rs/logs` on Linux and `%LOCALAPPDATA%\pan-rs\logs` on Windows. The file rolls each day. Keep 7 days of files; delete older files at startup. The CLI also writes to stderr when a terminal is attached.

## Level and switch

The default level is `info`. Levels are `error`, `warn`, `info`, `debug`, and `trace`. Users set the level in `config.toml` and GUI settings; the CLI takes `--log-level`. `PAN_RS_LOG` overrides the setting for one run.

`logging_enabled = true` lives in `config.toml` and GUI settings. The GUI switch takes effect at once, with no restart. When it is off, no new lines go to the file or stderr. Old files stay, and the 7-day cleanup still runs at startup. `PAN_RS_LOG` still overrides it for one run.

## Content and redaction

Never log passwords, key passphrases, or full Article bodies in the main log. Log app start and stop, config path, connection open and close, task start and stop, and cancellation. Log NNTP commands and responses at `debug`; redact the `AUTHINFO PASS` value. Log SQLite and decode errors with enough detail to find the cause. At `trace`, log full protocol lines with secrets still redacted.

When parse or decode fails on an Article body, write the raw body bytes to a separate file in the logs folder: `logs/failed-<timestamp>-<message-id>.bin`. Cap the file at 10 MiB and note in the log when it is cut short. Log the error and the file path at `error`; do not put the body bytes in the main log.

## Diagnosis

The GUI has a Logs view under Help. It shows recent lines from the current log file and has a button to open the log folder. A panic hook logs the panic message, file, line, and backtrace before exit. The CLI prints errors to stderr.
