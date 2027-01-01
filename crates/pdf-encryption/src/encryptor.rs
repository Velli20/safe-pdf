//! Encryption of the strings and streams of a document being written.

use pdf_object_reader::{
    BoxedError, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_string::PdfString, string_kind::StringKind,
};
use thiserror::Error;

use crate::{
    decryption::{DecryptionError, DocumentDecryptor},
    document_key::{DocumentKey, ObjectCipher, is_signature_dictionary},
    encryption::CryptFilterMethod,
    permissions::Permissions,
    sha2_key_derivation::Sha2KeyDerivation,
    sha2_password_entries::{REVISION, Sha2PasswordEntries},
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
    /// The owner password is empty, or nothing is left of it once SASLprep is applied.
    #[error("the owner password is empty, which would give everyone full access")]
    EmptyOwnerPassword,
    /// A cipher did not accept the document's key.
    #[error("the document's encryption key cannot be used: {0}")]
    UnusableKey(#[from] DecryptionError),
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

impl dyn EntropySource + '_ {
    /// Returns `N` random bytes.
    pub(crate) fn draw<const N: usize>(&mut self) -> Result<[u8; N], EncryptionError> {
        let mut bytes = [0; N];
        self.fill(&mut bytes).map_err(EncryptionError::Entropy)?;
        Ok(bytes)
    }
}

/// How a new document is encrypted. The algorithm is always AES-256 (revision 6), the only
/// one PDF 2.0 does not deprecate.
#[derive(Clone)]
pub struct EncryptionSettings {
    /// The password that opens the document with [`Self::permissions`]; empty to open
    /// without asking for one.
    pub user_password: String,
    /// The password that opens the document with every permission. It must not be empty,
    /// since every reader tries the empty password first.
    pub owner_password: String,
    /// What a reader who gave the user password may do.
    pub permissions: Permissions,
    /// Whether the XMP metadata stream is encrypted too.
    pub encrypt_metadata: bool,
}

impl EncryptionSettings {
    /// Encrypts everything with `password`, which opens the document with every permission.
    #[must_use]
    pub fn with_password(password: &str) -> Self {
        Self {
            user_password: password.to_owned(),
            owner_password: password.to_owned(),
            permissions: Permissions::all(),
            encrypt_metadata: true,
        }
    }
}

/// Encrypts the indirect objects of one document.
///
/// Cross-reference streams, the encryption dictionary itself and the `/Contents` of a
/// signature are never encrypted.
pub struct DocumentEncryptor {
    /// The document's key and crypt filters.
    key: DocumentKey,
}

impl DocumentEncryptor {
    /// Creates the encryptor of a new document with a random file key.
    ///
    /// # Errors
    /// Fails when `entropy` does.
    pub fn new(
        settings: &EncryptionSettings,
        entropy: &mut dyn EntropySource,
    ) -> Result<Self, EncryptionError> {
        let file_key: [u8; Sha2KeyDerivation::FILE_KEY_BYTES] = entropy.draw()?;
        Ok(Self {
            key: DocumentKey {
                file_key: file_key.to_vec(),
                encrypt_metadata: settings.encrypt_metadata,
                stream_method: CryptFilterMethod::Aes256,
                string_method: CryptFilterMethod::Aes256,
            },
        })
    }

    /// Creates the encryptor continuing an opened document, for an incremental update.
    ///
    /// It keeps the document's key and crypt filters, whatever their age, because one
    /// encryption dictionary governs every revision of a file.
    #[must_use]
    pub fn continuing(decryptor: &DocumentDecryptor) -> Self {
        Self {
            key: decryptor.key.clone(),
        }
    }

    /// Builds the `/Encrypt` dictionary of a new document from the settings the encryptor was
    /// created with.
    ///
    /// # Errors
    /// Fails when `entropy` does, when a password has prohibited characters, or when the
    /// owner password is empty.
    pub fn dictionary(
        &self,
        settings: &EncryptionSettings,
        entropy: &mut dyn EntropySource,
    ) -> Result<Dictionary, EncryptionError> {
        let entries = Sha2PasswordEntries::new(settings, &self.key.file_key, entropy)?;
        let crypt_filter = Dictionary::from_entries([
            (b"Type", ObjectVariant::name_from_bytes(b"CryptFilter")),
            (b"CFM", ObjectVariant::name_from_bytes(b"AESV3")),
            (b"AuthEvent", ObjectVariant::name_from_bytes(b"DocOpen")),
            (b"Length", ObjectVariant::Integer(32)),
        ]);
        let crypt_filters =
            Dictionary::from_entries([(b"StdCF", ObjectVariant::Dictionary(crypt_filter))]);
        let mut dictionary = Dictionary::from_entries([
            (b"Filter", ObjectVariant::name_from_bytes(b"Standard")),
            (b"V", ObjectVariant::Integer(5)),
            (b"R", ObjectVariant::Integer(REVISION.into())),
            (b"Length", ObjectVariant::Integer(256)),
            (b"CF", ObjectVariant::Dictionary(crypt_filters)),
            (b"StmF", ObjectVariant::name_from_bytes(b"StdCF")),
            (b"StrF", ObjectVariant::name_from_bytes(b"StdCF")),
            (
                b"P",
                ObjectVariant::Integer(settings.permissions.to_entry().into()),
            ),
            (
                b"EncryptMetadata",
                ObjectVariant::Boolean(settings.encrypt_metadata),
            ),
        ]);
        entries.insert_into(&mut dictionary);
        Ok(dictionary)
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
        ObjectEncryption {
            key: &self.key,
            strings: self.key.object_cipher(self.key.string_method, identifier)?,
            streams: self.key.object_cipher(self.key.stream_method, identifier)?,
            entropy,
        }
        .encrypt(object)
    }
}

/// Encrypts the values in one indirect object, all of which share its keys.
struct ObjectEncryption<'a> {
    /// Tells which streams are exempt.
    key: &'a DocumentKey,
    /// The cipher for strings.
    strings: ObjectCipher<'a>,
    /// The cipher for stream data.
    streams: ObjectCipher<'a>,
    /// Random bytes for initialization vectors.
    entropy: &'a mut dyn EntropySource,
}

