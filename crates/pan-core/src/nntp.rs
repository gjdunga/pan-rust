//! Async NNTP client with plain TCP, STARTTLS, implicit TLS, and AUTHINFO.
//!
//! The client never logs passwords or Article bodies. AUTHINFO PASS commands
//! pass through `logging::redact_nntp_line` before any log line.

use std::fmt;
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore};
use tokio_rustls::TlsConnector;

use crate::article_number::ArticleNumber;
use crate::config::{ServerConfig, TlsMode};
use crate::logging::redact_nntp_line;
use crate::message_id::MessageId;
use crate::newsgroup::NewsgroupName;

trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncStream for T {}

type BoxedStream = Box<dyn AsyncStream>;

/// The error for NNTP operations.
#[derive(Debug)]
pub enum NntpError {
    Io(std::io::Error),
    Tls(String),
    InvalidResponse(String),
    InvalidHost(String),
    UnexpectedStatus {
        command: String,
        expected: String,
        got: u16,
    },
    AuthRequired,
    Cancelled,
}

impl fmt::Display for NntpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NntpError::Io(err) => write!(f, "NNTP I/O error: {err}"),
            NntpError::Tls(text) => write!(f, "NNTP TLS error: {text}"),
            NntpError::InvalidResponse(text) => write!(f, "invalid NNTP response: {text}"),
            NntpError::InvalidHost(text) => write!(f, "invalid TLS host name: {text}"),
            NntpError::UnexpectedStatus {
                command,
                expected,
                got,
            } => write!(f, "NNTP command '{command}' expected {expected}, got {got}"),
            NntpError::AuthRequired => f.write_str("NNTP Server requires a password"),
            NntpError::Cancelled => f.write_str("NNTP operation cancelled"),
        }
    }
}

impl std::error::Error for NntpError {}

impl From<std::io::Error> for NntpError {
    fn from(value: std::io::Error) -> Self {
        NntpError::Io(value)
    }
}

/// One NNTP status reply and optional multi-line body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NntpReply {
    pub code: u16,
    pub text: String,
    pub lines: Vec<Vec<u8>>,
}

impl NntpReply {
    /// True for a 2xx success code.
    pub fn is_ok(&self) -> bool {
        (200..300).contains(&self.code)
    }
}

/// The result of a GROUP command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupStatus {
    pub count: u64,
    pub low: ArticleNumber,
    pub high: ArticleNumber,
    pub newsgroup: NewsgroupName,
}

/// An authenticated NNTP connection.
pub struct NntpClient {
    stream: BufReader<BoxedStream>,
    authenticated: bool,
}

impl NntpClient {
    /// Connect to a Server, finish TLS or STARTTLS, read the greeting, and
    /// authenticate when the Server config has a login.
    pub async fn connect(server: &ServerConfig, password: Option<&str>) -> Result<Self, NntpError> {
        let tcp = TcpStream::connect((server.host.as_str(), server.port)).await?;
        let _ = tcp.set_nodelay(true);

        let stream: BoxedStream = match server.tls {
            TlsMode::None => Box::new(tcp),
            TlsMode::Tls => Box::new(tls_connect(tcp, &server.host).await?),
            TlsMode::Starttls => {
                let mut tcp = tcp;
                let greeting = read_raw_status_line(&mut tcp).await?;
                check_greeting(greeting)?;
                tcp.write_all(b"STARTTLS\r\n").await?;
                tcp.flush().await?;
                tracing::debug!(target: "pan_rs::nntp", "C: STARTTLS");
                let reply = read_raw_status_line(&mut tcp).await?;
                if reply.code != 382 {
                    return Err(NntpError::UnexpectedStatus {
                        command: "STARTTLS".to_string(),
                        expected: "382".to_string(),
                        got: reply.code,
                    });
                }
                let tls = tls_connect(tcp, &server.host).await?;
                Box::new(tls)
            }
        };

        let mut client = NntpClient {
            stream: BufReader::new(stream),
            authenticated: false,
        };
        let greeting = client.read_status_line().await?;
        check_greeting(greeting)?;
        if let Some(login) = &server.login {
            client.authenticate(login, password).await?;
        }
        Ok(client)
    }

    /// True when AUTHINFO completed successfully.
    pub fn is_authenticated(&self) -> bool {
        self.authenticated
    }

    async fn send_line(&mut self, line: &str) -> Result<(), NntpError> {
        tracing::debug!(
            target: "pan_rs::nntp",
            command = %redact_nntp_line(line),
            "C:"
        );
        self.stream.write_all(line.as_bytes()).await?;
        self.stream.write_all(b"\r\n").await?;
        self.stream.flush().await?;
        Ok(())
    }

