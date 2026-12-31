//! One-time import of a Pan `~/.pan2` profile (ADR 0004).
//!
//! Reads servers (without passwords), newsrc subscriptions and read state,
//! the score file, and safe preferences. Old files are never changed.

use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::cache::{Cache, CacheError};
use crate::config::{Config, Preferences, ServerConfig, TlsMode};
use crate::connection_limit::ConnectionLimit;
use crate::newsgroup::NewsgroupName;
use crate::numbers::Numbers;

/// Read state and subscription flag imported for one Newsgroup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedReadState {
    pub server: String,
    pub newsgroup: NewsgroupName,
    pub subscribed: bool,
    pub numbers: Numbers,
}

/// The safe data imported from a Pan profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportedProfile {
    pub servers: Vec<ServerConfig>,
    pub read_state: Vec<ImportedReadState>,
    pub scorefile: Option<String>,
    pub preferences: Preferences,
}

impl ImportedProfile {
    /// Copy the imported Servers and safe preferences into `config`.
    pub fn apply_to_config(&self, config: &mut Config) {
        config.servers = self.servers.clone();
        if self.preferences.browser.is_some() {
            config.preferences.browser = self.preferences.browser.clone();
        }
    }

    /// Write the imported read state into the cache.
    pub fn apply_to_cache(&self, cache: &mut Cache) -> Result<(), CacheError> {
        for entry in &self.read_state {
            cache.set_read_state(
                &entry.server,
                &entry.newsgroup,
                &entry.numbers,
                entry.subscribed,
            )?;
        }
        Ok(())
    }
}

/// The error for Pan profile import.
#[derive(Debug)]
pub enum ImportError {
    Io(std::io::Error),
    Xml(String),
    MissingServers,
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImportError::Io(err) => write!(f, "profile I/O error: {err}"),
            ImportError::Xml(text) => write!(f, "invalid profile XML: {text}"),
            ImportError::MissingServers => f.write_str("Pan profile has no servers.xml file"),
        }
    }
}

impl std::error::Error for ImportError {}

fn child_text(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
        .and_then(|child| child.text())
        .map(|text| text.trim().to_string())
}

fn safe_newsrc_path(pan_home: &Path, name: &str) -> Option<PathBuf> {
    let path = Path::new(name);
    if path.is_absolute() {
        return None;
    }
    if path
        .components()
        .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    Some(pan_home.join(path))
}

fn parse_newsrc_lines(
    pan_home: &Path,
    server: &str,
    newsrc_name: &str,
    subscriptions: &mut Vec<NewsgroupName>,
    read_state: &mut Vec<ImportedReadState>,
) {
    let Some(path) = safe_newsrc_path(pan_home, newsrc_name) else {
        return;
    };
    let Ok(bytes) = fs::read(&path) else {
        return;
    };
    let text = String::from_utf8_lossy(&bytes);
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some(delimiter) = line.find([':', '!']) else {
            continue;
        };
        let group_text = line[..delimiter].trim();
        let subscribed = line.as_bytes()[delimiter] == b':';
        let ranges = line[delimiter + 1..].trim();
        let Ok(newsgroup) = group_text.parse::<NewsgroupName>() else {
            continue;
        };
        let numbers = if ranges.is_empty() {
            Numbers::new()
        } else {
            match ranges.parse::<Numbers>() {
                Ok(numbers) => numbers,
                Err(_) => continue,
            }
        };
        if subscribed && !subscriptions.contains(&newsgroup) {
            subscriptions.push(newsgroup.clone());
        }
        read_state.push(ImportedReadState {
            server: server.to_string(),
            newsgroup,
            subscribed,
            numbers,
        });
    }
}

