//! The PDF standard security handler: password authentication, key derivation and the
//! ciphers applied to the strings and streams of a document.
//!
//! [`decryption::DocumentDecryptor`] authenticates against an existing encryption
//! dictionary. [`encryptor::DocumentEncryptor`] is its counterpart for writing; its
//! operations are not implemented yet.

mod cipher;
pub mod decryption;
pub mod encryption;
pub mod encryptor;
mod md5_key_derivation;
pub mod permissions;
mod sha2_key_derivation;

pub use decryption::{DecryptionError, DocumentDecryptor};
pub use encryption::{CryptFilterMethod, EncryptDictionary, EncryptionVersion};
pub use encryptor::{DocumentEncryptor, EncryptionError, EncryptionSettings, EntropySource};
pub use permissions::Permissions;
