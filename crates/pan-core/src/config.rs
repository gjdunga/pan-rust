//! App config in TOML and the app paths for Linux and Windows (ADR 0004, ADR 0015).
//!
//! Passwords never go in the config file. Unknown keys are rejected, so a
//! `password` key fails to load.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use directories::BaseDirs;
use serde::{Deserialize, Serialize};

use crate::connection_limit::ConnectionLimit;
use crate::newsgroup::NewsgroupName;

/// The app folder name under the platform base dirs.
pub const APP_DIR: &str = "pan-rs";
/// The config file name in the config dir.
pub const CONFIG_FILE: &str = "config.toml";

fn default_port() -> u16 {
    119
}

fn default_true() -> bool {
    true
}

/// Log level for the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            LogLevel::Error => "error",
            LogLevel::Warn => "warn",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
            LogLevel::Trace => "trace",
        };
        f.write_str(text)
    }
}

/// The error for text that is not a log level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidLogLevel;

impl fmt::Display for InvalidLogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("log level must be error, warn, info, debug, or trace")
    }
}

impl std::error::Error for InvalidLogLevel {}

impl FromStr for LogLevel {
    type Err = InvalidLogLevel;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "error" => Ok(LogLevel::Error),
            "warn" => Ok(LogLevel::Warn),
            "info" => Ok(LogLevel::Info),
            "debug" => Ok(LogLevel::Debug),
            "trace" => Ok(LogLevel::Trace),
            _ => Err(InvalidLogLevel),
        }
    }
}

/// TLS mode for one Server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TlsMode {
    #[default]
    None,
    Starttls,
    Tls,
}

impl fmt::Display for TlsMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            TlsMode::None => "none",
            TlsMode::Starttls => "starttls",
            TlsMode::Tls => "tls",
        };
        f.write_str(text)
    }
}

/// The error for text that is not a TLS mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidTlsMode;

impl fmt::Display for InvalidTlsMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TLS mode must be none, starttls, or tls")
    }
}

impl std::error::Error for InvalidTlsMode {}

impl FromStr for TlsMode {
    type Err = InvalidTlsMode;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "none" => Ok(TlsMode::None),
            "starttls" => Ok(TlsMode::Starttls),
            "tls" => Ok(TlsMode::Tls),
            _ => Err(InvalidTlsMode),
        }
    }
}

/// Settings for one Server. There is no password field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub tls: TlsMode,
    #[serde(default)]
    pub login: Option<String>,
    #[serde(default)]
    pub connection_limit: ConnectionLimit,
    #[serde(default)]
    pub subscriptions: Vec<NewsgroupName>,
}

impl ServerConfig {
    fn validate(&self) -> Result<(), ConfigError> {
        if self.name.trim().is_empty() || self.name.chars().any(char::is_control) {
            return Err(ConfigError::Validation(
                "Server name cannot be empty or have control characters".to_string(),
            ));
        }
        if self.host.trim().is_empty()
            || self
                .host
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(ConfigError::Validation(format!(
                "Server '{}' host cannot be empty or have spaces",
                self.name
            )));
        }
        if self.port == 0 {
            return Err(ConfigError::Validation(format!(
                "Server '{}' port must be 1 to 65535",
                self.name
            )));
        }
        if let Some(login) = &self.login {
            if login.trim().is_empty() || login.chars().any(char::is_control) {
                return Err(ConfigError::Validation(format!(
                    "Server '{}' login cannot be empty or have control characters",
                    self.name
                )));
            }
        }
        Ok(())
    }
}

/// Safe user preferences.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    /// Browser program for links. `None` uses the system default browser.
    pub browser: Option<String>,
}

impl Preferences {
    fn validate(&self) -> Result<(), ConfigError> {
        if let Some(browser) = &self.browser {
            if browser.trim().is_empty() || browser.chars().any(char::is_control) {
                return Err(ConfigError::Validation(
                    "Browser program cannot be empty or have control characters".to_string(),
                ));
            }
        }
        Ok(())
    }
}

/// The app config.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub log_level: LogLevel,
    #[serde(default = "default_true")]
    pub logging_enabled: bool,
    pub servers: Vec<ServerConfig>,
    pub preferences: Preferences,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            log_level: LogLevel::Info,
            logging_enabled: true,
            servers: Vec::new(),
            preferences: Preferences::default(),
        }
    }
}

