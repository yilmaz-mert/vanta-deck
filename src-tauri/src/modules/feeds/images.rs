//! Feed pictures: downloaded by Rust, checked by decoding, shrunk and stored
//! as JPEG (pure Rust encoder; no C image libraries). Pure.

use std::io::Cursor;

use image::ImageReader;
use image::codecs::jpeg::JpegEncoder;

use crate::core::error::{AppError, AppResult};

/// Longest side of the stored picture.
pub const MAX_SIDE: u32 = 640;
/// Larger sources are refused before they are decoded.
const MAX_SOURCE_SIDE: u32 = 8_192;
const MAX_SOURCE_PIXELS: u64 = 40_000_000;
const JPEG_QUALITY: u8 = 82;

/// Decodes `bytes`, fits it into [`MAX_SIDE`] and returns a JPEG.
pub fn shrink(bytes: &[u8]) -> AppResult<Vec<u8>> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let (w, h) = reader.into_dimensions()?;
    if w == 0 || h == 0 || w > MAX_SOURCE_SIDE || h > MAX_SOURCE_SIDE || u64::from(w) * u64::from(h) > MAX_SOURCE_PIXELS {
        return Err(AppError::InvalidInput("Görsel çok büyük".into()));
    }
    let decoded = image::load_from_memory(bytes)?;
    let fitted = if w > MAX_SIDE || h > MAX_SIDE { decoded.thumbnail(MAX_SIDE, MAX_SIDE) } else { decoded };
    let rgb = fitted.to_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY).encode_image(&rgb)?;
    Ok(out)
}

/// A stable file stem for a remote picture address.
pub fn file_stem(url: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(url.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> AppResult<Vec<u8>> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 30, 128]));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img).write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)?;
        Ok(out)
    }

    #[test]
    fn pictures_become_small_jpegs() -> AppResult<()> {
        let jpeg = shrink(&png(1_600, 800)?)?;
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
        let (w, h) = ImageReader::new(Cursor::new(&jpeg)).with_guessed_format()?.into_dimensions()?;
        assert_eq!((w, h), (640, 320));
        let small = shrink(&png(40, 30)?)?;
        let (w, h) = ImageReader::new(Cursor::new(&small)).with_guessed_format()?.into_dimensions()?;
        assert_eq!((w, h), (40, 30));
        Ok(())
    }

    #[test]
    fn oversized_and_undecodable_input_is_refused() -> AppResult<()> {
        assert!(shrink(&png(9_000, 2)?).is_err());
        assert!(shrink(b"<html>not a picture</html>").is_err());
        assert!(shrink(&[]).is_err());
        Ok(())
    }

    #[test]
    fn stems_are_stable_and_differ_per_address() {
        assert_eq!(file_stem("https://a.test/1.png"), file_stem("https://a.test/1.png"));
        assert_ne!(file_stem("https://a.test/1.png"), file_stem("https://a.test/2.png"));
        assert_eq!(file_stem("x").len(), 16);
    }
}
