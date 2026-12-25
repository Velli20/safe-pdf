//! The key of an encrypted document, and which of its data stays unencrypted.
//!
//! Reading and writing share both, so that what one encrypts the other decrypts.

use std::borrow::Cow;

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    string_kind::StringKind,
};

use crate::{
    cipher::{
        aes_128_cbc_decrypt, aes_128_cbc_encrypt, aes_256_cbc_decrypt, aes_256_cbc_encrypt,
        rc4_crypt,
    },
    decryption::DecryptionError,
    encryption::CryptFilterMethod,
    encryptor::{EncryptionError, EntropySource},
    md5_key_derivation::compute_object_key,
};

/// The file encryption key with the document's default crypt filters.
#[derive(Debug, Clone)]
pub(crate) struct DocumentKey {
    /// The file encryption key.
    pub(crate) file_key: Vec<u8>,
    /// Whether metadata streams are encrypted.
    pub(crate) encrypt_metadata: bool,
    /// Default crypt filter used for streams.
    pub(crate) stream_method: CryptFilterMethod,
    /// Default crypt filter used for strings.
    pub(crate) string_method: CryptFilterMethod,
}

impl DocumentKey {
    /// The cipher for data in the indirect object `identifier` that uses the crypt filter
    /// `method`. RC4 and AES-128 use a key of their own for each object.
    pub(crate) fn object_cipher(
        &self,
        method: CryptFilterMethod,
        identifier: ObjectId,
    ) -> Result<ObjectCipher<'_>, DecryptionError> {
        let key = match method {
            CryptFilterMethod::Identity | CryptFilterMethod::Aes256 => {
                Cow::Borrowed(self.file_key.as_slice())
            }
            CryptFilterMethod::Rc4 | CryptFilterMethod::Aes128 => Cow::Owned(compute_object_key(
                &self.file_key,
                identifier.number,
                identifier.generation,
                method,
            )?),
        };
        Ok(ObjectCipher { method, key })
    }

    /// Whether PDF encryption rules leave the data of the stream described by `dictionary`
    /// unencrypted.
    pub(crate) fn exempts_stream(&self, dictionary: &Dictionary) -> bool {
        // `/Type` is a PDF Name. Names are never encrypted, so they can be compared before
        // decryption; a string of another kind may still be ciphertext and must not match.
        match dictionary.get(b"Type") {
            Some(ObjectVariant::String(name)) if name.kind() == StringKind::Name => {
                match name.as_bytes() {
                    b"XRef" => true,
                    b"Metadata" => !self.encrypt_metadata,
                    _ => false,
                }
            }
            _ => false,
        }
    }
}

/// Encrypts and decrypts the strings or the stream data of one indirect object.
pub(crate) struct ObjectCipher<'a> {
    /// The algorithm.
    method: CryptFilterMethod,
    /// The key for the object.
    key: Cow<'a, [u8]>,
}

impl ObjectCipher<'_> {
    /// Decrypts one string or the data of one stream.
    pub(crate) fn decrypt(&self, data: &[u8]) -> Result<Vec<u8>, DecryptionError> {
        match self.method {
            CryptFilterMethod::Identity => Ok(data.to_vec()),
            CryptFilterMethod::Rc4 => rc4_crypt(&self.key, data),
            CryptFilterMethod::Aes128 => aes_128_cbc_decrypt(&self.key, data),
            CryptFilterMethod::Aes256 => aes_256_cbc_decrypt(&self.key, data),
        }
    }

    /// Encrypts one string or the data of one stream. AES takes a new initialization vector
    /// from `entropy` each time.
    pub(crate) fn encrypt(
        &self,
        data: &[u8],
        entropy: &mut dyn EntropySource,
    ) -> Result<Vec<u8>, EncryptionError> {
        Ok(match self.method {
            CryptFilterMethod::Identity => data.to_vec(),
            CryptFilterMethod::Rc4 => rc4_crypt(&self.key, data)?,
            CryptFilterMethod::Aes128 => aes_128_cbc_encrypt(&self.key, &entropy.draw()?, data)?,
            CryptFilterMethod::Aes256 => aes_256_cbc_encrypt(&self.key, &entropy.draw()?, data)?,
        })
    }
}

/// Returns whether a dictionary represents a signature whose `/Contents` is not encrypted.
pub(crate) fn is_signature_dictionary(dictionary: &Dictionary) -> bool {
    const SIGNATURE_KEYS: [&[u8]; 2] = [b"Type", b"FT"];
    // `/Type` and `/FT` are PDF Names. Names are never encrypted, so they can be compared
    // before decryption; a string of another kind may still be ciphertext and must not match.
    SIGNATURE_KEYS.into_iter().any(|key| {
        matches!(
            dictionary.get(key),
            Some(ObjectVariant::String(value))
                if value.kind() == StringKind::Name && value.as_bytes() == b"Sig"
        )
    })
}