fn parse_servers(
    pan_home: &Path,
    xml: &str,
) -> Result<(Vec<ServerConfig>, Vec<ImportedReadState>), ImportError> {
    let document =
        roxmltree::Document::parse(xml).map_err(|err| ImportError::Xml(err.to_string()))?;
    let root = document.root_element();
    let mut servers = Vec::new();
    let mut read_state = Vec::new();

    for server_node in root
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "server")
    {
        let Some(host) = child_text(server_node, "host") else {
            continue;
        };
        if host.is_empty() || host.chars().any(|c| c.is_whitespace()) {
            continue;
        }
        let id = server_node.attribute("id").unwrap_or("").trim();
        let name = if id.is_empty() {
            host.clone()
        } else {
            id.to_string()
        };

        let ssl = child_text(server_node, "use-ssl")
            .and_then(|text| text.parse::<i64>().ok())
            .unwrap_or(0)
            != 0;
        let tls = if ssl { TlsMode::Tls } else { TlsMode::None };
        let port = child_text(server_node, "port")
            .and_then(|text| text.parse::<u16>().ok())
            .filter(|port| *port != 0)
            .unwrap_or(if ssl { 563 } else { 119 });
        let login = child_text(server_node, "username").filter(|text| !text.is_empty());
        let connection_limit = child_text(server_node, "connection-limit")
            .and_then(|text| text.parse::<u16>().ok())
            .and_then(ConnectionLimit::new)
            .unwrap_or_default();
        let newsrc_name = child_text(server_node, "newsrc")
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| format!("newsrc-{name}"));

        let mut subscriptions = Vec::new();
        parse_newsrc_lines(
            pan_home,
            &name,
            &newsrc_name,
            &mut subscriptions,
            &mut read_state,
        );
        servers.push(ServerConfig {
            name,
            host,
            port,
            tls,
            login,
            connection_limit,
            subscriptions,
        });
    }
    Ok((servers, read_state))
}

fn parse_preferences(pan_home: &Path) -> Preferences {
    let path = pan_home.join("preferences.xml");
    let Ok(bytes) = fs::read(&path) else {
        return Preferences::default();
    };
    let text = String::from_utf8_lossy(&bytes);
    let Ok(document) = roxmltree::Document::parse(&text) else {
        return Preferences::default();
    };
    let mut browser = None;
    for node in document.descendants().filter(|node| node.is_element()) {
        if node.tag_name().name() != "string" {
            continue;
        }
        if node.attribute("name") != Some("browser") {
            continue;
        }
        if let Some(value) = node.attribute("value") {
            let value = value.trim();
            if !value.is_empty() && !value.chars().any(char::is_control) {
                browser = Some(value.to_string());
            }
        }
    }
    Preferences { browser }
}

