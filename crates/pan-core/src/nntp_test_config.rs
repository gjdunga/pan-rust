//! Parser for the ignored `test-nntp.csv` network test settings.
//!
//! The CSV holds one test Server. Passwords are never printed in Debug output
//! or error messages.

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use crate::config::{ServerConfig, TlsMode};
use crate::newsgroup::NewsgroupName;

/// One test Server from `test-nntp.csv`.
#[derive(Clone, PartialEq, Eq)]
pub struct TestServerConfig {
    pub host: String,
    pub port: u16,
    pub tls: TlsMode,
    pub user: Option<String>,
    password: Option<String>,
    pub group: Option<NewsgroupName>,
    pub post_group: Option<NewsgroupName>,
    pub allow_post: bool,
}

impl fmt::Debug for TestServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestServerConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("tls", &self.tls)
            .field("user", &self.user)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("group", &self.group)
            .field("post_group", &self.post_group)
            .field("allow_post", &self.allow_post)
            .finish()
    }
}

impl TestServerConfig {
    /// The test Server password, when set.
    pub fn password(&self) -> Option<&str> {
        self.password.as_deref()
    }

    /// Make a [`ServerConfig`] for the network client.
    pub fn server_config(&self) -> ServerConfig {
        ServerConfig {
            name: self.host.clone(),
            host: self.host.clone(),
            port: self.port,
            tls: self.tls,
            login: self.user.clone(),
            connection_limit: Default::default(),
            subscriptions: Vec::new(),
        }
    }
}

/// The error for test Server settings.
#[derive(Debug)]
pub enum TestConfigError {
    Io(io::Error),
    Empty,
    BadHeader(String),
    BadRow(String),
    BadPort(String),
    BadTls(String),
    BadGroup(String),
    BadAllowPost(String),
}

impl fmt::Display for TestConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TestConfigError::Io(err) => write!(f, "test-nntp.csv I/O error: {err}"),
            TestConfigError::Empty => f.write_str("test-nntp.csv has no data row"),
            TestConfigError::BadHeader(text) => write!(f, "bad test-nntp.csv header: {text}"),
            TestConfigError::BadRow(text) => write!(f, "bad test-nntp.csv row: {text}"),
            TestConfigError::BadPort(text) => write!(f, "bad test-nntp.csv port: {text}"),
            TestConfigError::BadTls(text) => write!(f, "bad test-nntp.csv tls value: {text}"),
            TestConfigError::BadGroup(text) => write!(f, "bad test-nntp.csv group: {text}"),
            TestConfigError::BadAllowPost(text) => {
                write!(f, "bad test-nntp.csv allow_post value: {text}")
            }
        }
    }
}

impl std::error::Error for TestConfigError {}

impl From<io::Error> for TestConfigError {
    fn from(value: io::Error) -> Self {
        TestConfigError::Io(value)
    }
}

/// Load `test-nntp.csv`. Returns `Ok(None)` when the file does not exist, so
/// network tests can skip.
pub fn load_test_server(path: &Path) -> Result<Option<TestServerConfig>, TestConfigError> {
    match fs::read_to_string(path) {
        Ok(text) => parse_test_server_csv(&text).map(Some),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(TestConfigError::Io(err)),
    }
}

/// Parse `test-nntp.csv` text. A header row is expected. A headerless file
/// with the documented column order is also accepted.
pub fn parse_test_server_csv(text: &str) -> Result<TestServerConfig, TestConfigError> {
    let default_header: Vec<String> = [
        "host",
        "port",
        "tls",
        "user",
        "pass",
        "group",
        "post_group",
        "allow_post",
    ]
    .iter()
    .map(|name| name.to_string())
    .collect();
    let mut rows: Vec<Vec<String>> = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        rows.push(parse_csv_line(line)?);
    }
    let Some(first) = rows.first() else {
        return Err(TestConfigError::Empty);
    };
    let is_header = first
        .first()
        .is_some_and(|field| field.trim().eq_ignore_ascii_case("host"));
    if is_header {
        if rows.len() < 2 {
            return Err(TestConfigError::Empty);
        }
        let header = &rows[0];
        let fields = &rows[1];
        if fields.len() != header.len() {
            return Err(TestConfigError::BadRow(format!(
                "expected {} fields, got {}",
                header.len(),
                fields.len()
            )));
        }
        parse_row(header, fields)
    } else {
        if first.len() != default_header.len() {
            return Err(TestConfigError::BadRow(format!(
                "expected {} fields, got {}",
                default_header.len(),
                first.len()
            )));
        }
        parse_row(&default_header, first)
    }
}

