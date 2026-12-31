//! Logging and diagnostics (ADR 0016).
//!
//! Logs go to daily rolling files under the app data `logs` folder. The log
//! switch and level can change at once through [`LogGuard`]. Secrets are never
//! logged; see [`redact_nntp_line`]. A failed Article body goes to a separate
//! file with a 10 MiB cap.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use tracing::Level;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::Layer;

use crate::config::{Config, LogLevel};

/// The maximum size of one failing Article body capture file.
pub const MAX_FAILED_BODY_BYTES: usize = 10 * 1024 * 1024;
/// The number of days of log files to keep.
pub const LOG_KEEP_DAYS: u64 = 7;
/// The file name prefix for daily log files.
pub const LOG_FILE_PREFIX: &str = "pan-rs.log";

/// The error for logging setup.
#[derive(Debug)]
pub enum LoggingError {
    Io(io::Error),
    Init(String),
}

impl std::fmt::Display for LoggingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoggingError::Io(err) => write!(f, "log I/O error: {err}"),
            LoggingError::Init(text) => write!(f, "cannot start logging: {text}"),
        }
    }
}

impl std::error::Error for LoggingError {}

struct LogState {
    enabled: AtomicBool,
    level: AtomicU8,
}

impl LogState {
    fn new(enabled: bool, level: LogLevel) -> Self {
        LogState {
            enabled: AtomicBool::new(enabled),
            level: AtomicU8::new(level_rank(level)),
        }
    }

    fn allows(&self, event_level: &Level) -> bool {
        if !self.enabled.load(Ordering::Relaxed) {
            return false;
        }
        let max = self.level.load(Ordering::Relaxed);
        event_rank(event_level) <= max
    }
}

fn level_rank(level: LogLevel) -> u8 {
    match level {
        LogLevel::Error => 0,
        LogLevel::Warn => 1,
        LogLevel::Info => 2,
        LogLevel::Debug => 3,
        LogLevel::Trace => 4,
    }
}

fn event_rank(level: &Level) -> u8 {
    if *level == Level::ERROR {
        0
    } else if *level == Level::WARN {
        1
    } else if *level == Level::INFO {
        2
    } else if *level == Level::DEBUG {
        3
    } else {
        4
    }
}

fn level_from_rank(rank: u8) -> LogLevel {
    match rank {
        0 => LogLevel::Error,
        1 => LogLevel::Warn,
        2 => LogLevel::Info,
        3 => LogLevel::Debug,
        _ => LogLevel::Trace,
    }
}

/// Handle to change the log switch and level at once, and to flush on drop.
pub struct LogGuard {
    _worker_guard: WorkerGuard,
    state: Arc<LogState>,
}

impl LogGuard {
    /// Turn new log lines on or off at once.
    pub fn set_enabled(&self, enabled: bool) {
        self.state.enabled.store(enabled, Ordering::Relaxed);
    }

    /// True when new log lines are written.
    pub fn is_enabled(&self) -> bool {
        self.state.enabled.load(Ordering::Relaxed)
    }

    /// Change the log level at once.
    pub fn set_level(&self, level: LogLevel) {
        self.state.level.store(level_rank(level), Ordering::Relaxed);
    }

    /// The current log level.
    pub fn level(&self) -> LogLevel {
        level_from_rank(self.state.level.load(Ordering::Relaxed))
    }
}

fn resolve_policy(
    config: &Config,
    cli_level: Option<LogLevel>,
    env_override: Option<&str>,
) -> (bool, LogLevel) {
    let fallback_level = cli_level.unwrap_or(config.log_level);
    if let Some(value) = env_override {
        let value = value.trim();
        if value.eq_ignore_ascii_case("off") {
            return (false, fallback_level);
        }
        if let Ok(level) = value.parse::<LogLevel>() {
            return (true, level);
        }
    }
    (
        config.logging_enabled || cli_level.is_some(),
        fallback_level,
    )
}

/// Start logging to daily files in `logs_dir`, and to stderr when `stderr` is
/// true. `env_override` is the value of `PAN_RS_LOG` when set. Old log files
/// are cleaned up at startup.
pub fn init_logging(
    logs_dir: &Path,
    config: &Config,
    cli_level: Option<LogLevel>,
    env_override: Option<&str>,
    stderr: bool,
) -> Result<LogGuard, LoggingError> {
    fs::create_dir_all(logs_dir).map_err(LoggingError::Io)?;
    let _ = cleanup_old_logs(logs_dir, LOG_KEEP_DAYS, SystemTime::now());

    let (enabled, level) = resolve_policy(config, cli_level, env_override);
    let state = Arc::new(LogState::new(enabled, level));

    let appender = tracing_appender::rolling::daily(logs_dir, LOG_FILE_PREFIX);
    let (file_writer, worker_guard) = tracing_appender::non_blocking(appender);

    let file_filter = {
        let state = state.clone();
        filter_fn(move |meta| state.allows(meta.level()))
    };
    let file_layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(file_writer)
        .with_filter(file_filter);

    let stderr_layer = stderr.then(|| {
        let state = state.clone();
        tracing_subscriber::fmt::layer()
            .with_writer(io::stderr)
            .with_filter(filter_fn(move |meta| state.allows(meta.level())))
    });

    tracing_subscriber::registry()
        .with(file_layer)
        .with(stderr_layer)
        .try_init()
        .map_err(|err| LoggingError::Init(err.to_string()))?;

    Ok(LogGuard {
        _worker_guard: worker_guard,
        state,
    })
}

