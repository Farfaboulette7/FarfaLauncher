//! Cache local : métadonnées de la bibliothèque (JSON) et fichiers distants
//! (jaquettes, captures, livrets) pour un affichage rapide et hors ligne.

use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::error::{log_err, AppError, AppResult};
use crate::romm::client::RommClient;
use crate::romm::library::{self, Game, Manual, Platform};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySnapshot {
    pub server_url: String,
    /// Horodatage Unix (secondes) du dernier rafraîchissement.
    pub fetched_at: u64,
    #[serde(default)]
    pub platforms: Vec<Platform>,
    pub games: Vec<Game>,
}

fn library_file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("library.json")
}

pub fn load_library(cache_dir: &Path, server_url: &str) -> Option<LibrarySnapshot> {
    let text = std::fs::read_to_string(library_file(cache_dir)).ok()?;
    let snap: LibrarySnapshot = serde_json::from_str(&text)
        .map_err(|e| tracing::warn!("cache bibliothèque illisible: {e}"))
        .ok()?;
    // Cache d'avant les plateformes `portage-*` : ignoré, la liste est rechargée.
    (snap.server_url == server_url && !snap.platforms.is_empty()).then_some(snap)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FavoritesCache {
    server_url: String,
    rom_ids: Vec<i64>,
}

fn favorites_file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("favorites.json")
}

/// Derniers favoris connus (affichage hors ligne).
pub fn load_favorites(cache_dir: &Path, server_url: &str) -> Option<Vec<i64>> {
    let text = std::fs::read_to_string(favorites_file(cache_dir)).ok()?;
    let c: FavoritesCache = serde_json::from_str(&text).ok()?;
    (c.server_url == server_url).then_some(c.rom_ids)
}

pub fn save_favorites(cache_dir: &Path, server_url: &str, rom_ids: &[i64]) {
    let c = FavoritesCache { server_url: server_url.to_string(), rom_ids: rom_ids.to_vec() };
    let res = std::fs::create_dir_all(cache_dir)
        .and_then(|_| std::fs::write(favorites_file(cache_dir), serde_json::to_string(&c).unwrap_or_default()));
    if let Err(e) = res {
        tracing::warn!("favoris non mis en cache: {e}");
    }
}

/// Dernier compte connu (pseudo, avatar) : affiché hors ligne à la place du compte lu sur RomM.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountCache {
    server_url: String,
    username: String,
    avatar_url: Option<String>,
}

fn account_file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("account.json")
}

pub fn load_account(cache_dir: &Path, server_url: &str) -> Option<(String, Option<String>)> {
    let text = std::fs::read_to_string(account_file(cache_dir)).ok()?;
    let c: AccountCache = serde_json::from_str(&text).ok()?;
    (c.server_url == server_url).then_some((c.username, c.avatar_url))
}

pub fn save_account(cache_dir: &Path, server_url: &str, username: &str, avatar_url: Option<&str>) {
    let c = AccountCache { server_url: server_url.to_string(), username: username.to_string(), avatar_url: avatar_url.map(str::to_string) };
    let res = std::fs::create_dir_all(cache_dir)
        .and_then(|_| std::fs::write(account_file(cache_dir), serde_json::to_string(&c).unwrap_or_default()));
    if let Err(e) = res {
        tracing::warn!("compte non mis en cache: {e}");
    }
}

pub fn save_library(cache_dir: &Path, snap: &LibrarySnapshot) -> AppResult<()> {
    std::fs::create_dir_all(cache_dir).map_err(|e| log_err(AppError::Cache, "création du cache", e))?;
    let text = serde_json::to_string(snap).map_err(|e| log_err(AppError::Cache, "sérialisation du cache", e))?;
    let path = library_file(cache_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| log_err(AppError::Cache, "écriture du cache", e))
}

pub fn clear(cache_dir: &Path) -> AppResult<()> {
    match std::fs::remove_dir_all(cache_dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(log_err(AppError::Cache, "suppression du cache", e)),
    }
}

