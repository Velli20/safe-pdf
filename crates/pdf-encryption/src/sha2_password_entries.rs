//! The password entries of a new encryption dictionary (V=5, revision 6).
//!
//! Implements ISO 32000-2 Algorithms 8, 9 and 10: `/U` and `/O` hold hashes that validate the
//! passwords, `/UE` and `/OE` the file key wrapped with each password, and `/Perms` a copy of
//! the permissions that cannot be changed without the file key.

use pdf_object_reader::{
    dictionary::Dictionary, object_variant::ObjectVariant, pdf_string::PdfString,
    string_kind::StringKind,
};

use crate::{
    cipher::{aes_256_cbc_encrypt_without_padding, aes_256_ecb_encrypt},
    encryptor::{EncryptionError, EncryptionSettings, EntropySource},
    sha2_key_derivation::{compute_v5_hash, prepare_v5_password},
};

/// The security handler revision whose hash the entries use.
pub(crate) const REVISION: i32 = 6;

/// What lets one of the two passwords open the document.
struct PasswordEntry {
    /// The validation hash, validation salt and key salt: the value of `/U` or `/O`.
    verifier: Vec<u8>,
    /// The file key encrypted with the password: the value of `/UE` or `/OE`.
    wrapped_file_key: Vec<u8>,
}

impl PasswordEntry {
    /// Computes the entry of a prepared `password`. The entry of the owner password also
    /// depends on `user_verifier`, the value of `/U`.
    fn new(
        password: &[u8],
        user_verifier: Option<&[u8]>,
        file_key: &[u8],
        entropy: &mut dyn EntropySource,
    ) -> Result<Self, EncryptionError> {
        let validation_salt: [u8; 8] = entropy.draw()?;
        let key_salt: [u8; 8] = entropy.draw()?;
        let mut verifier = compute_v5_hash(password, &validation_salt, user_verifier, REVISION)?;
        verifier.extend_from_slice(&validation_salt);
        verifier.extend_from_slice(&key_salt);
        let wrapping_key = compute_v5_hash(password, &key_salt, user_verifier, REVISION)?;
        Ok(Self {
            verifier,
            wrapped_file_key: aes_256_cbc_encrypt_without_padding(
                &wrapping_key,
                &[0; 16],
                file_key,
            )?,
        })
    }
}

/// The entries that give the holders of the passwords the file key.
pub(crate) struct Sha2PasswordEntries {
    /// The entry of the user password.
    user: PasswordEntry,
    /// The entry of the owner password.
    owner: PasswordEntry,
    /// The encrypted permissions: the value of `/Perms`.
    encrypted_permissions: Vec<u8>,
}

impl Sha2PasswordEntries {
    /// Computes the entries that protect `file_key` as `settings` ask for.
    ///
    /// # Errors
    /// Fails when `entropy` does, when a password has prohibited characters, or when the
    /// owner password is empty.
    pub(crate) fn new(
        settings: &EncryptionSettings,
        file_key: &[u8],
        entropy: &mut dyn EntropySource,
    ) -> Result<Self, EncryptionError> {
        let user_password = prepare_v5_password(settings.user_password.as_bytes())
            .map_err(|_| EncryptionError::ProhibitedPassword)?;
        let owner_password = prepare_v5_password(settings.owner_password.as_bytes())
            .map_err(|_| EncryptionError::ProhibitedPassword)?;
        // Checked after preparation, which removes some characters.
        if owner_password.is_empty() {
            return Err(EncryptionError::EmptyOwnerPassword);
        }

        let user = PasswordEntry::new(&user_password, None, file_key, entropy)?;
        let owner = PasswordEntry::new(&owner_password, Some(&user.verifier), file_key, entropy)?;

        let mut permissions = Vec::with_capacity(16);
        permissions.extend_from_slice(&settings.permissions.to_entry().to_le_bytes());
        permissions.extend_from_slice(&[0xFF; 4]);
        permissions.push(if settings.encrypt_metadata {
            b'T'
        } else {
            b'F'
        });
        permissions.extend_from_slice(b"adb");
        permissions.extend_from_slice(&entropy.draw::<4>()?);
        Ok(Self {
            user,
            owner,
            encrypted_permissions: aes_256_ecb_encrypt(file_key, &permissions)?,
        })
    }

    /// Adds the entries to an encryption dictionary.
    pub(crate) fn insert_into(&self, dictionary: &mut Dictionary) {
        let entries: [(&[u8], &[u8]); 5] = [
            (b"U", &self.user.verifier),
            (b"UE", &self.user.wrapped_file_key),
            (b"O", &self.owner.verifier),
            (b"OE", &self.owner.wrapped_file_key),
            (b"Perms", &self.encrypted_permissions),
        ];
        for (key, value) in entries {
            let value: ObjectVariant = PdfString::from(value, StringKind::Hexadecimal);
            dictionary.insert(key, value);
        }
    }
}
