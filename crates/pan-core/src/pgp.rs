//! OpenPGP signing, encryption, key storage, and passphrases.
//!
//! Uses the pure-Rust `pgp` (rPGP) crate and the `keyring` crate. Profile
//! keys live under `<profile>/pgp/`; passphrases go to the OS keyring through
//! the [`SecretStore`] trait (ADR 0008, ADR 0009, ADR 0018).

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use pgp::composed::{
    ArmorOptions, Deserializable, EncryptionCaps, KeyType, Message, MessageBuilder,
    SecretKeyParamsBuilder, SignedPublicKey, SignedSecretKey, SubkeyParamsBuilder,
};
use pgp::crypto::ecc_curve::ECCCurve;
use pgp::crypto::hash::HashAlgorithm;
use pgp::crypto::sym::SymmetricKeyAlgorithm;
use pgp::types::{KeyDetails, Password};

/// The error for PGP operations.
#[derive(Debug)]
pub enum PgpError {
    /// Error from the OpenPGP engine.
    Pgp(pgp::errors::Error),
    /// Error from the OS keyring.
    Keyring(keyring::Error),
    /// File I/O error.
    Io(std::io::Error),
    /// The key has no encryption subkey.
    NoEncryptionKey,
    /// The profile has no saved key.
    MissingKey,
    /// Invalid key data.
    InvalidKey(String),
}

impl fmt::Display for PgpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PgpError::Pgp(err) => write!(f, "OpenPGP error: {err}"),
            PgpError::Keyring(err) => write!(f, "keyring error: {err}"),
            PgpError::Io(err) => write!(f, "PGP I/O error: {err}"),
            PgpError::NoEncryptionKey => f.write_str("the public key has no encryption subkey"),
            PgpError::MissingKey => f.write_str("the profile has no PGP key"),
            PgpError::InvalidKey(text) => write!(f, "invalid PGP key: {text}"),
        }
    }
}

impl std::error::Error for PgpError {}

impl From<pgp::errors::Error> for PgpError {
    fn from(value: pgp::errors::Error) -> Self {
        PgpError::Pgp(value)
    }
}

impl From<keyring::Error> for PgpError {
    fn from(value: keyring::Error) -> Self {
        PgpError::Keyring(value)
    }
}

impl From<std::io::Error> for PgpError {
    fn from(value: std::io::Error) -> Self {
        PgpError::Io(value)
    }
}

/// Storage for key passphrases. The OS keyring is used in the app; tests use
/// [`MemorySecretStore`].
pub trait SecretStore: Send + Sync {
    /// Get a passphrase for an account. `Ok(None)` means no stored secret.
    fn get(&self, account: &str) -> Result<Option<String>, PgpError>;
    /// Store a passphrase for an account.
    fn set(&self, account: &str, secret: &str) -> Result<(), PgpError>;
    /// Remove the stored passphrase for an account.
    fn delete(&self, account: &str) -> Result<(), PgpError>;
}

/// Passphrase storage in the OS keyring (Linux Secret Service, Windows
/// Credential Manager).
#[derive(Clone, Debug)]
pub struct OsKeyringStore {
    service: String,
}

impl Default for OsKeyringStore {
    fn default() -> Self {
        OsKeyringStore {
            service: "pan-rs-pgp".to_string(),
        }
    }
}

impl OsKeyringStore {
    /// Make a keyring store with a custom service name.
    pub fn new(service: impl Into<String>) -> Self {
        OsKeyringStore {
            service: service.into(),
        }
    }
}

impl SecretStore for OsKeyringStore {
    fn get(&self, account: &str) -> Result<Option<String>, PgpError> {
        let entry = keyring::Entry::new(&self.service, account)?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), PgpError> {
        let entry = keyring::Entry::new(&self.service, account)?;
        entry.set_password(secret)?;
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), PgpError> {
        let entry = keyring::Entry::new(&self.service, account)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err.into()),
        }
    }
}

/// In-memory passphrase storage for tests and headless sessions.
#[derive(Clone, Debug, Default)]
pub struct MemorySecretStore {
    secrets: Arc<Mutex<HashMap<String, String>>>,
}

impl MemorySecretStore {
    /// Make an empty in-memory store.
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, account: &str) -> Result<Option<String>, PgpError> {
        Ok(self
            .secrets
            .lock()
            .map_err(|_| PgpError::InvalidKey("secret store lock poisoned".to_string()))?
            .get(account)
            .cloned())
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), PgpError> {
        self.secrets
            .lock()
            .map_err(|_| PgpError::InvalidKey("secret store lock poisoned".to_string()))?
            .insert(account.to_string(), secret.to_string());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), PgpError> {
        self.secrets
            .lock()
            .map_err(|_| PgpError::InvalidKey("secret store lock poisoned".to_string()))?
            .remove(account);
        Ok(())
    }
}