/// Import the safe data from a Pan profile in `pan_home`. Old files stay
/// unchanged. Malformed newsrc lines and unknown XML elements are skipped.
pub fn import_pan_profile(pan_home: &Path) -> Result<ImportedProfile, ImportError> {
    let servers_path = pan_home.join("servers.xml");
    let bytes = match fs::read(&servers_path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(ImportError::MissingServers);
        }
        Err(err) => return Err(ImportError::Io(err)),
    };
    let xml = String::from_utf8_lossy(&bytes);
    let (servers, read_state) = parse_servers(pan_home, &xml)?;

    let scorefile = fs::read(pan_home.join("Score"))
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .filter(|text| !text.trim().is_empty());
    let preferences = parse_preferences(pan_home);

    Ok(ImportedProfile {
        servers,
        read_state,
        scorefile,
        preferences,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_profile() -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "pan-rs-import-test-{}-{}",
            std::process::id(),
            unique
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn sample_profile(dir: &Path) {
        fs::write(
            dir.join("servers.xml"),
            r#"<?xml version="1.0" encoding="utf-8" ?>
<server-properties>
  <server id="1">
    <host>news.example.org</host>
    <port>563</port>
    <username>alice</username>
    <password>secret-server-password</password>
    <connection-limit>10</connection-limit>
    <newsrc>newsrc-1</newsrc>
    <use-ssl>1</use-ssl>
    <unknown>ignored</unknown>
  </server>
  <server id="2">
    <host>plain.example.org</host>
    <port></port>
    <username></username>
    <password>hidden-server-password</password>
    <connection-limit>0</connection-limit>
    <newsrc>../super-secret</newsrc>
    <use-ssl>0</use-ssl>
  </server>
  <server id="3">
    <host></host>
  </server>
</server-properties>"#,
        )
        .unwrap();
        fs::write(
            dir.join("newsrc-1"),
            "comp.lang.rust: 1-20,100\n\
             alt.test! 5\n\
             bad group: 1\n\
             no delimiter line\n\
             alt.foo: not-numbers\n",
        )
        .unwrap();
        fs::write(
            dir.join("Score"),
            "% Pan score fixture\n[.*]\nScore:: =10\n",
        )
        .unwrap();
        fs::write(
            dir.join("preferences.xml"),
            "<preferences>\n\
               <string name='browser' value='firefox'/>\n\
               <string name='password' value='prefs-secret-password'/>\n\
               <flag name='use-password-storage' value='true'/>\n\
               <int name='connection-limit' value='99'/>\n\
             </preferences>\n",
        )
        .unwrap();
    }

    #[test]
    fn imports_servers_subscriptions_read_state_scores_and_prefs() {
        let dir = temp_profile();
        sample_profile(&dir);

        let before: Vec<Vec<u8>> = ["servers.xml", "newsrc-1", "Score", "preferences.xml"]
            .iter()
            .map(|name| fs::read(dir.join(name)).unwrap())
            .collect();

        let profile = import_pan_profile(&dir).unwrap();
        assert_eq!(profile.servers.len(), 2);
        let first = &profile.servers[0];
        assert_eq!(first.name, "1");
        assert_eq!(first.host, "news.example.org");
        assert_eq!(first.port, 563);
        assert_eq!(first.tls, TlsMode::Tls);
        assert_eq!(first.login.as_deref(), Some("alice"));
        assert_eq!(first.connection_limit.get(), 10);
        assert_eq!(
            first.subscriptions,
            vec!["comp.lang.rust".parse::<NewsgroupName>().unwrap()]
        );

        let second = &profile.servers[1];
        assert_eq!(second.name, "2");
        assert_eq!(second.port, 119);
        assert_eq!(second.tls, TlsMode::None);
        assert_eq!(second.login, None);
        assert_eq!(second.connection_limit, ConnectionLimit::DEFAULT);
        assert!(second.subscriptions.is_empty());

        assert_eq!(profile.read_state.len(), 2);
        let subscribed = &profile.read_state[0];
        assert_eq!(subscribed.server, "1");
        assert_eq!(subscribed.newsgroup.as_str(), "comp.lang.rust");
        assert!(subscribed.subscribed);
        assert_eq!(subscribed.numbers.to_string(), "1-20,100");
        let unsub = &profile.read_state[1];
        assert_eq!(unsub.newsgroup.as_str(), "alt.test");
        assert!(!unsub.subscribed);
        assert_eq!(unsub.numbers.to_string(), "5");

        assert_eq!(
            profile.scorefile.as_deref(),
            Some("% Pan score fixture\n[.*]\nScore:: =10\n")
        );
        assert_eq!(profile.preferences.browser.as_deref(), Some("firefox"));

        let debug = format!("{profile:?}");
        assert!(!debug.contains("secret-server-password"));
        assert!(!debug.contains("hidden-server-password"));
        assert!(!debug.contains("prefs-secret-password"));

        let after: Vec<Vec<u8>> = ["servers.xml", "newsrc-1", "Score", "preferences.xml"]
            .iter()
            .map(|name| fs::read(dir.join(name)).unwrap())
            .collect();
        assert_eq!(before, after);

        let mut config = Config::default();
        profile.apply_to_config(&mut config);
        assert_eq!(config.servers, profile.servers);
        assert_eq!(config.preferences.browser.as_deref(), Some("firefox"));

        let mut cache = Cache::open_in_memory().unwrap();
        profile.apply_to_cache(&mut cache).unwrap();
        let group: NewsgroupName = "comp.lang.rust".parse().unwrap();
        let (numbers, subscribed) = cache.get_read_state("1", &group).unwrap().unwrap();
        assert_eq!(numbers.to_string(), "1-20,100");
        assert!(subscribed);
        let group: NewsgroupName = "alt.test".parse().unwrap();
        let (numbers, subscribed) = cache.get_read_state("1", &group).unwrap().unwrap();
        assert_eq!(numbers.to_string(), "5");
        assert!(!subscribed);

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_or_bad_profile_is_an_error() {
        let dir = temp_profile();
        assert!(matches!(
            import_pan_profile(&dir),
            Err(ImportError::MissingServers)
        ));
        fs::write(dir.join("servers.xml"), "<server-properties>").unwrap();
        assert!(matches!(import_pan_profile(&dir), Err(ImportError::Xml(_))));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_optional_files_are_skipped() {
        let dir = temp_profile();
        fs::write(
            dir.join("servers.xml"),
            "<server-properties><server id='1'><host>news.example.org</host></server></server-properties>",
        )
        .unwrap();
        let profile = import_pan_profile(&dir).unwrap();
        assert_eq!(profile.servers.len(), 1);
        assert_eq!(profile.servers[0].port, 119);
        assert!(profile.read_state.is_empty());
        assert_eq!(profile.scorefile, None);
        assert_eq!(profile.preferences, Preferences::default());
        fs::remove_dir_all(dir).unwrap();
    }
}