    async fn read_status_line(&mut self) -> Result<NntpReply, NntpError> {
        let mut line = Vec::new();
        let read = self.stream.read_until(b'\n', &mut line).await?;
        if read == 0 {
            return Err(NntpError::InvalidResponse(
                "connection closed by Server".to_string(),
            ));
        }
        parse_status_line(&line)
    }

    async fn read_multiline(&mut self) -> Result<Vec<Vec<u8>>, NntpError> {
        let mut lines = Vec::new();
        loop {
            let mut line = Vec::new();
            let read = self.stream.read_until(b'\n', &mut line).await?;
            if read == 0 {
                return Err(NntpError::InvalidResponse(
                    "connection closed in multi-line response".to_string(),
                ));
            }
            strip_line_end(&mut line);
            if line == b"." {
                break;
            }
            if line.starts_with(b".") {
                line.remove(0);
            }
            lines.push(line);
        }
        Ok(lines)
    }

    /// Send a command and read one status line.
    pub async fn command(&mut self, command: &str) -> Result<NntpReply, NntpError> {
        self.send_line(command).await?;
        let mut reply = self.read_status_line().await?;
        tracing::debug!(
            target: "pan_rs::nntp",
            code = reply.code,
            "S: status"
        );
        reply.lines.clear();
        Ok(reply)
    }

    /// Send a command and read a multi-line response on success.
    pub async fn command_multiline(&mut self, command: &str) -> Result<NntpReply, NntpError> {
        self.send_line(command).await?;
        let mut reply = self.read_status_line().await?;
        tracing::debug!(
            target: "pan_rs::nntp",
            code = reply.code,
            "S: status"
        );
        if (100..300).contains(&reply.code) {
            reply.lines = self.read_multiline().await?;
        } else {
            reply.lines.clear();
        }
        Ok(reply)
    }

    pub async fn authenticate(
        &mut self,
        login: &str,
        password: Option<&str>,
    ) -> Result<(), NntpError> {
        let command = format!("AUTHINFO USER {login}");
        let reply = self.command(&command).await?;
        if reply.code == 281 {
            self.authenticated = true;
            return Ok(());
        }
        if reply.code != 381 {
            return Err(NntpError::UnexpectedStatus {
                command: redact_nntp_line(&command),
                expected: "281 or 381".to_string(),
                got: reply.code,
            });
        }
        let Some(password) = password else {
            return Err(NntpError::AuthRequired);
        };
        let command = format!("AUTHINFO PASS {password}");
        let reply = self.command(&command).await?;
        if reply.code == 281 {
            self.authenticated = true;
            Ok(())
        } else {
            Err(NntpError::UnexpectedStatus {
                command: "AUTHINFO PASS <redacted>".to_string(),
                expected: "281".to_string(),
                got: reply.code,
            })
        }
    }

    /// Read the Server capabilities.
    pub async fn capabilities(&mut self) -> Result<Vec<String>, NntpError> {
        let reply = self.command_multiline("CAPABILITIES").await?;
        if reply.code != 101 {
            return Err(NntpError::UnexpectedStatus {
                command: "CAPABILITIES".to_string(),
                expected: "101".to_string(),
                got: reply.code,
            });
        }
        Ok(reply
            .lines
            .into_iter()
            .map(|line| String::from_utf8_lossy(&line).into_owned())
            .collect())
    }

    /// Select a Newsgroup.
    pub async fn group(&mut self, newsgroup: &NewsgroupName) -> Result<GroupStatus, NntpError> {
        let command = format!("GROUP {}", newsgroup.as_str());
        let reply = self.command(&command).await?;
        if reply.code != 211 {
            return Err(NntpError::UnexpectedStatus {
                command,
                expected: "211".to_string(),
                got: reply.code,
            });
        }
        let mut parts = reply.text.split_whitespace();
        let count = parts
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .ok_or_else(|| NntpError::InvalidResponse("GROUP count is not a number".to_string()))?;
        let low = parts
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .ok_or_else(|| NntpError::InvalidResponse("GROUP low is not a number".to_string()))?;
        let high = parts
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .ok_or_else(|| NntpError::InvalidResponse("GROUP high is not a number".to_string()))?;
        Ok(GroupStatus {
            count,
            low: ArticleNumber(low),
            high: ArticleNumber(high),
            newsgroup: newsgroup.clone(),
        })
    }