/// Generate an OpenPGP key pair with a signing primary key and an encryption
/// subkey. The passphrase encrypts the secret key material.
pub fn generate_key(user_id: &str, passphrase: Option<&str>) -> Result<SignedSecretKey, PgpError> {
    let mut encryptkey = SubkeyParamsBuilder::default();
    encryptkey
        .key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
        .can_sign(false)
        .can_encrypt(EncryptionCaps::All)
        .can_authenticate(false)
        .passphrase(passphrase.map(str::to_string));

    let mut key_params = SecretKeyParamsBuilder::default();
    key_params
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .can_encrypt(EncryptionCaps::None)
        .primary_user_id(user_id.into())
        .passphrase(passphrase.map(str::to_string))
        .subkeys(vec![encryptkey
            .build()
            .map_err(|err| PgpError::InvalidKey(err.to_string()))?]);

    let params = key_params
        .build()
        .map_err(|err| PgpError::InvalidKey(err.to_string()))?;
    let mut rng = rand::rng();
    let key = params.generate(&mut rng)?;
    Ok(key)
}

/// Sign an article body as an inline OpenPGP signed message.
pub fn sign_body(
    secret_key: &SignedSecretKey,
    passphrase: &str,
    body: &[u8],
) -> Result<Vec<u8>, PgpError> {
    let mut rng = rand::rng();
    let mut builder = MessageBuilder::from_bytes("", body.to_vec());
    builder.sign(
        &secret_key.primary_key,
        passphrase.into(),
        HashAlgorithm::Sha256,
    );
    let signed = builder.to_vec(&mut rng)?;
    Ok(signed)
}

/// Verify an inline signed body and return the plaintext body.
pub fn verify_signed_body(
    public_key: &SignedPublicKey,
    signed: &[u8],
) -> Result<Vec<u8>, PgpError> {
    let mut message = Message::from_bytes(signed)?;
    if message.is_compressed() {
        message = message.decompress()?;
    }
    // Reading the whole message finishes the signature hash.
    let data = message.as_data_vec()?;
    message.verify(&public_key.primary_key)?;
    Ok(data)
}

fn encryption_subkey(
    cert: &SignedPublicKey,
) -> Result<&pgp::composed::SignedPublicSubKey, PgpError> {
    cert.public_subkeys
        .iter()
        .find(|subkey| subkey.algorithm().can_encrypt())
        .ok_or(PgpError::NoEncryptionKey)
}

/// Encrypt an article body to the public key's encryption subkey.
pub fn encrypt_body(public_key: &SignedPublicKey, body: &[u8]) -> Result<Vec<u8>, PgpError> {
    let encryption_key = encryption_subkey(public_key)?;
    let mut rng = rand::rng();
    let mut builder = MessageBuilder::from_bytes("", body.to_vec())
        .seipd_v1(&mut rng, SymmetricKeyAlgorithm::AES256);
    builder.encrypt_to_key(&mut rng, encryption_key)?;
    let encrypted = builder.to_vec(&mut rng)?;
    Ok(encrypted)
}

/// Decrypt an encrypted body with the secret key and passphrase.
pub fn decrypt_body(
    secret_key: &SignedSecretKey,
    passphrase: &str,
    encrypted: &[u8],
) -> Result<Vec<u8>, PgpError> {
    let mut message = Message::from_bytes(encrypted)?.decrypt(&passphrase.into(), secret_key)?;
    if message.is_compressed() {
        message = message.decompress()?;
    }
    Ok(message.as_data_vec()?)
}

/// A key pair and passphrase store in one profile directory.
#[derive(Clone)]
pub struct PgpKeyStore {
    pgp_dir: PathBuf,
    secrets: Arc<dyn SecretStore>,
}

impl fmt::Debug for PgpKeyStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PgpKeyStore")
            .field("pgp_dir", &self.pgp_dir)
            .finish()
    }
}

impl PgpKeyStore {
    /// Make a store under `<profile_dir>/pgp` with the given passphrase store.
    pub fn new(profile_dir: impl AsRef<Path>, secrets: Arc<dyn SecretStore>) -> Self {
        PgpKeyStore {
            pgp_dir: profile_dir.as_ref().join("pgp"),
            secrets,
        }
    }

    /// Make a store that uses the OS keyring for passphrases.
    pub fn os(profile_dir: impl AsRef<Path>) -> Self {
        Self::new(profile_dir, Arc::new(OsKeyringStore::default()))
    }

    fn secret_path(&self) -> PathBuf {
        self.pgp_dir.join("secret.asc")
    }