/// Anciennes versions : cache rangé directement dans le dossier de cache de
/// l'application. On n'efface que nos propres entrées, jamais le reste
/// (logs, données du WebView).
pub fn remove_legacy_entries(app_cache: &Path) {
    for dir in ["images", "manuals"] {
        let _ = std::fs::remove_dir_all(app_cache.join(dir));
    }
    let _ = std::fs::remove_file(app_cache.join("library.json"));
}

pub fn hash_name(key: &str) -> String {
    let digest = Sha1::digest(key.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn extension_of(url: &str) -> &str {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() && ext.len() <= 5 && ext.chars().all(|c| c.is_ascii_alphanumeric()) => ext,
        _ => "bin",
    }
}

/// Chemin local d'un fichier distant, téléchargé s'il n'est pas déjà en cache.
/// `key` identifie la version du fichier (URL avec cache-busting, id + date…).
/// Garde le cache des images sous `max_bytes` en retirant les plus anciennes :
/// parcourir une console de milliers de jeux ne doit pas remplir le disque.
pub fn prune_dir(dir: &Path, max_bytes: u64) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
        .filter_map(Result::ok)
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= max_bytes {
        return 0;
    }
    files.sort_by_key(|f| f.0);
    let mut removed = 0;
    for (_, size, path) in files {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= size;
            removed += size;
        }
    }
    removed
}

/// Livret PDF d'un jeu, téléchargé une fois dans `<cache>/manuals` (launcher et Deck).
pub async fn manual_file(client: &RommClient, cache_dir: &Path, rom_id: i64, manual: &Manual) -> AppResult<PathBuf> {
    let dir = cache_dir.join("manuals");
    match manual {
        Manual::Resource { url } => {
            let prefix = format!("{}/assets/", client.base());
            let rest = url.strip_prefix(&prefix).ok_or(AppError::Internal)?;
            cached_download(client, &dir, url, &format!("assets/{rest}"), Some("pdf")).await
        }
        Manual::File { file } => {
            let key = format!("{rom_id}:{}:{}:{}", file.id, file.size, file.sha1.as_deref().unwrap_or(""));
            cached_download(client, &dir, &key, &library::file_content_path(file), Some("pdf")).await
        }
    }
}

pub async fn cached_download(
    client: &RommClient,
    dir: &Path,
    key: &str,
    url_path: &str,
    ext_hint: Option<&str>,
) -> AppResult<PathBuf> {
    let ext = ext_hint.unwrap_or_else(|| extension_of(url_path)).to_ascii_lowercase();
    let path = dir.join(format!("{}.{ext}", hash_name(key)));
    if tokio::fs::try_exists(&path).await.unwrap_or(false) {
        return Ok(path);
    }
    tokio::fs::create_dir_all(dir).await.map_err(|e| log_err(AppError::Cache, "création du cache", e))?;
    // Délai d'attente sur la réponse, puis entre deux morceaux (L6).
    let resp = client.send_stream(client.get_stream(url_path)).await?;
    // Nom temporaire unique : deux demandes simultanées du même fichier ne se marchent pas dessus.
    let tmp = path.with_extension(format!("{ext}.part-{}", uuid::Uuid::new_v4().simple()));
    let mut out = tokio::fs::File::create(&tmp).await.map_err(|e| log_err(AppError::Cache, "fichier de cache", e))?;
    let mut body = resp.bytes_stream();
    loop {
        let next = tokio::time::timeout(crate::romm::client::IDLE_TIMEOUT, body.next()).await;
        let chunk = match next {
            Ok(Some(chunk)) => chunk.map_err(|e| log_err(AppError::Download, "téléchargement vers le cache", e))?,
            Ok(None) => break,
            Err(_) => {
                drop(out);
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err(log_err(AppError::Download, "téléchargement vers le cache", "aucune donnée reçue depuis 60 s"));
            }
        };
        out.write_all(&chunk).await.map_err(|e| log_err(AppError::Cache, "écriture du cache", e))?;
    }
    out.flush().await.map_err(|e| log_err(AppError::Cache, "écriture du cache", e))?;
    drop(out);
    if let Err(e) = tokio::fs::rename(&tmp, &path).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        // Une autre demande l'a déjà posé : c'est le même fichier.
        if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
            return Err(log_err(AppError::Cache, "finalisation du cache", e));
        }
    }
    Ok(path)
}

