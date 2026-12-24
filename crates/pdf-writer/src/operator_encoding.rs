//! PDF syntax for content-stream operators.

use pdf_content_stream_operators::variants::PdfOperatorVariant;

use crate::{error::WriteResult, object_serializer::ObjectSerializer};

/// Writes operators after their operands: the inverse of [`PdfOperatorVariant::read`].
pub struct OperatorEncoder<'a> {
    /// Writes the operands.
    serializer: ObjectSerializer<'a>,
}

impl<'a> OperatorEncoder<'a> {
    /// Creates an encoder appending to `output`.
    pub fn new(output: &'a mut Vec<u8>) -> Self {
        Self {
            serializer: ObjectSerializer::new(output),
        }
    }

    /// Writes one operator.
    ///
    /// # Errors
    /// Fails when an operand is not finite.
    pub fn write(&mut self, operator: &PdfOperatorVariant) -> WriteResult<()> {
        todo!("write the operands and the operator keyword")
    }
}