    fn public_path(&self) -> PathBuf {
        self.pgp_dir.join("public.asc")
    }

    /// Save a key pair in the profile. The passphrase, when present, goes to
    /// the secret store under the key fingerprint.
    pub fn save_key(
        &self,
        secret_key: &SignedSecretKey,
        passphrase: Option<&str>,
    ) -> Result<String, PgpError> {
        fs::create_dir_all(&self.pgp_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.pgp_dir, fs::Permissions::from_mode(0o700));
        }
        let public_key = secret_key.to_public_key();
        let secret_armor = secret_key.to_armored_string(ArmorOptions::default())?;
        let public_armor = public_key.to_armored_string(ArmorOptions::default())?;
        let secret_path = self.secret_path();
        fs::write(&secret_path, secret_armor)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&secret_path, fs::Permissions::from_mode(0o600))?;
        }
        fs::write(self.public_path(), public_armor)?;
        let fingerprint = secret_key.fingerprint().to_string();
        match passphrase {
            Some(secret) if !secret.is_empty() => self.secrets.set(&fingerprint, secret)?,
            _ => self.secrets.delete(&fingerprint)?,
        }
        Ok(fingerprint)
    }

    /// Load the secret key from the profile.
    pub fn load_secret_key(&self) -> Result<SignedSecretKey, PgpError> {
        let path = self.secret_path();
        if !path.is_file() {
            return Err(PgpError::MissingKey);
        }
        let text = fs::read_to_string(path)?;
        let (key, _headers) = SignedSecretKey::from_string(&text)?;
        key.verify_bindings()?;
        Ok(key)
    }

    /// Load the public key from the profile, or derive it from the secret key
    /// when only the secret key file exists.
    pub fn load_public_key(&self) -> Result<SignedPublicKey, PgpError> {
        let path = self.public_path();
        if path.is_file() {
            let text = fs::read_to_string(path)?;
            let (key, _headers) = SignedPublicKey::from_string(&text)?;
            key.verify_bindings()?;
            return Ok(key);
        }
        Ok(self.load_secret_key()?.to_public_key())
    }

    /// Get the key passphrase from the secret store. A missing entry means an
    /// empty passphrase.
    pub fn passphrase_for(&self, secret_key: &SignedSecretKey) -> Result<Password, PgpError> {
        let fingerprint = secret_key.fingerprint().to_string();
        Ok(self.secrets.get(&fingerprint)?.unwrap_or_default().into())
    }

    /// Remove the profile key files and the stored passphrase.
    pub fn delete_key(&self) -> Result<(), PgpError> {
        let fingerprint = self.stored_fingerprint();
        for path in [self.secret_path(), self.public_path()] {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            }
        }
        if let Some(fingerprint) = fingerprint {
            self.secrets.delete(&fingerprint)?;
        }
        Ok(())
    }

    fn stored_fingerprint(&self) -> Option<String> {
        if let Ok(key) = self.load_secret_key() {
            return Some(key.fingerprint().to_string());
        }
        let text = fs::read_to_string(self.public_path()).ok()?;
        let (key, _headers) = SignedPublicKey::from_string(&text).ok()?;
        Some(key.fingerprint().to_string())
    }

    /// Sign a body with the profile key and its stored passphrase.
    pub fn sign_body(&self, body: &[u8]) -> Result<Vec<u8>, PgpError> {
        let key = self.load_secret_key()?;
        let passphrase = self.passphrase_for(&key)?;
        sign_body(&key, &passphrase_to_str(&passphrase), body)
    }

    /// Verify a signed body with the profile public key.
    pub fn verify_signed_body(&self, signed: &[u8]) -> Result<Vec<u8>, PgpError> {
        let key = self.load_public_key()?;
        verify_signed_body(&key, signed)
    }

    /// Encrypt a body with the profile public key.
    pub fn encrypt_body(&self, body: &[u8]) -> Result<Vec<u8>, PgpError> {
        let key = self.load_public_key()?;
        encrypt_body(&key, body)
    }

    /// Decrypt a body with the profile key and its stored passphrase.
    pub fn decrypt_body(&self, encrypted: &[u8]) -> Result<Vec<u8>, PgpError> {
        let key = self.load_secret_key()?;
        let passphrase = self.passphrase_for(&key)?;
        decrypt_body(&key, &passphrase_to_str(&passphrase), encrypted)
    }
}