impl Config {
    /// Check the config values.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let mut names = BTreeSet::new();
        for server in &self.servers {
            server.validate()?;
            if !names.insert(server.name.as_str()) {
                return Err(ConfigError::Validation(format!(
                    "duplicate Server name '{}'",
                    server.name
                )));
            }
        }
        self.preferences.validate()?;
        Ok(())
    }

    /// Parse and check TOML text.
    pub fn from_toml_str(text: &str) -> Result<Self, ConfigError> {
        let config: Config = toml::from_str(text).map_err(ConfigError::Parse)?;
        config.validate()?;
        Ok(config)
    }

    /// Format the config as TOML text.
    pub fn to_toml_string(&self) -> Result<String, ConfigError> {
        self.validate()?;
        toml::to_string_pretty(self).map_err(ConfigError::Serialize)
    }

    /// Load the config from a file.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = fs::read_to_string(path).map_err(ConfigError::Io)?;
        Self::from_toml_str(&text)
    }

    /// Load the config, or return the defaults when the file is missing.
    pub fn load_or_default(path: &Path) -> Result<Self, ConfigError> {
        if path.exists() {
            Self::load(path)
        } else {
            Ok(Self::default())
        }
    }

    /// Save the config to a file. Creates the parent folder.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let text = self.to_toml_string()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(ConfigError::Io)?;
        }
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text).map_err(ConfigError::Io)?;
        fs::rename(&tmp, path).map_err(ConfigError::Io)?;
        Ok(())
    }
}