    async fn fetch_expected(&mut self, command: &str, expected: u16) -> Result<Vec<u8>, NntpError> {
        let reply = self.command_multiline(command).await?;
        if reply.code != expected {
            return Err(NntpError::UnexpectedStatus {
                command: redact_nntp_line(command),
                expected: expected.to_string(),
                got: reply.code,
            });
        }
        let mut out = Vec::new();
        for line in reply.lines {
            out.extend_from_slice(&line);
            out.extend_from_slice(b"\r\n");
        }
        Ok(out)
    }

    /// Fetch a full Article by Article Number.
    pub async fn article_by_number(&mut self, number: ArticleNumber) -> Result<Vec<u8>, NntpError> {
        let command = format!("ARTICLE {}", number.get());
        self.fetch_expected(&command, 220).await
    }

    /// Fetch a full Article by Message-ID.
    pub async fn article_by_message_id(
        &mut self,
        message_id: &MessageId,
    ) -> Result<Vec<u8>, NntpError> {
        let command = format!("ARTICLE {}", message_id.as_str());
        self.fetch_expected(&command, 220).await
    }

    /// Fetch a Header Block by Article Number.
    pub async fn head_by_number(&mut self, number: ArticleNumber) -> Result<Vec<u8>, NntpError> {
        let command = format!("HEAD {}", number.get());
        self.fetch_expected(&command, 221).await
    }

    /// Fetch a Header Block by Message-ID.
    pub async fn head_by_message_id(
        &mut self,
        message_id: &MessageId,
    ) -> Result<Vec<u8>, NntpError> {
        let command = format!("HEAD {}", message_id.as_str());
        self.fetch_expected(&command, 221).await
    }

    /// Fetch an Article body by Article Number.
    pub async fn body_by_number(&mut self, number: ArticleNumber) -> Result<Vec<u8>, NntpError> {
        let command = format!("BODY {}", number.get());
        self.fetch_expected(&command, 222).await
    }

    /// Fetch an Article body by Message-ID.
    pub async fn body_by_message_id(
        &mut self,
        message_id: &MessageId,
    ) -> Result<Vec<u8>, NntpError> {
        let command = format!("BODY {}", message_id.as_str());
        self.fetch_expected(&command, 222).await
    }

    /// Fetch XOVER lines for an Article Number range.
    pub async fn xover(
        &mut self,
        low: ArticleNumber,
        high: ArticleNumber,
    ) -> Result<Vec<Vec<u8>>, NntpError> {
        let command = format!("XOVER {} {}", low.get(), high.get());
        let reply = self.command_multiline(&command).await?;
        if reply.code != 224 {
            return Err(NntpError::UnexpectedStatus {
                command,
                expected: "224".to_string(),
                got: reply.code,
            });
        }
        Ok(reply.lines)
    }

    /// Post one Article body. The raw Article must use lines separated by LF
    /// or CRLF. Lines that start with '.' are dot-stuffed for transport.
    pub async fn post(&mut self, raw_article: &[u8]) -> Result<(), NntpError> {
        let reply = self.command("POST").await?;
        if reply.code != 340 {
            return Err(NntpError::UnexpectedStatus {
                command: "POST".to_string(),
                expected: "340".to_string(),
                got: reply.code,
            });
        }
        tracing::debug!(target: "pan_rs::nntp", bytes = raw_article.len(), "C: [article body redacted]");
        let mut lines: Vec<&[u8]> = raw_article.split(|byte| *byte == b'\n').collect();
        if lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
        for line in lines {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if line.starts_with(b".") {
                self.stream.write_all(b".").await?;
            }
            self.stream.write_all(line).await?;
            self.stream.write_all(b"\r\n").await?;
        }
        self.stream.write_all(b".\r\n").await?;
        self.stream.flush().await?;
        let reply = self.read_status_line().await?;
        if reply.code != 240 {
            return Err(NntpError::UnexpectedStatus {
                command: "POST body".to_string(),
                expected: "240".to_string(),
                got: reply.code,
            });
        }
        Ok(())
    }

    /// Send QUIT and close the connection.
    pub async fn quit(mut self) -> Result<(), NntpError> {
        let reply = self.command("QUIT").await?;
        if reply.code != 205 {
            return Err(NntpError::UnexpectedStatus {
                command: "QUIT".to_string(),
                expected: "205".to_string(),
                got: reply.code,
            });
        }
        self.stream.shutdown().await?;
        Ok(())
    }
}

fn check_greeting(reply: NntpReply) -> Result<(), NntpError> {
    if reply.code == 200 || reply.code == 201 {
        Ok(())
    } else {
        Err(NntpError::UnexpectedStatus {
            command: "<greeting>".to_string(),
            expected: "200 or 201".to_string(),
            got: reply.code,
        })
    }
}

