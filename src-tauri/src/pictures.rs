//! Images des captures : JPEG de 1440p au plus, images importées, miniatures. Partagé avec le
//! moteur du Steam Deck.

use std::path::{Path, PathBuf};

use image::{imageops::FilterType, DynamicImage, ImageDecoder, RgbImage};
use time::OffsetDateTime;

use crate::error::{log_err, AppError, AppResult};
use crate::shots;
use crate::state::AppState;

/// Taille maximale (1440p) : les écrans plus grands sont réduits.
const MAX: (u32, u32) = (2560, 1440);
const JPEG_QUALITY: u8 = 88;
/// Taille maximale d'une image importée.
const IMPORT_MAX: u64 = 60 * 1024 * 1024;
/// Mémoire maximale d'une image ouverte : un petit fichier peut en cacher une énorme.
const DECODED_MAX: u64 = 512 * 1024 * 1024;

/// Enregistre `image` en JPEG (1440p au plus) sous `name`, dans le dossier `dir` des captures ;
/// rend « dossier/nom ».
pub fn write_jpeg(config_dir: &Path, dir: &str, name: &str, image: RgbImage) -> AppResult<String> {
    let mut image = DynamicImage::ImageRgb8(image);
    if image.width() > MAX.0 || image.height() > MAX.1 {
        image = image.resize(MAX.0, MAX.1, FilterType::Triangle);
    }
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY)
        .encode_image(&image)
        .map_err(|e| log_err(AppError::CaptureFailed, "encodage de la capture", e))?;
    let folder = shots::root(config_dir).join(dir);
    std::fs::create_dir_all(&folder).map_err(|e| log_err(AppError::Disk, "dossier des captures", e))?;
    crate::safe_file::write_atomic(&folder.join(name), jpeg).map_err(|e| log_err(AppError::Disk, "écriture de la capture", e))?;
    Ok(format!("{dir}/{name}"))
}

/// Lit une image venue de l'extérieur (fichier du joueur, serveur) : taille limitée, orientation
/// de l'appareil photo appliquée.
fn decode(bytes: Vec<u8>) -> AppResult<DynamicImage> {
    let bad = |e: image::ImageError| log_err(AppError::ImageUnreadable, "image illisible", e);
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(16384), Some(16384));
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| bad(e.into()))?;
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(bad)?;
    // `from_decoder` ne vérifie que la largeur et la hauteur.
    if decoder.total_bytes() > DECODED_MAX {
        return Err(AppError::ImageUnreadable);
    }
    let orientation = decoder.orientation().map_err(bad)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(bad)?;
    image.apply_orientation(orientation);
    Ok(image)
}

/// Convertit une image reçue (collée) et la range sous `name` dans le dossier `dir`.
pub fn keep(config_dir: &Path, dir: &str, name: &str, bytes: Vec<u8>) -> AppResult<String> {
    if bytes.len() as u64 > IMPORT_MAX {
        return Err(AppError::ImageUnreadable);
    }
    write_jpeg(config_dir, dir, name, decode(bytes)?.into_rgb8())
}

/// Convertit un fichier image et le range dans le dossier `dir`, daté du fichier.
pub fn keep_file(config_dir: &Path, dir: &str, path: &Path) -> AppResult<String> {
    let unreadable = |e: std::io::Error| log_err(AppError::ImageUnreadable, "lecture d'une image", e);
    let info = std::fs::metadata(path).map_err(unreadable)?;
    if !info.is_file() || info.len() > IMPORT_MAX {
        return Err(AppError::ImageUnreadable);
    }
    let date = info.modified().map_or_else(|_| OffsetDateTime::now_utc(), OffsetDateTime::from);
    keep(config_dir, dir, &shots::new_name(date), std::fs::read(path).map_err(unreadable)?)
}

/// Miniature d'une image du cache, à côté d'elle (faite une seule fois).
fn thumbnail(source: &Path) -> AppResult<PathBuf> {
    let target = source.with_extension("mini.jpg");
    if target.exists() {
        return Ok(target);
    }
    let bytes = std::fs::read(source).map_err(|e| log_err(AppError::Cache, "lecture d'une capture", e))?;
    let mut jpeg = Vec::new();
    decode(bytes)?.thumbnail(640, 640).into_rgb8().write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80))
        .map_err(|e| log_err(AppError::Cache, "miniature", e))?;
    crate::safe_file::write_atomic(&target, jpeg).map_err(|e| log_err(AppError::Cache, "miniature", e))?;
    Ok(target)
}

