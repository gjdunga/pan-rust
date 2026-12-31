# Tokio and rustls for NNTP

The NNTP client must hold several server connections at once, as Pan does, and build the same on Linux and Windows. We decided to use the Tokio multi-thread runtime and `rustls` for TLS. There is no system TLS library dependency.

## Considered Options

- **Blocking threads with `rustls`**: simpler, but scaling to many connections needs manual thread management.
- **System GnuTLS or OpenSSL**: matches Pan, but adds a DLL or package dependency on Windows.

## Consequences

All network I/O is async. The GUI thread never blocks on the network. TLS trust roots come from the `rustls` stack, not from GnuTLS.
