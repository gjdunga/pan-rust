//! Network tests against the real NNTP Server in `test-nntp.csv`.
//! Tests skip when the file is missing. Secrets are never printed.

use std::path::PathBuf;
use std::time::Duration;

use pan_core::{load_test_server, NntpClient, NntpError, TestConfigError, TestServerConfig};
use tokio::time::timeout;

fn repo_config_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("test-nntp.csv")
}

async fn connect_with_timeout(config: &TestServerConfig) -> Result<NntpClient, NntpError> {
    let server = config.server_config();
    match timeout(
        Duration::from_secs(30),
        NntpClient::connect(&server, config.password()),
    )
    .await
    {
        Ok(result) => result,
        Err(_) => Err(NntpError::Cancelled),
    }
}

#[tokio::test]
async fn live_server_connect_capabilities_and_group() {
    let path = repo_config_path();
    let config = match load_test_server(&path) {
        Ok(Some(config)) => config,
        Ok(None) => {
            eprintln!("skipping live NNTP test: test-nntp.csv not found");
            return;
        }
        Err(TestConfigError::Io(err)) => {
            eprintln!("skipping live NNTP test: {err}");
            return;
        }
        Err(err) => panic!("bad test-nntp.csv: {err}"),
    };
    let mut client = connect_with_timeout(&config).await.unwrap();
    let caps = timeout(Duration::from_secs(30), client.capabilities())
        .await
        .expect("capabilities timeout")
        .unwrap();
    assert!(!caps.is_empty());
    if let Some(group) = &config.group {
        let status = timeout(Duration::from_secs(30), client.group(group))
            .await
            .expect("group timeout")
            .unwrap();
        assert_eq!(status.newsgroup, *group);
        if status.count > 0 {
            let head = timeout(Duration::from_secs(30), client.head_by_number(status.high))
                .await
                .expect("head timeout");
            match head {
                Ok(bytes) => assert!(
                    bytes.starts_with(b"From: ")
                        || bytes.starts_with(b"Path: ")
                        || bytes.starts_with(b"Message-ID: ")
                        || bytes.starts_with(b"Subject: ")
                ),
                // Some Servers have gaps at the high Article Number.
                Err(NntpError::UnexpectedStatus { got: 423, .. }) => {}
                Err(err) => panic!("HEAD failed: {err}"),
            }
        }
    }
    let _ = timeout(Duration::from_secs(10), client.quit()).await;
}

#[tokio::test]
async fn live_server_posting_when_enabled() {
    let path = repo_config_path();
    let config = match load_test_server(&path) {
        Ok(Some(config)) => config,
        Ok(None) => return,
        Err(TestConfigError::Io(_)) => return,
        Err(err) => panic!("bad test-nntp.csv: {err}"),
    };
    if !config.allow_post {
        return;
    }
    let Some(group) = config.post_group.as_ref().or(config.group.as_ref()) else {
        return;
    };
    let mut client = connect_with_timeout(&config).await.unwrap();
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let raw = format!(
        "From: Pan Test <pan-test@example.invalid>\r\n\
         Newsgroups: {}\r\n\
         Subject: pan-rs posting test {unique}\r\n\
         Message-ID: <pan-rs-{unique}-{}@example.invalid>\r\n\
         \r\n\
         pan-rs posting test\r\n",
        group.as_str(),
        std::process::id()
    );
    timeout(Duration::from_secs(30), client.post(raw.as_bytes()))
        .await
        .expect("post timeout")
        .unwrap();
    let _ = timeout(Duration::from_secs(10), client.quit()).await;
}