/// Chemin local d'une capture, prête à être affichée : `capture:<dossier>/<nom>` (en attente ici)
/// ou `<serveur>/api/screenshots/<id>/content`, suivie de `#mini` pour sa miniature. `None` : ce
/// n'est pas l'adresse d'une capture.
pub async fn cached(state: &AppState, url: &str) -> Option<AppResult<PathBuf>> {
    let (url, mini) = url.strip_suffix("#mini").map_or((url, false), |u| (u, true));
    let images = state.cache_dir.join("images");
    let path = if let Some(key) = url.strip_prefix("capture:") {
        // Copiée : l'interface ne lit que le cache (SL16).
        shots::local_file(&state.config_dir, key).ok_or(AppError::Internal).and_then(|source| {
            let copy = local_copy(state, key);
            if !copy.exists() {
                std::fs::create_dir_all(&images).and_then(|_| std::fs::copy(&source, &copy)).map_err(|e| log_err(AppError::Cache, "copie d'une capture", e))?;
            }
            Ok(copy)
        })
    } else {
        let client = match state.client() {
            Ok(c) => c,
            Err(e) => return Some(Err(e)),
        };
        let path = server_path(client.base(), url)?;
        crate::cache::cached_download(&client, &images, url, &path, Some("jpg")).await
    };
    Some(match path {
        Ok(path) if mini => tokio::task::spawn_blocking(move || thumbnail(&path)).await.unwrap_or_else(|e| Err(log_err(AppError::Internal, "miniature", e))),
        path => path,
    })
}

/// Copie, dans le cache, d'une capture en attente.
fn local_copy(state: &AppState, key: &str) -> PathBuf {
    state.cache_dir.join("images").join(format!("{}.jpg", crate::cache::hash_name(&format!("capture:{key}"))))
}

/// Efface du cache la copie et la miniature d'une capture en attente.
pub fn forget(state: &AppState, key: &str) {
    let copy = local_copy(state, key);
    let _ = std::fs::remove_file(copy.with_extension("mini.jpg"));
    let _ = std::fs::remove_file(copy);
}

/// Chemin d'une capture sur le serveur ; `None` pour toute autre adresse.
fn server_path(base: &str, url: &str) -> Option<String> {
    let path = url.strip_prefix(base)?.strip_prefix('/')?;
    let id = path.strip_prefix("api/screenshots/")?.strip_suffix("/content")?;
    (!id.is_empty() && id.bytes().all(|c| c.is_ascii_digit())).then(|| path.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_screenshots() {
        let b = "https://romm.example.org";
        assert_eq!(server_path(b, "https://romm.example.org/api/screenshots/7/content").as_deref(), Some("api/screenshots/7/content"));
        for bad in ["https://romm.example.org/api/screenshots/../users/me/content", "https://ailleurs.org/api/screenshots/7/content", "https://romm.example.org/api/users/7"] {
            assert_eq!(server_path(b, bad), None, "{bad}");
        }
    }

    // Import : un PNG devient un JPEG daté ; ce qui n'est pas une image est refusé.
    #[test]
    fn import_converts_and_refuses() {
        let dir = std::env::temp_dir().join(format!("farfa-images-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("image.png");
        RgbImage::from_pixel(20, 10, image::Rgb([1, 200, 3])).save(&png).unwrap();
        std::fs::File::options().write(true).open(&png).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_796_000_000)).unwrap();
        let key = keep_file(&dir, shots::IMPORT, &png).unwrap();
        assert!(key.starts_with("import/farfa-20261130-005320-"));
        let mini = thumbnail(&shots::local_file(&dir, &key).unwrap()).unwrap();
        assert_eq!(image::image_dimensions(mini).unwrap(), (640, 320));
        assert!(matches!(keep(&dir, shots::IMPORT, "x.jpg", b"<html>".to_vec()), Err(AppError::ImageUnreadable)));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