async fn starts_with(path: &Path, magic: &[u8]) -> bool {
    let mut head = vec![0u8; magic.len()];
    match tokio::fs::File::open(path).await {
        Ok(mut f) => f.read_exact(&mut head).await.is_ok() && head == magic,
        Err(_) => false,
    }
}

/// `cached_download` pour un fichier à signature connue (`RIFF`, `OggS`…). Un fichier
/// qui ne la porte pas (ex. page HTML d'un reverse proxy renvoyée avec un 200) est
/// retiré du cache et retéléchargé une fois.
pub async fn cached_download_checked(
    client: &RommClient,
    dir: &Path,
    key: &str,
    url_path: &str,
    ext: &str,
    magic: &[u8],
) -> AppResult<PathBuf> {
    for attempt in 0..2 {
        let path = cached_download(client, dir, key, url_path, Some(ext)).await?;
        if starts_with(&path, magic).await {
            return Ok(path);
        }
        let _ = tokio::fs::remove_file(&path).await;
        tracing::warn!("{url_path} : réponse inattendue (pas un fichier .{ext}), retirée du cache (essai {})", attempt + 1);
    }
    Err(AppError::Download)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Le dernier compte connu ne s'affiche que pour son serveur.
    #[test]
    fn account_kept_for_its_server() {
        let dir = std::env::temp_dir().join(format!("farfa-compte-{}", uuid::Uuid::new_v4()));
        assert_eq!(load_account(&dir, "https://romm.example.org"), None);
        save_account(&dir, "https://romm.example.org", "farfa", Some("https://romm.example.org/api/users/1/avatar?v=1"));
        let (name, avatar) = load_account(&dir, "https://romm.example.org").unwrap();
        assert_eq!((name.as_str(), avatar.is_some()), ("farfa", true));
        assert_eq!(load_account(&dir, "https://autre.example.org"), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// SL16 : l'interface ne lit par `asset:` (`convertFileSrc`) que des fichiers de ce cache,
    /// tous sous `<cache de l'application>/cache` (`lib.rs` : `app_cache.join("cache")`). La
    /// portée de `tauri.conf.json` doit s'y limiter : le reste du dossier contient aussi les
    /// journaux et les données du WebView (Windows).
    #[test]
    fn asset_protocol_sees_only_the_cache_subfolder() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let scope = &conf["app"]["security"]["assetProtocol"]["scope"];
        assert_eq!(scope, &serde_json::json!(["$APPCACHE/cache/**"]));
    }

    #[test]
    fn prune_removes_the_oldest_until_under_the_limit() {
        let dir = std::env::temp_dir().join(format!("farfa-prune-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for (nom, age) in [("vieux", 300u64), ("moyen", 200), ("recent", 100)] {
            let p = dir.join(nom);
            std::fs::write(&p, vec![0u8; 10]).unwrap();
            let f = std::fs::File::options().write(true).open(&p).unwrap();
            f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(age)).unwrap();
        }
        assert_eq!(prune_dir(&dir, 30), 0);
        assert_eq!(prune_dir(&dir, 15), 20);
        assert!(!dir.join("vieux").exists() && !dir.join("moyen").exists() && dir.join("recent").exists());
        assert_eq!(prune_dir(&dir.join("absent"), 1), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn clear_only_touches_our_cache() {
        let root = std::env::temp_dir().join(format!("farfa-cache-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("logs")).unwrap();
        std::fs::create_dir_all(root.join("EBWebView")).unwrap();
        std::fs::create_dir_all(root.join("cache/images")).unwrap();
        std::fs::write(root.join("library.json"), "{}").unwrap();
        clear(&root.join("cache")).unwrap();
        remove_legacy_entries(&root);
        assert!(root.join("logs").exists() && root.join("EBWebView").exists());
        assert!(!root.join("cache").exists() && !root.join("library.json").exists());
    }

    #[test]
    fn extensions() {
        assert_eq!(extension_of("https://x/assets/romm/resources/roms/1/2/cover/big.png?ts=2026"), "png");
        assert_eq!(extension_of("/a/b/noext"), "bin");
        assert_eq!(extension_of("/a/b/c.webp#x"), "webp");
    }
}
