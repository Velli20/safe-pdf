//! The PDF standard security handler: password authentication, key derivation and the
//! ciphers applied to the strings and streams of a document.
//!
//! [`decryption::DocumentDecryptor`] authenticates against an existing encryption
//! dictionary. [`encryptor::DocumentEncryptor`] is its counterpart for writing: it encrypts
//! new documents with AES-256, and updates to existing ones as they already are.

mod cipher;
pub mod decryption;
mod document_key;
pub mod encryption;
pub mod encryptor;
mod md5_key_derivation;
pub mod permissions;
mod sha2_key_derivation;
mod sha2_password_entries;

pub use decryption::{DecryptionError, DocumentDecryptor};
pub use encryption::{CryptFilterMethod, EncryptDictionary, EncryptionVersion};
pub use encryptor::{DocumentEncryptor, EncryptionError, EncryptionSettings, EntropySource};
pub use permissions::Permissions;
