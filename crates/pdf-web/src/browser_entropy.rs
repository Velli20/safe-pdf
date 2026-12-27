//! Randomness for encryption, from the browser.

use pdf_object_reader::BoxedError;
use pdf_writer::EntropySource;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// Fills `buffer` with random values.
    #[wasm_bindgen(catch, js_namespace = crypto, js_name = getRandomValues)]
    fn get_random_values(buffer: &mut [u8]) -> Result<JsValue, JsValue>;
}

/// The most bytes that one request can fill.
const LARGEST_REQUEST: usize = 65_536;

/// The browser's cryptographic random number generator.
pub(crate) struct BrowserEntropy;

impl EntropySource for BrowserEntropy {
    fn fill(&mut self, buffer: &mut [u8]) -> Result<(), BoxedError> {
        for chunk in buffer.chunks_mut(LARGEST_REQUEST) {
            get_random_values(chunk).map_err(|_| "the browser has no source of randomness")?;
        }
        Ok(())
    }
}
