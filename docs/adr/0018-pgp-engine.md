# PGP engine: rPGP (`pgp`)

We need OpenPGP sign, verify, encrypt, and decrypt for article bodies in
`pan-core` (ADR 0009). Under ADR 0005 we want a pure-Rust crate. We picked
`pgp` (rPGP) 0.23.1 with default features off, which leaves out the C `bzip2`
compression backend.

## Considered Options

- **rPGP (`pgp`) 0.23.1**: pure Rust, supports key generation, inline signed
  messages, SEIPD v1 encryption, and key passphrases. Built with
  `default-features = false` to keep it pure Rust.
- **`sequoia-openpgp` 2.6.0**: mature, but its default crypto backend uses C
  Nettle, which breaks the ADR 0005 pure-Rust preference and adds build
  requirements.
- **Call `gpg`**: needs an external program and differs between Linux and
  Windows.

## Key storage and passphrases

- Profile keys are stored as ASCII armor at `<profile>/pgp/secret.asc` and
  `<profile>/pgp/public.asc`.
- Passphrases are never written to profile files. They go to `SecretStore`
  under the key fingerprint. `OsKeyringStore` uses the `keyring` crate
  (Linux Secret Service, Windows Credential Manager); `MemorySecretStore` is
  used for tests and headless sessions.
- `PgpKeyStore` resolves the passphrase when it signs or decrypts.

## Consequences

- `pan-core` adds `pgp` and `keyring`; tests use generated Ed25519/Curve25519
  keys and the in-memory secret store, so no desktop keyring is needed in CI.
- `keyring` needs its platform features enabled: `linux-native-sync-persistent`
  and `crypto-rust` on Linux, `windows-native` on Windows.