/// Remove log files older than `keep_days` from `logs_dir`. Returns the count
/// of removed files.
pub fn cleanup_old_logs(logs_dir: &Path, keep_days: u64, now: SystemTime) -> io::Result<usize> {
    if !logs_dir.exists() {
        return Ok(0);
    }
    let max_age = Duration::from_secs(keep_days.saturating_mul(24 * 60 * 60));
    let mut removed = 0;
    for entry in fs::read_dir(logs_dir)? {
        let entry = entry?;
        let path = entry.path();
        let metadata = match entry.metadata() {
            Ok(meta) if meta.is_file() => meta,
            _ => continue,
        };
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        let Ok(age) = now.duration_since(modified) else {
            continue;
        };
        if age > max_age && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

/// Read the last `max_lines` lines from the newest file in `logs_dir`.
pub fn read_recent_lines(logs_dir: &Path, max_lines: usize) -> io::Result<Vec<String>> {
    if max_lines == 0 || !logs_dir.exists() {
        return Ok(Vec::new());
    }
    let mut newest: Option<(SystemTime, PathBuf)> = None;
    for entry in fs::read_dir(logs_dir)? {
        let entry = entry?;
        let path = entry.path();
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        if newest.as_ref().is_none_or(|(best, _)| modified > *best) {
            newest = Some((modified, path));
        }
    }
    let Some((_, path)) = newest else {
        return Ok(Vec::new());
    };
    let bytes = fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    let start = lines.len().saturating_sub(max_lines);
    Ok(lines[start..].to_vec())
}

/// Redact secrets from one NNTP command or response line. The
/// `AUTHINFO PASS` value is replaced with `<redacted>`.
pub fn redact_nntp_line(line: &str) -> String {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let mut parts = trimmed.split_whitespace();
    let command = parts.next().unwrap_or("");
    let argument = parts.next().unwrap_or("");
    if command.eq_ignore_ascii_case("AUTHINFO") && argument.eq_ignore_ascii_case("PASS") {
        return "AUTHINFO PASS <redacted>".to_string();
    }
    trimmed.to_string()
}

/// The result of saving a failing Article body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedFailure {
    pub path: PathBuf,
    pub truncated: bool,
}

fn sanitize_message_id(message_id: &str) -> String {
    let trimmed = message_id.trim_matches(['<', '>']);
    let mut out = String::new();
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '@' | '.' | '-' | '_') {
            out.push(ch);
        } else {
            out.push('_');
        }
        if out.len() >= 80 {
            break;
        }
    }
    if out.is_empty() {
        out.push_str("unknown");
    }
    out
}

/// Save the raw bytes of a failing Article body in `logs_dir`. The file is
/// capped at [`MAX_FAILED_BODY_BYTES`]; `truncated` says when it was cut short.
pub fn capture_failed_body(
    logs_dir: &Path,
    message_id: &str,
    body: &[u8],
    timestamp: u64,
) -> io::Result<CapturedFailure> {
    fs::create_dir_all(logs_dir)?;
    let safe_id = sanitize_message_id(message_id);
    let path = logs_dir.join(format!("failed-{timestamp}-{safe_id}.bin"));
    let truncated = body.len() > MAX_FAILED_BODY_BYTES;
    let limit = body.len().min(MAX_FAILED_BODY_BYTES);
    fs::write(&path, &body[..limit])?;
    Ok(CapturedFailure { path, truncated })
}

