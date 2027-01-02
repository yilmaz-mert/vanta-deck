//! A picture from a server → a cover on this PC: made small, written whole.
//! Used by the two catalogs, whose covers are fetched when a card is shown.

use std::io::Cursor;
use std::path::Path;

use image::ImageReader;
use image::codecs::jpeg::JpegEncoder;

use super::error::{AppError, AppResult};

/// Of the picture a server sends.
pub const MAX_PICTURE_BYTES: usize = 4 * 1024 * 1024;
/// Stored width (the card shows ~200 px; 2× for high-DPI screens).
pub const MAX_WIDTH: u32 = 480;
const MAX_SOURCE_SIDE: u32 = 8_192;
const MAX_SOURCE_PIXELS: u64 = 40_000_000;
const JPEG_QUALITY: u8 = 82;

/// Decodes `bytes` (refusing huge pictures first), fits it into
/// [`MAX_WIDTH`] and returns a JPEG.
pub fn shrink(bytes: &[u8]) -> AppResult<Vec<u8>> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let (w, h) = reader.into_dimensions()?;
    if w == 0 || h == 0 || w > MAX_SOURCE_SIDE || h > MAX_SOURCE_SIDE || u64::from(w) * u64::from(h) > MAX_SOURCE_PIXELS {
        return Err(AppError::InvalidInput("Görsel çok büyük".into()));
    }
    let decoded = image::load_from_memory(bytes)?;
    let fitted = if w > MAX_WIDTH { decoded.thumbnail(MAX_WIDTH, MAX_SOURCE_SIDE) } else { decoded };
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY).encode_image(&fitted.to_rgb8())?;
    Ok(out)
}

/// A stable file name for a cover key.
pub fn file_stem(key: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(key.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Writes next to `path` and renames, so a card never loads half a file.
pub async fn write_atomically(path: &Path, bytes: &[u8]) -> AppResult<()> {
    let partial = path.with_extension("part");
    tokio::fs::write(&partial, bytes).await?;
    tokio::fs::rename(&partial, path).await?;
    Ok(())
}
