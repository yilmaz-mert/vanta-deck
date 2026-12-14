//! Feed pictures: downloaded by Rust, checked by decoding, shrunk and stored
//! as JPEG (pure Rust encoder; no C image libraries). Pure.

use std::future::Future;
use std::io::Cursor;

use image::ImageReader;
use image::codecs::jpeg::JpegEncoder;

use crate::core::error::{AppError, AppResult};

/// What a picture request asks for, like a browser's.
pub const ACCEPT: &str = "image/avif,image/webp,image/apng,image/*,*/*;q=0.8";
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

/// The first candidate for which `fetch` succeeds, with the address that
/// worked; later ones are not asked for. `None` when every one fails.
pub async fn first_working<T, F, Fut>(candidates: &[String], mut fetch: F) -> Option<(String, T)>
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = AppResult<T>>,
{
    for url in candidates {
        match fetch(url.clone()).await {
            Ok(found) => return Some((url.clone(), found)),
            Err(err) => tracing::debug!(error = %err, "cover candidate failed; trying the next"),
        }
    }
    None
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

    #[tokio::test]
    async fn the_next_cover_is_tried_when_one_fails_and_the_rest_are_left_alone() {
        let asked = std::sync::Mutex::new(Vec::new());
        let candidates: Vec<String> = ["https://a.test/1.jpg", "https://a.test/2.jpg", "https://a.test/3.jpg"].map(String::from).into();
        let found = first_working(&candidates, |url| {
            asked.lock().map(|mut a| a.push(url.clone())).ok();
            async move { if url.ends_with("2.jpg") { Ok(7_u8) } else { Err(AppError::Remote("404".into())) } }
        })
        .await;
        assert_eq!(found, Some(("https://a.test/2.jpg".to_owned(), 7)));
        assert_eq!(asked.lock().map(|a| a.len()).unwrap_or_default(), 2, "the third was never asked for");

        let none = first_working(&candidates[..1], |_| async { Err::<u8, _>(AppError::Remote("x".into())) }).await;
        assert_eq!(none, None);
        assert_eq!(first_working::<u8, _, _>(&[], |_| async { Ok(1) }).await, None);
    }

    #[test]
    fn stems_are_stable_and_differ_per_address() {
        assert_eq!(file_stem("https://a.test/1.png"), file_stem("https://a.test/1.png"));
        assert_ne!(file_stem("https://a.test/1.png"), file_stem("https://a.test/2.png"));
        assert_eq!(file_stem("x").len(), 16);
    }
}
