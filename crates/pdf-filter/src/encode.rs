//! Encoding of stream data, the inverse of [`crate::filter::decode`].
#![expect(unused_variables, reason = "the operations are stubs")]

use bytes::Bytes;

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

impl Filter {
    /// Encodes `data` so that decoding it with this filter restores it.
    ///
    /// Meant for [`Filter::FlateDecode`]. Image codecs such as DCT and JPX are not encoded
    /// here: their files are embedded as they are.
    ///
    /// # Errors
    /// Fails for a filter without an encoder, or when the codec does.
    pub fn encode(&self, data: &[u8], level: CompressionLevel) -> Result<Bytes, FilterError> {
        todo!("compress with flate2")
    }
}
