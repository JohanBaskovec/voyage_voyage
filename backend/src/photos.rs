//! Photos : décodage, rotation selon l'EXIF, redimensionnement et
//! réencodage en JPEG. Le réencodage supprime toutes les métadonnées,
//! dont la position GPS de la photo.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use anyhow::Context;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};

/// Plus grand côté de la photo publiée.
pub const LARGE_PX: u32 = 2048;
/// Plus grand côté de la vignette.
pub const THUMB_PX: u32 = 480;
/// Taille maximale d'un envoi.
pub const MAX_UPLOAD_BYTES: usize = 40 * 1024 * 1024;

/// Plus grand côté d'une photo de profil (contact privé).
pub const AVATAR_PX: u32 = 800;
/// Taille maximale d'un envoi de photo de profil.
pub const MAX_AVATAR_UPLOAD_BYTES: usize = 10 * 1024 * 1024;

pub struct Processed {
    pub large: Vec<u8>,
    pub thumb: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Erreur due au fichier envoyé (et non au serveur).
#[derive(Debug)]
pub struct InvalidImage(pub String);

fn decode_and_orient(bytes: &[u8]) -> Result<DynamicImage, InvalidImage> {
    let invalid = |e: image::ImageError| InvalidImage(format!("unreadable image: {e}"));
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| InvalidImage(e.to_string()))?;
    // Protège contre les images piégées (dimensions énormes).
    let mut limits = Limits::default();
    limits.max_image_width = Some(16_000);
    limits.max_image_height = Some(16_000);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(invalid)?;
    let orientation = decoder.orientation().map_err(invalid)?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(invalid)?;
    img.apply_orientation(orientation);
    Ok(img)
}

pub fn process(bytes: &[u8]) -> Result<Processed, InvalidImage> {
    let img = decode_and_orient(bytes)?;
    let large = shrink(&img, LARGE_PX);
    let thumb = shrink(&large, THUMB_PX);
    Ok(Processed {
        width: large.width(),
        height: large.height(),
        large: encode(&large, 82),
        thumb: encode(&thumb, 78),
    })
}

/// Redimensionne et réencode une photo de contact en JPEG sans métadonnées.
pub fn process_avatar(bytes: &[u8]) -> Result<Vec<u8>, InvalidImage> {
    let img = decode_and_orient(bytes)?;
    let resized = shrink(&img, AVATAR_PX);
    Ok(encode(&resized, 84))
}

fn shrink(img: &DynamicImage, max: u32) -> DynamicImage {
    if img.width() <= max && img.height() <= max {
        img.clone()
    } else {
        img.resize(max, max, FilterType::Lanczos3)
    }
}

fn encode(img: &DynamicImage, quality: u8) -> Vec<u8> {
    let rgb = img.to_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(&rgb)
        .expect("JPEG encoding into memory cannot fail");
    out
}

/// Nom de fichier aléatoire (impossible à deviner).
pub fn random_name() -> anyhow::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("getrandom: {e}"))?;
    Ok(hex::encode(bytes))
}

pub fn large_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.jpg"))
}

pub fn thumb_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}-s.jpg"))
}

pub fn video_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.mp4"))
}

pub fn video_url(name: &str) -> String {
    format!("/media/{name}.mp4")
}

pub fn large_url(name: &str) -> String {
    format!("/media/{name}.jpg")
}

pub fn thumb_url(name: &str) -> String {
    format!("/media/{name}-s.jpg")
}

/// Écrit les deux fichiers (via un fichier temporaire, pour ne jamais
/// laisser une photo à moitié écrite).
pub fn save(dir: &Path, name: &str, p: &Processed) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    for (path, data) in [
        (thumb_path(dir, name), &p.thumb),
        (large_path(dir, name), &p.large),
    ] {
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, data).with_context(|| format!("cannot write {}", tmp.display()))?;
        std::fs::rename(&tmp, &path)?;
    }
    Ok(())
}

pub fn remove(dir: &Path, name: &str) {
    for path in [
        large_path(dir, name),
        thumb_path(dir, name),
        video_path(dir, name),
    ] {
        if let Err(e) = std::fs::remove_file(&path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("cannot remove {}: {e}", path.display());
        }
    }
}

/// Écrit une photo de profil privée de façon atomique (`{name}.jpg`).
pub fn save_avatar(dir: &Path, name: &str, data: &[u8]) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let path = large_path(dir, name);
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data).with_context(|| format!("cannot write {}", tmp.display()))?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn remove_avatar(dir: &Path, name: &str) {
    let path = large_path(dir, name);
    if let Err(e) = std::fs::remove_file(&path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("cannot remove {}: {e}", path.display());
    }
}

/// Vérifie un nom de fichier photo de contact (32 caractères hexa + « .jpg »).
pub fn is_valid_avatar_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".jpg") else {
        return false;
    };
    stem.len() == 32
        && stem
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Vérifie un nom de fichier demandé dans /media/ (32 caractères hexa,
/// puis « .jpg », « -s.jpg » ou « .mp4 »).
pub fn is_valid_file_name(name: &str) -> bool {
    let stem = if let Some(stem) = name.strip_suffix(".mp4") {
        stem
    } else if let Some(stem) = name.strip_suffix(".jpg") {
        stem.strip_suffix("-s").unwrap_or(stem)
    } else {
        return false;
    };
    stem.len() == 32
        && stem
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};

    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let img = DynamicImage::ImageRgb8(ImageBuffer::from_fn(w, h, |x, y| {
            Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        }));
        encode(&img, 90)
    }

    #[test]
    fn resizes_large_photos() {
        let p = process(&jpeg(4000, 3000)).unwrap();
        assert_eq!((p.width, p.height), (2048, 1536));
        let thumb = image::load_from_memory(&p.thumb).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (480, 360));
    }

    #[test]
    fn keeps_small_photos() {
        let p = process(&jpeg(800, 600)).unwrap();
        assert_eq!((p.width, p.height), (800, 600));
    }

    /// JPEG avec une étiquette EXIF « orientation = 6 » (photo prise en
    /// portrait, à tourner de 90° dans le sens horaire).
    fn rotated_jpeg(w: u32, h: u32) -> Vec<u8> {
        let plain = jpeg(w, h);
        let mut tiff = b"MM\0*\0\0\0\x08".to_vec();
        tiff.extend([0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0]);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(tiff);
        let len = (app1.len() + 2) as u16;
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
        out.extend(len.to_be_bytes());
        out.extend(app1);
        out.extend(&plain[2..]);
        out
    }

    #[test]
    fn applies_exif_orientation_and_strips_metadata() {
        let p = process(&rotated_jpeg(400, 300)).unwrap();
        assert_eq!((p.width, p.height), (300, 400));
        assert!(!p.large.windows(4).any(|w| w == b"Exif"));
    }

    #[test]
    fn rejects_garbage() {
        assert!(process(b"not an image at all").is_err());
    }

    #[test]
    fn file_names() {
        assert!(is_valid_file_name("0123456789abcdef0123456789abcdef.jpg"));
        assert!(is_valid_file_name("0123456789abcdef0123456789abcdef-s.jpg"));
        assert!(!is_valid_file_name("0123456789ABCDEF0123456789abcdef.jpg"));
        assert!(!is_valid_file_name("../etc/passwd"));
        assert!(!is_valid_file_name("0123456789abcdef0123456789abcdef.png"));
        assert!(is_valid_file_name("0123456789abcdef0123456789abcdef.mp4"));
        assert!(!is_valid_file_name(
            "0123456789abcdef0123456789abcdef-s.mp4"
        ));
    }
}
