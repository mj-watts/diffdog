use anyhow::{Context, Result, bail};
use eframe::egui::{ColorImage, TextureHandle};
use image::{ImageFormat, ImageReader, Limits};
use std::{cell::OnceCell, ffi::OsStr, io::Cursor, path::Path, sync::Arc};

pub struct Preview(pub [Side; 2]);

pub enum Side {
    Missing,
    Unavailable(String),
    Image {
        pixels: Arc<ColorImage>,
        texture: OnceCell<TextureHandle>,
    },
}

fn supported(format: ImageFormat) -> bool {
    matches!(
        format,
        ImageFormat::Bmp
            | ImageFormat::Gif
            | ImageFormat::Ico
            | ImageFormat::Jpeg
            | ImageFormat::Png
            | ImageFormat::Tiff
            | ImageFormat::WebP
    )
}

pub fn supported_path(path: &OsStr) -> bool {
    Path::new(path)
        .extension()
        .and_then(ImageFormat::from_extension)
        .is_some_and(supported)
}

fn format(bytes: &[u8]) -> Option<ImageFormat> {
    image::guess_format(bytes)
        .ok()
        .filter(|&format| supported(format))
}

pub fn preview(sides: [(&OsStr, Option<&[u8]>); 2]) -> Result<Option<Preview>> {
    if !sides.iter().any(|(path, bytes)| {
        bytes.is_some_and(|bytes| supported_path(path) || format(bytes).is_some())
    }) {
        return Ok(None);
    }
    let sides = sides.map(|(_, bytes)| match bytes {
        None => Side::Missing,
        Some(bytes) => match decode(bytes) {
            Ok(pixels) => Side::Image {
                pixels: Arc::new(pixels),
                texture: OnceCell::new(),
            },
            Err(error) => Side::Unavailable(format!("{error:#}")),
        },
    });
    if sides.iter().any(|side| matches!(side, Side::Image { .. })) {
        Ok(Some(Preview(sides)))
    } else {
        let reason = sides.iter().find_map(|side| match side {
            Side::Unavailable(reason) => Some(reason.as_str()),
            _ => None,
        });
        bail!("{}", reason.unwrap_or("Image preview unavailable"));
    }
}

fn decode(bytes: &[u8]) -> Result<ColorImage> {
    let format = format(bytes).context("Not a supported image")?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let rgba = reader
        .decode()
        .context("Could not decode image preview")?
        .into_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};

    #[test]
    fn previews_sniff_image_content_and_handle_corrupt_files() -> Result<()> {
        let png = include_bytes!("../macos/Diffdog.png");
        let before = (OsStr::new("no-extension"), Some(png.as_slice()));
        let corrupt = (OsStr::new("broken.png"), Some(b"not png".as_slice()));
        let Preview([Side::Image { pixels, .. }, Side::Unavailable(_)]) =
            preview([before, corrupt])?.context("Expected preview")?
        else {
            panic!("Expected an image and one unavailable revision");
        };
        assert_eq!(pixels.resolution(), [1024, 1024]);
        let missing = (OsStr::new("file"), None);
        assert!(preview([missing, corrupt]).is_err());
        assert!(preview([missing, (OsStr::new("file.rs"), Some(b"fn main() {}"))])?.is_none());
        Ok(())
    }

    #[test]
    fn rejects_images_larger_than_the_preview_dimensions() -> Result<()> {
        let mut png = Vec::new();
        PngEncoder::new(&mut png).write_image(&[0; 4097], 4097, 1, ExtendedColorType::L8)?;
        assert!(decode(&png).is_err());
        Ok(())
    }
}