fn parse_row(header: &[String], fields: &[String]) -> Result<TestServerConfig, TestConfigError> {
    let mut host = None;
    let mut port = None;
    let mut tls = None;
    let mut user = None;
    let mut password = None;
    let mut group = None;
    let mut post_group = None;
    let mut allow_post = None;
    for (name, value) in header.iter().zip(fields.iter()) {
        match name.trim().to_ascii_lowercase().as_str() {
            "host" => host = Some(value.trim().to_string()),
            "port" => port = Some(value.trim().to_string()),
            "tls" => tls = Some(value.trim().to_string()),
            "user" => user = Some(value.trim().to_string()),
            "pass" => password = Some(value.clone()),
            "group" => group = Some(value.trim().to_string()),
            "post_group" => post_group = Some(value.trim().to_string()),
            "allow_post" => allow_post = Some(value.trim().to_string()),
            other => {
                return Err(TestConfigError::BadHeader(format!(
                    "unknown column '{other}'"
                )))
            }
        }
    }
    let host = host.ok_or_else(|| TestConfigError::BadHeader("missing host".to_string()))?;
    if host.is_empty() {
        return Err(TestConfigError::BadRow("host is empty".to_string()));
    }
    let port_text = port.ok_or_else(|| TestConfigError::BadHeader("missing port".to_string()))?;
    let port = port_text
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .ok_or_else(|| TestConfigError::BadPort(port_text.clone()))?;
    let tls_text = tls.ok_or_else(|| TestConfigError::BadHeader("missing tls".to_string()))?;
    let tls = tls_text
        .parse::<TlsMode>()
        .map_err(|_| TestConfigError::BadTls(tls_text.clone()))?;
    let user = user.unwrap_or_default();
    let user = if user.is_empty() { None } else { Some(user) };
    let password = password.unwrap_or_default();
    let password = if password.is_empty() {
        None
    } else {
        Some(password)
    };
    let group_text = group.unwrap_or_default();
    let group = if group_text.is_empty() {
        None
    } else {
        Some(
            group_text
                .parse::<NewsgroupName>()
                .map_err(|_| TestConfigError::BadGroup(group_text.clone()))?,
        )
    };
    let post_group_text = post_group.unwrap_or_default();
    let post_group = if post_group_text.is_empty() {
        None
    } else {
        Some(
            post_group_text
                .parse::<NewsgroupName>()
                .map_err(|_| TestConfigError::BadGroup(post_group_text.clone()))?,
        )
    };
    let allow_post_text = allow_post.unwrap_or_else(|| "0".to_string());
    let allow_post = match allow_post_text.as_str() {
        "0" => false,
        "1" => true,
        _ => return Err(TestConfigError::BadAllowPost(allow_post_text)),
    };
    Ok(TestServerConfig {
        host,
        port,
        tls,
        user,
        password,
        group,
        post_group,
        allow_post,
    })
}

