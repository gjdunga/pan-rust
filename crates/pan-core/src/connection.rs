//! Per-Server Connection Limit and cancellable NNTP connection tasks (ADR 0006,
//! ADR 0015).

use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

use crate::config::ServerConfig;
use crate::connection_limit::ConnectionLimit;
use crate::nntp::{NntpClient, NntpError};

/// One active NNTP connection with a Connection Limit permit. Dropping it
/// returns the permit and closes the connection.
pub struct ManagedConnection {
    pub client: NntpClient,
    _permit: OwnedSemaphorePermit,
}

/// Per-Server Connection Limit gate. Every connection task takes a permit
/// before it connects. A waiting task that is cancelled does not connect.
pub struct ServerConnectionGate {
    server: ServerConfig,
    limit: ConnectionLimit,
    semaphore: Arc<Semaphore>,
}

impl ServerConnectionGate {
    /// Make a gate for one Server.
    pub fn new(server: ServerConfig) -> Self {
        let limit = server.connection_limit;
        ServerConnectionGate {
            server,
            limit,
            semaphore: Arc::new(Semaphore::new(limit.get() as usize)),
        }
    }

    /// The configured Connection Limit.
    pub fn limit(&self) -> ConnectionLimit {
        self.limit
    }

    /// The number of active connections.
    pub fn active_connections(&self) -> usize {
        self.limit.get() as usize - self.semaphore.available_permits()
    }

    /// The Server config for this gate.
    pub fn server(&self) -> &ServerConfig {
        &self.server
    }

    /// Take a permit, connect, and authenticate. Waiting for a permit and the
    /// connect itself both stop when `cancel` fires.
    pub async fn connect(
        &self,
        password: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<ManagedConnection, NntpError> {
        let permit = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(NntpError::Cancelled),
            permit = self.semaphore.clone().acquire_owned() => permit.map_err(|_| {
                NntpError::InvalidResponse("connection gate is closed".to_string())
            })?,
        };
        if cancel.is_cancelled() {
            return Err(NntpError::Cancelled);
        }
        let client = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(NntpError::Cancelled),
            result = NntpClient::connect(&self.server, password) => result?,
        };
        if cancel.is_cancelled() {
            return Err(NntpError::Cancelled);
        }
        Ok(ManagedConnection {
            client,
            _permit: permit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::TlsMode;
    use crate::connection_limit::ConnectionLimit;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    fn server_config(host: String, port: u16, limit: u16) -> ServerConfig {
        ServerConfig {
            name: "mock".to_string(),
            host,
            port,
            tls: TlsMode::None,
            login: None,
            connection_limit: ConnectionLimit::new(limit).unwrap(),
            subscriptions: Vec::new(),
        }
    }

    async fn mock_greeting_server() -> (String, u16) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let (read, mut write) = tokio::io::split(stream);
                    let mut read = BufReader::new(read);
                    let _ = write.write_all(b"200 ready\r\n").await;
                    let mut line = String::new();
                    while read.read_line(&mut line).await.unwrap_or(0) > 0 {
                        if line.starts_with("QUIT") {
                            let _ = write.write_all(b"205 bye\r\n").await;
                            break;
                        }
                        line.clear();
                    }
                });
            }
        });
        (addr.ip().to_string(), addr.port())
    }

    #[tokio::test]
    async fn connection_limit_and_cancel_wait() {
        let (host, port) = mock_greeting_server().await;
        let gate = Arc::new(ServerConnectionGate::new(server_config(host, port, 1)));
        let cancel = CancellationToken::new();
        assert_eq!(gate.limit().get(), 1);
        assert_eq!(gate.active_connections(), 0);

        let first = gate.connect(None, &cancel).await.unwrap();
        assert_eq!(gate.active_connections(), 1);

        let cancelled = CancellationToken::new();
        cancelled.cancel();
        let result = gate.connect(None, &cancelled).await;
        assert!(matches!(result, Err(NntpError::Cancelled)));
        assert_eq!(gate.active_connections(), 1);

        // A waiting task is cancelled while the only permit is held.
        let waiting_cancel = cancel.child_token();
        let wait = tokio::spawn({
            let gate = Arc::clone(&gate);
            let token = waiting_cancel.clone();
            async move { gate.connect(None, &token).await.map(|_| ()) }
        });
        tokio::task::yield_now().await;
        waiting_cancel.cancel();
        assert!(matches!(wait.await.unwrap(), Err(NntpError::Cancelled)));
        assert_eq!(gate.active_connections(), 1);

        drop(first);
        assert_eq!(gate.active_connections(), 0);
        let second = gate.connect(None, &cancel).await.unwrap();
        assert_eq!(gate.active_connections(), 1);
        second.client.quit().await.unwrap();
    }
}
