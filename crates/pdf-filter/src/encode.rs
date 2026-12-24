//! Encoding of stream data, the inverse of [`crate::filter::decode`].

use std::io::Write;

use bytes::Bytes;
use flate2::{Compression, write::ZlibEncoder};

use crate::{error::FilterError, filter::Filter};

/// How hard a compressing filter works.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CompressionLevel {
    /// Favor speed over size.
    Fast,
    /// The codec's usual balance.
    #[default]
    Balanced,
    /// Favor size over speed.
    Smallest,
}

impl From<CompressionLevel> for Compression {
    fn from(level: CompressionLevel) -> Self {
        match level {
            CompressionLevel::Fast => Self::fast(),
            CompressionLevel::Balanced => Self::default(),
            CompressionLevel::Smallest => Self::best(),
        }
    }
}

impl Filter {
    /// Encodes `data` so that decoding it with this filter restores it.
    ///
    /// Meant for [`Filter::FlateDecode`]. Image codecs such as DCT and JPX are not encoded
    /// here: their files are embedded as they are.
    ///
    /// # Errors
    /// Fails for a filter without an encoder, or when the codec does.
    pub fn encode(&self, data: &[u8], level: CompressionLevel) -> Result<Bytes, FilterError> {
        if *self != Self::FlateDecode {
            return Err(FilterError::UnsupportedFilter(self.to_string()));
        }
        let mut encoder = ZlibEncoder::new(Vec::new(), level.into());
        encoder
            .write_all(data)
            .and_then(|()| encoder.finish())
            .map(Bytes::from)
            .map_err(|error| FilterError::Compression(error.to_string()))
    }
}