fn passphrase_to_str(password: &Password) -> String {
    String::from_utf8_lossy(&password.read()).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_key(passphrase: Option<&str>) -> SignedSecretKey {
        generate_key("Pan Test <pan-test@example.org>", passphrase).unwrap()
    }

    fn temp_dir(name: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "pan-rs-pgp-{}-{}-{}",
            name,
            std::process::id(),
            unique
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sign_verify_and_bad_input() {
        let key = test_key(Some("passphrase"));
        let public = key.to_public_key();
        let body = b"Usenet article body\nwith two lines\n";
        let signed = sign_body(&key, "passphrase", body).unwrap();
        assert_eq!(verify_signed_body(&public, &signed).unwrap(), body);

        // A different body or tampered signed message must fail.
        let mut tampered = signed.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        assert!(verify_signed_body(&public, &tampered).is_err());
        assert!(verify_signed_body(&public, b"not a pgp message").is_err());

        // Wrong passphrase cannot sign.
        assert!(sign_body(&key, "wrong", body).is_err());

        // A different key must not verify this signature.
        let other = test_key(None);
        let other_public = other.to_public_key();
        assert!(verify_signed_body(&other_public, &signed).is_err());
    }

    #[test]
    fn encrypt_decrypt_and_bad_input() {
        let key = test_key(Some("passphrase"));
        let public = key.to_public_key();
        let body = b"Secret article body\x00binary-safe";
        let encrypted = encrypt_body(&public, body).unwrap();
        assert_ne!(encrypted, body);
        assert_eq!(decrypt_body(&key, "passphrase", &encrypted).unwrap(), body);

        assert!(decrypt_body(&key, "wrong", &encrypted).is_err());
        assert!(decrypt_body(&key, "passphrase", b"not encrypted").is_err());

        // Encrypting with a key that has no encryption subkey fails cleanly.
        let no_encryption = generate_key_without_encryption();
        assert!(matches!(
            encrypt_body(&no_encryption, body),
            Err(PgpError::NoEncryptionKey)
        ));
    }

    fn generate_key_without_encryption() -> SignedPublicKey {
        let mut key_params = SecretKeyParamsBuilder::default();
        key_params
            .key_type(KeyType::Ed25519Legacy)
            .can_certify(true)
            .can_sign(true)
            .can_encrypt(EncryptionCaps::None)
            .primary_user_id("No Encrypt <no-encrypt@example.org>".into());
        let params = key_params.build().unwrap();
        let mut rng = rand::rng();
        let key = params.generate(&mut rng).unwrap();
        key.to_public_key()
    }

    #[test]
    fn profile_key_store_uses_secret_store() {
        let dir = temp_dir("store");
        let memory = Arc::new(MemorySecretStore::new());
        let key = test_key(Some("passphrase"));
        let public = key.to_public_key();
        let fingerprint = key.fingerprint().to_string();

        let store = PgpKeyStore::new(&dir, memory.clone());
        let saved = store.save_key(&key, Some("passphrase")).unwrap();
        assert_eq!(saved, fingerprint);
        assert!(dir.join("pgp/secret.asc").is_file());
        assert!(dir.join("pgp/public.asc").is_file());
        assert_eq!(
            memory.get(&fingerprint).unwrap().as_deref(),
            Some("passphrase")
        );

        let loaded = store.load_secret_key().unwrap();
        assert_eq!(loaded.fingerprint(), key.fingerprint());
        let loaded_public = store.load_public_key().unwrap();
        assert_eq!(loaded_public.fingerprint(), public.fingerprint());

        let body = b"profile key body";
        let signed = store.sign_body(body).unwrap();
        assert_eq!(store.verify_signed_body(&signed).unwrap(), body);
        assert_eq!(verify_signed_body(&public, &signed).unwrap(), body);

        let encrypted = store.encrypt_body(body).unwrap();
        assert_eq!(store.decrypt_body(&encrypted).unwrap(), body);
        assert_eq!(decrypt_body(&key, "passphrase", &encrypted).unwrap(), body);

        // A fresh store over the same profile and secret store still works.
        let reopened = PgpKeyStore::new(&dir, memory.clone());
        assert_eq!(
            reopened.passphrase_for(&key).unwrap().read().as_slice(),
            b"passphrase"
        );

        // Saving without a passphrase removes the stored secret.
        let store_unencrypted = test_key(None);
        let fp2 = store.save_key(&store_unencrypted, None).unwrap();
        assert_eq!(memory.get(&fp2).unwrap(), None);

        // Delete removes files and the stored passphrase.
        store.save_key(&key, Some("passphrase")).unwrap();
        store.delete_key().unwrap();
        assert!(!dir.join("pgp/secret.asc").exists());
        assert!(!dir.join("pgp/public.asc").exists());
        assert_eq!(memory.get(&fingerprint).unwrap(), None);
        assert!(matches!(store.load_secret_key(), Err(PgpError::MissingKey)));
        let _ = fs::remove_dir_all(&dir);
    }
}