/// Install a panic hook that logs the panic message, location, and backtrace.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
            .unwrap_or_else(|| "unknown".to_string());
        let message = if let Some(text) = info.payload().downcast_ref::<&str>() {
            (*text).to_string()
        } else if let Some(text) = info.payload().downcast_ref::<String>() {
            text.clone()
        } else {
            "<non-string panic>".to_string()
        };
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!(
            panic = true,
            location = %location,
            "panic: {message}\n{backtrace}"
        );
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "pan-rs-logging-test-{}-{}-{}",
            name,
            std::process::id(),
            unique
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn policy_precedence() {
        let mut config = Config::default();
        config.log_level = LogLevel::Warn;

        assert_eq!(resolve_policy(&config, None, None), (true, LogLevel::Warn));
        assert_eq!(
            resolve_policy(&config, Some(LogLevel::Debug), None),
            (true, LogLevel::Debug)
        );
        assert_eq!(
            resolve_policy(&config, Some(LogLevel::Debug), Some("trace")),
            (true, LogLevel::Trace)
        );

        config.logging_enabled = false;
        assert_eq!(resolve_policy(&config, None, None), (false, LogLevel::Warn));
        assert_eq!(
            resolve_policy(&config, Some(LogLevel::Debug), None),
            (true, LogLevel::Debug)
        );
        assert_eq!(
            resolve_policy(&config, None, Some("debug")),
            (true, LogLevel::Debug)
        );
        assert_eq!(
            resolve_policy(&config, None, Some("off")),
            (false, LogLevel::Warn)
        );
        assert_eq!(
            resolve_policy(&config, None, Some("bogus")),
            (false, LogLevel::Warn)
        );
    }

    #[test]
    fn redacts_authinfo_pass() {
        assert_eq!(
            redact_nntp_line("AUTHINFO PASS secret"),
            "AUTHINFO PASS <redacted>"
        );
        assert_eq!(
            redact_nntp_line("authinfo pass s3cr3t\r\n"),
            "AUTHINFO PASS <redacted>"
        );
        assert_eq!(
            redact_nntp_line("AUTHINFO USER alice"),
            "AUTHINFO USER alice"
        );
        assert_eq!(redact_nntp_line("ARTICLE <a@b.c>"), "ARTICLE <a@b.c>");
        assert_eq!(
            redact_nntp_line("AUTHINFO PASS"),
            "AUTHINFO PASS <redacted>"
        );
    }

    #[test]
    fn cleanup_removes_only_old_files() {
        let dir = temp_dir("cleanup");
        let old = dir.join("pan-rs.log.2020-01-01");
        let fresh = dir.join("pan-rs.log.2030-01-01");
        fs::write(&old, "old").unwrap();
        fs::write(&fresh, "new").unwrap();

        let now = SystemTime::now();
        assert_eq!(cleanup_old_logs(&dir, LOG_KEEP_DAYS, now).unwrap(), 0);
        let future = now + Duration::from_secs((LOG_KEEP_DAYS + 1) * 24 * 60 * 60);
        assert_eq!(cleanup_old_logs(&dir, LOG_KEEP_DAYS, future).unwrap(), 2);
        assert!(!old.exists());
        assert!(!fresh.exists());
        assert_eq!(cleanup_old_logs(&dir.join("missing"), 7, now).unwrap(), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn read_recent_lines_uses_newest_file() {
        let dir = temp_dir("recent");
        let older = dir.join("pan-rs.log.1");
        let newer = dir.join("pan-rs.log.2");
        fs::write(&older, "old line\n").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&newer, "one\ntwo\nthree\n").unwrap();

        let lines = read_recent_lines(&dir, 2).unwrap();
        assert_eq!(lines, vec!["two", "three"]);
        assert!(read_recent_lines(&dir, 0).unwrap().is_empty());
        assert!(read_recent_lines(&dir.join("missing"), 5)
            .unwrap()
            .is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_body_capture_names_file_and_caps_size() {
        let dir = temp_dir("failed");
        let logs_dir = dir.join("logs");

        let small = capture_failed_body(&logs_dir, "<abc@example.org>", b"raw bytes", 42).unwrap();
        assert!(!small.truncated);
        assert_eq!(
            small.path.file_name().unwrap().to_string_lossy(),
            "failed-42-abc@example.org.bin"
        );
        assert_eq!(fs::read(&small.path).unwrap(), b"raw bytes");

        let big = capture_failed_body(
            &logs_dir,
            "<bad/id with space>",
            &vec![7u8; MAX_FAILED_BODY_BYTES + 5],
            43,
        )
        .unwrap();
        assert!(big.truncated);
        assert_eq!(
            big.path.file_name().unwrap().to_string_lossy(),
            "failed-43-bad_id_with_space.bin"
        );
        assert_eq!(
            fs::metadata(&big.path).unwrap().len() as usize,
            MAX_FAILED_BODY_BYTES
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn init_writes_daily_file_and_switch_works() {
        let dir = temp_dir("init");
        let logs_dir = dir.join("logs");
        let config = Config::default();
        let guard = init_logging(&logs_dir, &config, None, None, false).unwrap();
        assert!(guard.is_enabled());
        assert_eq!(guard.level(), LogLevel::Info);
        assert!(guard.state.allows(&Level::INFO));
        assert!(!guard.state.allows(&Level::DEBUG));

        tracing::info!(target: "pan_core::logging_test", "hello log test");
        guard.set_enabled(false);
        assert!(!guard.is_enabled());
        tracing::info!(target: "pan_core::logging_test", "hidden log line");
        guard.set_enabled(true);
        guard.set_level(LogLevel::Debug);
        assert!(guard.state.allows(&Level::DEBUG));
        tracing::warn!(target: "pan_core::logging_test", "second log line");
        drop(guard);

        let files: Vec<PathBuf> = fs::read_dir(&logs_dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1);
        let name = files[0].file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with(LOG_FILE_PREFIX), "file: {name}");
        let text = fs::read_to_string(&files[0]).unwrap();
        assert!(text.contains("hello log test"), "log: {text}");
        assert!(text.contains("second log line"), "log: {text}");
        assert!(!text.contains("hidden log line"), "log: {text}");
        fs::remove_dir_all(dir).unwrap();
    }
}
