//! Storage of the changes to a document apart from its file.

use std::fmt;

use bytes::{Buf, Bytes};
use pdf_annotation_core::models::SCHEMA_VERSION;
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use crate::edit_list_error::EditListError;

/// What every list starts with.
const SIGNATURE: &[u8] = b"SPDFEDIT";

/// The version of the container. The manifest and the annotations in it have their own.
const CONTAINER_VERSION: u32 = 1;

/// The length of a SHA-256 digest.
const DIGEST_LENGTH: usize = 32;

/// Describes changes to a document in a form that can be stored.
pub trait EditManifest: Serialize + DeserializeOwned {
    /// The version of the description. It has to be raised when one stored before would be read
    /// in another way or not at all, or when making the changes has another result.
    const VERSION: u32;
}

/// Tells the file that changes were made to from others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceFingerprint {
    /// The length of the file.
    length: u64,
    /// The SHA-256 digest of the file.
    digest: [u8; DIGEST_LENGTH],
}

impl SourceFingerprint {
    /// The fingerprint of `file`, which is read completely.
    #[must_use]
    pub fn of(file: &[u8]) -> Self {
        Self {
            length: u64::try_from(file.len()).unwrap_or(u64::MAX),
            digest: Sha256::digest(file).into(),
        }
    }
}

/// The files that changes need, such as images. Equal ones are kept once.
#[derive(Debug, Clone, Default)]
pub struct EditFiles(Vec<Bytes>);

impl EditFiles {
    /// Adds `file`, and returns the number to get it with.
    pub fn add(&mut self, file: &Bytes) -> usize {
        let known = self.0.iter().position(|other| other == file);
        known.unwrap_or_else(|| {
            self.0.push(file.clone());
            self.0.len().saturating_sub(1)
        })
    }

    /// The file with this number.
    ///
    /// # Errors
    /// Fails when there is none.
    pub fn get(&self, number: usize) -> Result<&Bytes, EditListError> {
        self.0.get(number).ok_or(EditListError::MissingFile(number))
    }
}

/// Changes to a document, to be stored apart from its file.
///
/// The list is not encrypted, also when the document is.
#[derive(Debug, Clone)]
pub struct EditList<M> {
    /// The description of the changes.
    pub manifest: M,
    /// The files that it refers to.
    pub files: EditFiles,
}

/// The versions that the content of a list depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Versions {
    /// That of the container.
    container: u32,
    /// That of the annotations.
    annotations: u32,
    /// That of the manifest.
    manifest: u32,
}

impl Versions {
    /// Those that this version of the library stores, with the manifest version `manifest`.
    fn current(manifest: u32) -> Self {
        Self {
            container: CONTAINER_VERSION,
            annotations: SCHEMA_VERSION,
            manifest,
        }
    }
}

impl fmt::Display for Versions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            container,
            annotations,
            manifest,
        } = self;
        write!(f, "{container}.{annotations}.{manifest}")
    }
}

impl<M: EditManifest> EditList<M> {
    /// Writes the changes, which were made to the file `source`.
    ///
    /// # Errors
    /// Fails when the manifest cannot be encoded.
    pub fn encode(&self, source: &SourceFingerprint) -> Result<Vec<u8>, EditListError> {
        let manifest = serde_json::to_vec(&self.manifest)?;
        let mut body = Vec::new();
        let sections = std::iter::once(manifest.as_slice());
        for section in sections.chain(self.files.0.iter().map(Bytes::as_ref)) {
            let length = u64::try_from(section.len()).map_err(|_| EditListError::Damaged)?;
            body.extend_from_slice(&length.to_le_bytes());
            body.extend_from_slice(section);
        }

        let versions = Versions::current(M::VERSION);
        let mut list = SIGNATURE.to_vec();
        list.extend_from_slice(&versions.container.to_le_bytes());
        list.extend_from_slice(&versions.annotations.to_le_bytes());
        list.extend_from_slice(&versions.manifest.to_le_bytes());
        list.extend_from_slice(&source.length.to_le_bytes());
        list.extend_from_slice(&source.digest);
        list.extend_from_slice(&Sha256::digest(&body));
        list.append(&mut body);
        Ok(list)
    }

    /// Reads the changes in `list`, which have to be made to the file `source`.
    ///
    /// # Errors
    /// Fails when `list` is something else, damaged or of another version, or its changes were
    /// made to another file.
    pub fn decode(list: Bytes, source: &SourceFingerprint) -> Result<Self, EditListError> {
        let mut rest = ListReader(list);
        if !rest.0.starts_with(SIGNATURE) {
            return Err(EditListError::NotAnEditList);
        }
        rest.take(SIGNATURE.len())?;
        let versions = Versions {
            container: rest.number()?,
            annotations: rest.number()?,
            manifest: rest.number()?,
        };
        if versions != Versions::current(M::VERSION) {
            return Err(EditListError::UnsupportedVersion(versions.to_string()));
        }
        let stored_source = SourceFingerprint {
            length: rest.length()?,
            digest: rest.digest()?,
        };
        let digest = rest.digest()?;
        if digest != <[u8; DIGEST_LENGTH]>::from(Sha256::digest(&rest.0)) {
            return Err(EditListError::Damaged);
        }
        if stored_source != *source {
            return Err(EditListError::OtherDocument);
        }

        let manifest = serde_json::from_slice(&rest.section()?)?;
        let mut files = EditFiles::default();
        while !rest.0.is_empty() {
            files.0.push(rest.section()?);
        }
        Ok(Self { manifest, files })
    }
}

/// The part of a list that was not read yet.
struct ListReader(Bytes);

impl ListReader {
    /// Reads `length` bytes.
    fn take(&mut self, length: usize) -> Result<Bytes, EditListError> {
        if length > self.0.len() {
            return Err(EditListError::Damaged);
        }
        Ok(self.0.split_to(length))
    }

    /// Reads a version number.
    fn number(&mut self) -> Result<u32, EditListError> {
        self.0.try_get_u32_le().map_err(|_| EditListError::Damaged)
    }

    /// Reads the length of something.
    fn length(&mut self) -> Result<u64, EditListError> {
        self.0.try_get_u64_le().map_err(|_| EditListError::Damaged)
    }

    /// Reads a digest.
    fn digest(&mut self) -> Result<[u8; DIGEST_LENGTH], EditListError> {
        let digest = self.take(DIGEST_LENGTH)?;
        <[u8; DIGEST_LENGTH]>::try_from(digest.as_ref()).map_err(|_| EditListError::Damaged)
    }

    /// Reads a length and as many bytes.
    fn section(&mut self) -> Result<Bytes, EditListError> {
        let length = usize::try_from(self.length()?).map_err(|_| EditListError::Damaged)?;
        self.take(length)
    }
}
