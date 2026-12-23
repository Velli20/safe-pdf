//! Encryption of the strings and streams of a document being written.
#![expect(unused_variables, reason = "the operations are stubs")]

use pdf_object_reader::{
    BoxedError, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};
use thiserror::Error;

use crate::{
    decryption::DocumentDecryptor, encryption::CryptFilterMethod, permissions::Permissions,
};

/// Errors raised while encrypting a document.
#[derive(Debug, Error)]
pub enum EncryptionError {
    /// The host's entropy source could not supply random bytes.
    #[error("the entropy source failed: {0}")]
    Entropy(#[source] BoxedError),
    /// A password contains characters the SASLprep profile prohibits.
    #[error("the password contains characters that are not allowed")]
    ProhibitedPassword,
}

/// Cryptographically secure random bytes, supplied by the host.
///
/// File keys, salts and AES initialization vectors come from here, so a predictable
/// source makes the encryption worthless.
pub trait EntropySource {
    /// Fills `buffer` with random bytes.
    ///
    /// # Errors
    /// Returns the host's error when no randomness is available.
    fn fill(&mut self, buffer: &mut [u8]) -> Result<(), BoxedError>;
}

/// How a new document is encrypted. The algorithm is always AES-256 (revision 6), the only
/// one PDF 2.0 does not deprecate.
#[derive(Clone)]
pub struct EncryptionSettings {
    /// The password that opens the document with [`Self::permissions`]; empty to open
    /// without asking for one.
    pub user_password: String,
    /// The password that opens the document with every permission.
    pub owner_password: String,
    /// What a reader who gave the user password may do.
    pub permissions: Permissions,
    /// Whether the XMP metadata stream is encrypted too.
    pub encrypt_metadata: bool,
}

/// Encrypts the indirect objects of one document.
///
/// Cross-reference streams, the encryption dictionary itself and the `/Contents` of a
/// signature are never encrypted.
#[expect(dead_code, reason = "read once encryption is implemented")]
pub struct DocumentEncryptor {
    /// The file encryption key.
    file_key: Vec<u8>,
    /// Whether metadata streams are encrypted.
    encrypt_metadata: bool,
    /// The crypt filter used for streams.
    stream_method: CryptFilterMethod,
    /// The crypt filter used for strings.
    string_method: CryptFilterMethod,
}

impl DocumentEncryptor {
    /// Creates the encryptor of a new document with a random file key.
    ///
    /// # Errors
    /// Fails when `entropy` does, or when a password cannot be prepared.
    pub fn new(
        settings: &EncryptionSettings,
        entropy: &mut dyn EntropySource,
    ) -> Result<Self, EncryptionError> {
        todo!("draw a file key and prepare the passwords")
    }

    /// Creates the encryptor continuing an opened document, for an incremental update.
    ///
    /// It keeps the document's key and crypt filters, whatever their age, because one
    /// encryption dictionary governs every revision of a file.
    #[must_use]
    pub fn continuing(decryptor: &DocumentDecryptor) -> Self {
        Self {
            file_key: decryptor.file_key.clone(),
            encrypt_metadata: decryptor.encrypt_metadata,
            stream_method: decryptor.stream_method,
            string_method: decryptor.string_method,
        }
    }

    /// Builds the `/Encrypt` dictionary of a new document.
    ///
    /// # Errors
    /// Fails when `entropy` does.
    pub fn dictionary(
        &self,
        settings: &EncryptionSettings,
        entropy: &mut dyn EntropySource,
    ) -> Result<Dictionary, EncryptionError> {
        todo!("compute /O, /U, /OE, /UE and /Perms for revision 6")
    }

    /// Encrypts every string and stream in the indirect object `identifier`.
    ///
    /// # Errors
    /// Fails when `entropy` does.
    pub fn encrypt_object(
        &self,
        identifier: ObjectId,
        object: ObjectVariant,
        entropy: &mut dyn EntropySource,
    ) -> Result<ObjectVariant, EncryptionError> {
        todo!("encrypt nested strings and stream data, mirroring DocumentDecryptor::decrypt_object")
    }
}