impl ObjectEncryption<'_> {
    /// Encrypts the strings and stream data in `value`.
    fn encrypt(&mut self, value: ObjectVariant) -> Result<ObjectVariant, EncryptionError> {
        Ok(match value {
            ObjectVariant::String(string) if string.kind() != StringKind::Name => PdfString::from(
                self.strings.encrypt(string.as_bytes(), self.entropy)?,
                string.kind(),
            ),
            ObjectVariant::Array(values) => ObjectVariant::Array(
                values
                    .into_iter()
                    .map(|value| self.encrypt(value))
                    .collect::<Result<_, _>>()?,
            ),
            ObjectVariant::Dictionary(dictionary) => {
                ObjectVariant::Dictionary(self.encrypt_entries(dictionary)?)
            }
            ObjectVariant::Stream(mut stream) => {
                if !self.key.exempts_stream(&stream.dictionary) {
                    // Only the bytes change: whether filters still apply to them does not.
                    stream.data = self
                        .streams
                        .encrypt(stream.raw_data(), self.entropy)?
                        .into();
                }
                stream.dictionary = self.encrypt_entries(stream.dictionary)?;
                ObjectVariant::Stream(stream)
            }
            other => other,
        })
    }

    /// Encrypts the values of a dictionary, except the contents of a signature.
    fn encrypt_entries(
        &mut self,
        mut dictionary: Dictionary,
    ) -> Result<Dictionary, EncryptionError> {
        let is_signature = is_signature_dictionary(&dictionary);
        for (key, value) in dictionary.iter_mut() {
            if is_signature && key == b"Contents" {
                continue;
            }
            let plain = std::mem::replace(value, ObjectVariant::Null);
            *value = self.encrypt(plain)?;
        }
        Ok(dictionary)
    }
}
