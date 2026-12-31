//! Deterministic Canvas image encoding boundaries.

/// Encodes straight-alpha RGBA pixels as a lossy WebP image.
///
/// `quality` is clamped to `0.0..=1.0`, with non-finite values using the Canvas
/// default of `0.92`. Alpha is stored losslessly while RGB uses libwebp's lossy
/// VP8 encoder. Invalid dimensions or pixel lengths return `None`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn encode_webp_rgba(
    width: u32,
    height: u32,
    straight_rgba: &[u8],
    quality: f32,
) -> Option<Vec<u8>> {
    let expected = usize::try_from(width.checked_mul(height)?.checked_mul(4)?).ok()?;
    if width == 0 || height == 0 || straight_rgba.len() != expected {
        return None;
    }
    let quality = if quality.is_finite() {
        quality.clamp(0.0, 1.0)
    } else {
        0.92
    };
    let quality = (quality * 100.0).clamp(0.0, 100.0);
    webp::Encoder::from_rgba(straight_rgba, width, height)
        .encode_simple(false, quality)
        .ok()
        .map(|encoded| encoded.to_vec())
}

#[cfg(test)]
mod tests {
    use super::encode_webp_rgba;

    #[test]
    fn webp_boundary_rejects_invalid_dimensions_and_accepts_quality_range() {
        assert!(encode_webp_rgba(0, 1, &[], 0.5).is_none());
        assert!(encode_webp_rgba(2, 2, &[0; 15], 0.5).is_none());
        let pixels: Vec<u8> = (0..4).flat_map(|_| [120, 60, 30, 128]).collect();
        let low = encode_webp_rgba(2, 2, &pixels, 0.1).unwrap();
        let high = encode_webp_rgba(2, 2, &pixels, 0.9).unwrap();
        assert!(low.starts_with(b"RIFF") && low[8..12] == *b"WEBP");
        assert!(high.starts_with(b"RIFF") && high[8..12] == *b"WEBP");
        assert_ne!(low, high);
    }
}