/// The error for config load, save, or validation.
#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    Parse(toml::de::Error),
    Serialize(toml::ser::Error),
    Validation(String),
    NoHomeDir,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Io(err) => write!(f, "config I/O error: {err}"),
            ConfigError::Parse(err) => write!(f, "invalid config: {err}"),
            ConfigError::Serialize(err) => write!(f, "cannot write config: {err}"),
            ConfigError::Validation(text) => write!(f, "invalid config: {text}"),
            ConfigError::NoHomeDir => f.write_str("cannot find the user home directory"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// The app folders for config, data, and cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl AppPaths {
    /// Find the platform folders through `directories`.
    pub fn discover() -> Result<Self, ConfigError> {
        let base = BaseDirs::new().ok_or(ConfigError::NoHomeDir)?;
        Ok(Self::from_base_dirs(&base))
    }

    /// Build the app folders from platform base dirs.
    pub fn from_base_dirs(base: &BaseDirs) -> Self {
        let config_dir = base.config_dir().join(APP_DIR);
        let (data_dir, cache_dir) = if cfg!(windows) {
            let data_dir = base.data_local_dir().join(APP_DIR);
            let cache_dir = data_dir.join("cache");
            (data_dir, cache_dir)
        } else {
            (
                base.data_dir().join(APP_DIR),
                base.cache_dir().join(APP_DIR),
            )
        };
        AppPaths {
            config_dir,
            data_dir,
            cache_dir,
        }
    }

    /// Build the app folders under the given roots.
    pub fn from_roots(
        config_root: impl Into<PathBuf>,
        data_root: impl Into<PathBuf>,
        cache_root: impl Into<PathBuf>,
    ) -> Self {
        AppPaths {
            config_dir: config_root.into().join(APP_DIR),
            data_dir: data_root.into().join(APP_DIR),
            cache_dir: cache_root.into().join(APP_DIR),
        }
    }

    /// The config file path.
    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join(CONFIG_FILE)
    }

    /// The log folder path.
    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }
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
            "pan-rs-config-test-{}-{}-{}",
            name,
            std::process::id(),
            unique
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn sample_config() -> Config {
        Config {
            log_level: LogLevel::Debug,
            logging_enabled: false,
            servers: vec![
                ServerConfig {
                    name: "primary".to_string(),
                    host: "news.example.org".to_string(),
                    port: 563,
                    tls: TlsMode::Tls,
                    login: Some("alice".to_string()),
                    connection_limit: ConnectionLimit::new(60).unwrap(),
                    subscriptions: vec![
                        "comp.lang.rust".parse().unwrap(),
                        "alt.test".parse().unwrap(),
                    ],
                },
                ServerConfig {
                    name: "backup".to_string(),
                    host: "backup.example.org".to_string(),
                    port: 119,
                    tls: TlsMode::Starttls,
                    login: None,
                    connection_limit: ConnectionLimit::DEFAULT,
                    subscriptions: Vec::new(),
                },
            ],
            preferences: Preferences {
                browser: Some("firefox".to_string()),
            },
        }
    }

    #[test]
    fn defaults_are_safe() {
        let config = Config::default();
        assert_eq!(config.log_level, LogLevel::Info);
        assert!(config.logging_enabled);
        assert!(config.servers.is_empty());
        assert_eq!(config.preferences.browser, None);
        assert_eq!(config, Config::from_toml_str("").unwrap());
    }

    #[test]
    fn round_trip_through_file() {
        let dir = temp_dir("round-trip");
        let path = dir.join("nested").join(CONFIG_FILE);
        let config = sample_config();
        config.save(&path).unwrap();
        let loaded = Config::load(&path).unwrap();
        assert_eq!(loaded, config);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("connection_limit = 60"));
        assert!(text.contains("tls = \"tls\""));
        assert!(!text.contains("password"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_server_fields_use_defaults() {
        let config =
            Config::from_toml_str("[[servers]]\nname = \"s\"\nhost = \"news.example.org\"\n")
                .unwrap();
        let server = &config.servers[0];
        assert_eq!(server.port, 119);
        assert_eq!(server.tls, TlsMode::None);
        assert_eq!(server.login, None);
        assert_eq!(server.connection_limit, ConnectionLimit::DEFAULT);
        assert_eq!(server.connection_limit.get(), 4);
        assert!(server.subscriptions.is_empty());
    }

    #[test]
    fn zero_connection_limit_is_rejected() {
        let text = "[[servers]]\nname = \"s\"\nhost = \"news.example.org\"\nconnection_limit = 0\n";
        let err = Config::from_toml_str(text).unwrap_err();
        assert!(
            err.to_string().to_lowercase().contains("connection limit"),
            "error: {err}"
        );
    }

    #[test]
    fn passwords_and_unknown_keys_are_rejected() {
        let text =
            "[[servers]]\nname = \"s\"\nhost = \"news.example.org\"\npassword = \"secret\"\n";
        assert!(Config::from_toml_str(text).is_err());

        let text = "unknown_key = 1\n";
        assert!(Config::from_toml_str(text).is_err());
    }

    #[test]
    fn validation_rejects_bad_values() {
        let cases = [
            ("name = \"\"\nhost = \"h\"\n", "Server name"),
            ("name = \"s\"\nhost = \"\"\n", "host"),
            ("name = \"s\"\nhost = \"bad host\"\n", "host"),
            ("name = \"s\"\nhost = \"h\"\nport = 0\n", "port"),
            ("name = \"s\"\nhost = \"h\"\nlogin = \" \"\n", "login"),
        ];
        for (fields, expected) in cases {
            let text = format!("[[servers]]\n{fields}");
            let err = Config::from_toml_str(&text).unwrap_err();
            assert!(
                err.to_string().contains(expected),
                "expected {expected:?} in {err}"
            );
        }
    }

    #[test]
    fn duplicate_server_names_are_rejected() {
        let text =
            "[[servers]]\nname = \"s\"\nhost = \"a\"\n[[servers]]\nname = \"s\"\nhost = \"b\"\n";
        let err = Config::from_toml_str(text).unwrap_err();
        assert!(err.to_string().contains("duplicate Server name"));
    }

    #[test]
    fn load_or_default_handles_missing_file() {
        let dir = temp_dir("missing");
        let path = dir.join("config.toml");
        assert_eq!(Config::load_or_default(&path).unwrap(), Config::default());
        assert!(Config::load(&path).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn log_level_and_tls_parse_and_format() {
        for (text, level) in [
            ("error", LogLevel::Error),
            ("warn", LogLevel::Warn),
            ("info", LogLevel::Info),
            ("debug", LogLevel::Debug),
            ("trace", LogLevel::Trace),
        ] {
            assert_eq!(text.parse::<LogLevel>().unwrap(), level);
            assert_eq!(level.to_string(), text);
            assert_eq!(format!("\"{text}\"").parse::<LogLevel>().is_err(), true);
        }
        assert_eq!(LogLevel::from_str("INFO").unwrap(), LogLevel::Info);
        assert_eq!("bogus".parse::<LogLevel>(), Err(InvalidLogLevel));

        for (text, mode) in [
            ("none", TlsMode::None),
            ("starttls", TlsMode::Starttls),
            ("tls", TlsMode::Tls),
        ] {
            assert_eq!(text.parse::<TlsMode>().unwrap(), mode);
            assert_eq!(mode.to_string(), text);
        }
        assert_eq!("bogus".parse::<TlsMode>(), Err(InvalidTlsMode));
    }

    #[test]
    fn app_paths_join_platform_roots() {
        let paths = AppPaths::from_roots("/cfg", "/data", "/cache");
        assert_eq!(
            paths.config_file(),
            PathBuf::from("/cfg/pan-rs/config.toml")
        );
        assert_eq!(paths.logs_dir(), PathBuf::from("/data/pan-rs/logs"));
        assert_eq!(paths.cache_dir, PathBuf::from("/cache/pan-rs"));

        if let Ok(discovered) = AppPaths::discover() {
            assert!(discovered.config_dir.ends_with(APP_DIR));
            assert!(discovered.data_dir.ends_with(APP_DIR));
            assert!(discovered.cache_dir.ends_with(APP_DIR));
            assert_eq!(discovered.config_file().file_name().unwrap(), CONFIG_FILE);
        }
    }
}