fn parse_status_line(raw: &[u8]) -> Result<NntpReply, NntpError> {
    let mut line = raw.to_vec();
    strip_line_end(&mut line);
    let text = String::from_utf8_lossy(&line).into_owned();
    if line.len() < 3 || !line[..3].iter().all(u8::is_ascii_digit) {
        return Err(NntpError::InvalidResponse(
            "status line has no three-digit code".to_string(),
        ));
    }
    let code = text[..3]
        .parse::<u16>()
        .map_err(|_| NntpError::InvalidResponse("bad status code".to_string()))?;
    if line.len() > 3 && line[3] != b' ' && line[3] != b'-' {
        return Err(NntpError::InvalidResponse(
            "status line code is not followed by a space".to_string(),
        ));
    }
    let text = if line.len() > 4 {
        text[4..].to_string()
    } else {
        String::new()
    };
    Ok(NntpReply {
        code,
        text,
        lines: Vec::new(),
    })
}

fn strip_line_end(line: &mut Vec<u8>) {
    if line.last() == Some(&b'\n') {
        line.pop();
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
}

async fn read_raw_status_line<S: AsyncRead + Unpin>(
    stream: &mut S,
) -> Result<NntpReply, NntpError> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte).await?;
        if byte[0] == b'\n' {
            break;
        }
        line.push(byte[0]);
        if line.len() > 64 * 1024 {
            return Err(NntpError::InvalidResponse(
                "status line is too long".to_string(),
            ));
        }
    }
    parse_status_line(&line)
}