fn parse_csv_line(line: &str) -> Result<Vec<String>, TestConfigError> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;
    let mut field_started = false;
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                current.push(ch);
            }
        } else if ch == '"' && !field_started {
            in_quotes = true;
            field_started = true;
        } else if ch == ',' {
            fields.push(current);
            current = String::new();
            field_started = false;
        } else {
            current.push(ch);
            field_started = true;
        }
    }
    if in_quotes {
        return Err(TestConfigError::BadRow("unclosed quoted field".to_string()));
    }
    fields.push(current);
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str, text: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pan-rs-nntp-config-{}-{}",
            name,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test-nntp.csv");
        fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn parses_comments_quotes_and_password_redaction() {
        let text = "\
# comment
host,port,tls,user,pass,group,post_group,allow_post
news.example.org,563,tls,alice,\"p,w\",alt.test,alt.post,1
";
        let config = parse_test_server_csv(text).unwrap();
        assert_eq!(config.host, "news.example.org");
        assert_eq!(config.port, 563);
        assert_eq!(config.tls, TlsMode::Tls);
        assert_eq!(config.user.as_deref(), Some("alice"));
        assert_eq!(config.password(), Some("p,w"));
        assert_eq!(config.group.as_ref().unwrap().as_str(), "alt.test");
        assert_eq!(config.post_group.as_ref().unwrap().as_str(), "alt.post");
        assert!(config.allow_post);
        let debug = format!("{config:?}");
        assert!(!debug.contains("p,w"));
        assert!(debug.contains("<redacted>"));
        assert_eq!(config.server_config().host, "news.example.org");
        assert_eq!(config.server_config().login.as_deref(), Some("alice"));
    }

    #[test]
    fn empty_fields_and_missing_file() {
        let config =
            parse_test_server_csv("host,port,tls,user,pass,group,post_group,allow_post\nnews.example.org,119,none,,,,,0\n")
                .unwrap();
        assert_eq!(config.password(), None);
        assert_eq!(config.user, None);
        assert_eq!(config.group, None);
        assert!(!config.allow_post);
        assert!(load_test_server(Path::new("/no/such/file/test-nntp.csv"))
            .unwrap()
            .is_none());
    }

    #[test]
    fn bad_input_does_not_echo_password() {
        let text = "host,port,tls,user,pass,group,post_group,allow_post\nnews.example.org,9999,tls,alice,\"secret-pass\",,,\n";
        let err = parse_test_server_csv(text).unwrap_err();
        let text = err.to_string();
        assert!(!text.contains("secret-pass"));

        let err = parse_test_server_csv("host,port\n").unwrap_err();
        assert!(matches!(err, TestConfigError::Empty));
        let err = parse_test_server_csv("host,port\nx,notaport\n").unwrap_err();
        assert!(matches!(err, TestConfigError::BadPort(_)));
        let err = parse_test_server_csv("host,port,tls\nx,119,bogus\n").unwrap_err();
        assert!(matches!(err, TestConfigError::BadTls(_)));
        let err = parse_test_server_csv("host,port,tls\nx,119, none,extra\n").unwrap_err();
        assert!(matches!(err, TestConfigError::BadRow(_)));
        let err = parse_test_server_csv("host,port,tls\n\"x,119,none\n").unwrap_err();
        assert!(matches!(err, TestConfigError::BadRow(_)));
    }

    #[test]
    fn parses_headerless_row() {
        let config =
            parse_test_server_csv("news.example.org,119,none,alice,secret-pass,alt.test,,0\n")
                .unwrap();
        assert_eq!(config.port, 119);
        assert_eq!(config.user.as_deref(), Some("alice"));
        assert_eq!(config.password(), Some("secret-pass"));
        assert_eq!(config.group.as_ref().unwrap().as_str(), "alt.test");
    }

    #[test]
    fn example_file_is_valid_placeholder() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-nntp.example.csv");
        let config = load_test_server(&path).unwrap().unwrap();
        assert_eq!(config.host, "news.example.org");
        assert_eq!(config.port, 119);
        assert_eq!(config.tls, TlsMode::None);
        assert_eq!(config.user.as_deref(), Some("test-user"));
        assert_eq!(config.password(), Some("test-password"));
        assert_eq!(config.group.as_ref().unwrap().as_str(), "alt.test");
        assert!(!config.allow_post);
    }

    #[test]
    fn load_from_file() {
        let path = temp_file("load", "host,port,tls\nnews.example.org,119,none\n");
        let config = load_test_server(&path).unwrap().unwrap();
        assert_eq!(config.port, 119);
        assert_eq!(config.tls, TlsMode::None);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
