# Server passwords in the OS keyring

Server passwords never go into the TOML config or the SQLite cache. We use the `keyring` crate: Linux Secret Service on Linux, and Windows Credential Manager on Windows. A user setting turns saving on or off. When the OS keyring is not available or the user turns saving off, the app asks for the password each session.

## Considered Options

- **Encrypted config file**: needs a master password and a crypto design of our own.
- **Plain TOML**: simple, but unsafe.

## Consequences

The app depends on the desktop keyring service on Linux. The keyring entry name is per `Server` and user.
