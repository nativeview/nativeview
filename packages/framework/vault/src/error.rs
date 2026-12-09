//! Error types for [`crate`] vault operations.

use std::fmt;

/// Convenience result alias for vault operations.
pub type VaultResult<T> = Result<T, VaultError>;

/// Errors returned by key generation, keychain persistence, envelope encryption, or key transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultError {
    /// OS entropy source (`getrandom`) failed.
    Randomness(String),
    /// Underlying OS keychain / `SecureStoreBackend` error.
    SecureStore(String),
    /// Invalid key material length or encoding.
    InvalidKey(String),
    /// Recovery key syntax or checksum verification failed.
    InvalidRecoveryKey(String),
    /// Passphrase rejected (e.g. empty passphrase).
    InvalidPassphrase(&'static str),
    /// Envelope header, version, kind, or KDF parameters are malformed or out of safe bounds.
    InvalidEnvelope(String),
    /// Argon2id key derivation failed.
    KdfFailed(String),
    /// AEAD authentication or decryption failed (wrong key/passphrase, domain, AAD, or tampered bytes).
    AuthenticationFailed,
    /// Local filesystem I/O failed.
    Io(String),
}

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Randomness(m) => write!(f, "vault randomness failed: {m}"),
            Self::SecureStore(m) => write!(f, "vault secure-store error: {m}"),
            Self::InvalidKey(m) => write!(f, "invalid vault key: {m}"),
            Self::InvalidRecoveryKey(m) => write!(f, "invalid recovery key: {m}"),
            Self::InvalidPassphrase(m) => write!(f, "invalid passphrase: {m}"),
            Self::InvalidEnvelope(m) => write!(f, "invalid encrypted envelope: {m}"),
            Self::KdfFailed(m) => write!(f, "key derivation failed: {m}"),
            Self::AuthenticationFailed => {
                write!(f, "envelope authentication failed (wrong key/passphrase or corrupted data)")
            }
            Self::Io(m) => write!(f, "vault I/O error: {m}"),
        }
    }
}

impl std::error::Error for VaultError {}