#[allow(deprecated)]
async fn tls_connect(
    tcp: TcpStream,
    host: &str,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>, NntpError> {
    let provider = tokio_rustls::rustls::crypto::ring::default_provider();
    let _ = provider.clone().install_default();
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|err| NntpError::Tls(err.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(config));
    let server_name = ServerName::try_from(host.to_string())
        .map_err(|_| NntpError::InvalidHost(host.to_string()))?;
    connector
        .connect(server_name, tcp)
        .await
        .map_err(|err| NntpError::Tls(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection_limit::ConnectionLimit;
    use tokio::net::TcpListener;

    async fn spawn_mock<F>(server: F) -> (String, u16)
    where
        F: FnOnce(
                tokio::net::TcpStream,
            ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
            + Send
            + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            server(stream).await;
        });
        (addr.ip().to_string(), addr.port())
    }

    #[tokio::test]
    async fn plain_connect_commands_and_fetch() {
        let (host, port) = spawn_mock(|stream| {
            Box::pin(async move {
                let (read, mut write) = tokio::io::split(stream);
                let mut read = BufReader::new(read);
                let mut line = String::new();
                write.write_all(b"200 mock ready\r\n").await.unwrap();
                read.read_line(&mut line).await.unwrap();
                assert_eq!(line, "CAPABILITIES\r\n");
                write
                    .write_all(b"101 Capability list:\r\nVERSION 2\r\n.\r\n")
                    .await
                    .unwrap();
                line.clear();
                read.read_line(&mut line).await.unwrap();
                assert_eq!(line, "GROUP alt.test\r\n");
                write.write_all(b"211 3 10 12 alt.test\r\n").await.unwrap();
                line.clear();
                read.read_line(&mut line).await.unwrap();
                assert_eq!(line, "ARTICLE 10\r\n");
                write
                    .write_all(
                        b"220 10 <a@b.c> article\r\nSubject: hi\r\nMessage-ID: <a@b.c>\r\n\r\nbody\r\n..dot\r\n.\r\n",
                    )
                    .await
                    .unwrap();
                line.clear();
                read.read_line(&mut line).await.unwrap();
                assert_eq!(line, "XOVER 10 12\r\n");
                write
                    .write_all(b"224 overview\r\n10\t<a@b.c>\thi\r\n.\r\n")
                    .await
                    .unwrap();
                line.clear();
                read.read_line(&mut line).await.unwrap();
                assert_eq!(line, "QUIT\r\n");
                write.write_all(b"205 bye\r\n").await.unwrap();
            })
        })
        .await;

        let server = ServerConfig {
            name: "mock".to_string(),
            host,
            port,
            tls: TlsMode::None,
            login: None,
            connection_limit: ConnectionLimit::DEFAULT,
            subscriptions: Vec::new(),
        };
        let mut client = NntpClient::connect(&server, None).await.unwrap();
        assert!(!client.is_authenticated());
        assert_eq!(client.capabilities().await.unwrap(), vec!["VERSION 2"]);
        let status = client
            .group(&"alt.test".parse::<NewsgroupName>().unwrap())
            .await
            .unwrap();
        assert_eq!(status.count, 3);
        assert_eq!(status.low, ArticleNumber(10));
        assert_eq!(status.high, ArticleNumber(12));
        assert_eq!(status.newsgroup.as_str(), "alt.test");

        let article = client.article_by_number(ArticleNumber(10)).await.unwrap();
        let article = crate::Article::parse(&article).unwrap();
        assert_eq!(article.headers().get("Subject"), Some("hi"));
        assert_eq!(article.body(), b"body\r\n.dot\r\n");

        let overview = client
            .xover(ArticleNumber(10), ArticleNumber(12))
            .await
            .unwrap();
        assert_eq!(overview.len(), 1);
        assert_eq!(overview[0], b"10\t<a@b.c>\thi");
        client.quit().await.unwrap();
    }

    #[tokio::test]
    async fn auth_and_redacted_errors() {
        let (host, port) = spawn_mock(|stream| {
            Box::pin(async move {
                let (read, mut write) = tokio::io::split(stream);
                let mut read = BufReader::new(read);
                let mut line = String::new();
                write.write_all(b"200 ready\r\n").await.unwrap();
                read.read_line(&mut line).await.unwrap();
                assert_eq!(line, "AUTHINFO USER alice\r\n");
                write.write_all(b"381 more\r\n").await.unwrap();
                line.clear();
                read.read_line(&mut line).await.unwrap();
                assert_eq!(line, "AUTHINFO PASS secret-pass\r\n");
                write.write_all(b"481 bad password\r\n").await.unwrap();
                line.clear();
                read.read_line(&mut line).await.unwrap();
                assert_eq!(line, "QUIT\r\n");
                write.write_all(b"205 bye\r\n").await.unwrap();
            })
        })
        .await;
        let server = ServerConfig {
            name: "mock".to_string(),
            host,
            port,
            tls: TlsMode::None,
            login: Some("alice".to_string()),
            connection_limit: ConnectionLimit::DEFAULT,
            subscriptions: Vec::new(),
        };
        let err = match NntpClient::connect(&server, Some("secret-pass")).await {
            Ok(_) => panic!("expected auth failure"),
            Err(err) => err,
        };
        let text = err.to_string();
        assert!(text.contains("AUTHINFO PASS <redacted>"));
        assert!(!text.contains("secret-pass"));
    }

    #[tokio::test]
    async fn auth_ok_and_post_dot_stuffing() {
        let (host, port) = spawn_mock(|stream| {
            Box::pin(async move {
                let (read, mut write) = tokio::io::split(stream);
                let mut read = BufReader::new(read);
                let mut line = String::new();
                write.write_all(b"201 ready\r\n").await.unwrap();
                read.read_line(&mut line).await.unwrap();
                assert_eq!(line, "AUTHINFO USER alice\r\n");
                write.write_all(b"281 ok\r\n").await.unwrap();
                line.clear();
                read.read_line(&mut line).await.unwrap();
                assert_eq!(line, "POST\r\n");
                write.write_all(b"340 send\r\n").await.unwrap();
                let mut body = Vec::new();
                loop {
                    line.clear();
                    read.read_line(&mut line).await.unwrap();
                    body.extend_from_slice(line.as_bytes());
                    if line == ".\r\n" {
                        break;
                    }
                }
                assert_eq!(
                    body,
                    b"Subject: test\r\n\r\n..line one\r\n...line two\r\n.\r\n"
                );
                write.write_all(b"240 posted\r\n").await.unwrap();
                line.clear();
                read.read_line(&mut line).await.unwrap();
                assert_eq!(line, "QUIT\r\n");
                write.write_all(b"205 bye\r\n").await.unwrap();
            })
        })
        .await;
        let server = ServerConfig {
            name: "mock".to_string(),
            host,
            port,
            tls: TlsMode::None,
            login: Some("alice".to_string()),
            connection_limit: ConnectionLimit::DEFAULT,
            subscriptions: Vec::new(),
        };
        let mut client = NntpClient::connect(&server, None).await.unwrap();
        assert!(client.is_authenticated());
        client
            .post(b"Subject: test\n\n.line one\n..line two")
            .await
            .unwrap();
        client.quit().await.unwrap();
    }

    #[test]
    fn parses_status_lines() {
        let reply = parse_status_line(b"200 hello\r\n").unwrap();
        assert_eq!(reply.code, 200);
        assert_eq!(reply.text, "hello");
        assert!(parse_status_line(b"200\r\n").unwrap().is_ok());
        assert!(parse_status_line(b"abc hello\r\n").is_err());
        assert!(parse_status_line(b"200x\r\n").is_err());
    }
}
