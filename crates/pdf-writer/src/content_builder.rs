//! Collection of the operators of one content stream.

use pdf_content_stream_operators::variants::PdfOperatorVariant;

use crate::{error::WriteResult, operator_encoding::OperatorEncoder};

/// The operators of a content stream under construction.
#[derive(Debug, Default)]
pub struct ContentBuilder {
    /// The operators, in drawing order.
    operators: Vec<PdfOperatorVariant>,
    /// The next unused marked-content identifier of the stream.
    next_marked_content: u32,
}

impl ContentBuilder {
    /// Appends an operator.
    pub fn push(&mut self, operator: PdfOperatorVariant) {
        self.operators.push(operator);
    }

    /// Allocates a marked-content identifier, unique within the stream.
    pub fn allocate_marked_content(&mut self) -> WriteResult<u32> {
        todo!("return the next identifier")
    }

    /// Writes the operators as content-stream bytes.
    ///
    /// # Errors
    /// Fails when an operand cannot be written.
    pub fn encode(&self) -> WriteResult<Vec<u8>> {
        let mut output = Vec::new();
        let mut encoder = OperatorEncoder::new(&mut output);
        for operator in &self.operators {
            encoder.write(operator)?;
        }
        Ok(output)
    }
}
