//! Palette expansion helpers for indexed PDF color spaces.

use crate::error::DecodeError;

/// Expands indexed palette values into their base color component bytes.
///
/// Each value in `indices` selects one `base_components`-wide entry from
/// `lookup`. Indices above `hival` are clamped to `hival`, as required for PDF
/// indexed color spaces. The returned bytes contain the selected entries in
/// the same order as the input indices.
///
/// # Errors
///
/// Returns [`DecodeError::InvalidComponentCount`] when `base_components` is
/// zero. Returns [`DecodeError::PaletteLookupOutOfBounds`] when `lookup` does
/// not contain a complete entry for a selected index.
pub fn expand_indexed_values(
    indices: &[u8],
    lookup: &[u8],
    hival: u8,
    base_components: usize,
) -> Result<Vec<u8>, DecodeError> {
    match base_components {
        0 => Err(DecodeError::InvalidComponentCount),
        1 => expand_entries::<1>(indices, lookup, hival),
        3 => expand_entries::<3>(indices, lookup, hival),
        4 => expand_entries::<4>(indices, lookup, hival),
        _ => {
            let mut out = Vec::with_capacity(indices.len().saturating_mul(base_components));
            for (pixel_index, &index) in indices.iter().enumerate() {
                let index = index.min(hival);
                let start = usize::from(index).saturating_mul(base_components);
                let entry = lookup
                    .get(start..start.saturating_add(base_components))
                    .ok_or(DecodeError::PaletteLookupOutOfBounds {
                        index,
                        pixel_index,
                        lookup_len: lookup.len(),
                    })?;
                out.extend_from_slice(entry);
            }
            Ok(out)
        }
    }
}

/// Expands `indices` into palette entries of `N` bytes, each copied as a fixed-size array
/// into an output sized up front.
fn expand_entries<const N: usize>(
    indices: &[u8],
    lookup: &[u8],
    hival: u8,
) -> Result<Vec<u8>, DecodeError> {
    let entries = lookup.as_chunks::<N>().0;
    let mut out = vec![0; indices.len().saturating_mul(N)];
    for (pixel_index, (pixel, &index)) in out
        .as_chunks_mut::<N>()
        .0
        .iter_mut()
        .zip(indices)
        .enumerate()
    {
        let index = index.min(hival);
        *pixel = *entries
            .get(usize::from(index))
            .ok_or(DecodeError::PaletteLookupOutOfBounds {
                index,
                pixel_index,
                lookup_len: lookup.len(),
            })?;
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn expand_indexed_values_supports_clamping() {
        let out = expand_indexed_values(&[2], &[10, 11, 12, 20, 21, 22], 1, 3).unwrap();

        assert_eq!(out, vec![20, 21, 22]);
    }

    #[test]
    fn expand_indexed_values_rejects_zero_components() {
        let err = expand_indexed_values(&[0], &[10], 0, 0)
            .expect_err("zero component palettes should fail");

        assert!(matches!(err, DecodeError::InvalidComponentCount));
    }

    #[test]
    fn expand_indexed_values_rejects_short_lookup() {
        let err = expand_indexed_values(&[1], &[10, 11, 12], 1, 3)
            .expect_err("lookup is too short for palette index 1");

        assert!(matches!(
            err,
            DecodeError::PaletteLookupOutOfBounds {
                index: 1,
                pixel_index: 0,
                lookup_len: 3
            }
        ));
    }
}
