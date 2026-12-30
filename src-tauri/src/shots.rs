//! Onglet « Captures » : captures du joueur, et celles que RomM garde (docs/romm-api.md §10).
//! Partagé avec le moteur du Steam Deck.
//!
//! Une capture reste sur ce PC, dans `<config>/captures/<romId>/`. Seule celle demandée pour un
//! trophée part sur RomM (place du NAS) ; reçue et rendue publique, elle est effacée d'ici. Serveur
//! éteint : elle attend, et repart au prochain envoi. Deux autres dossiers ne partent jamais seuls :
//! - `a-classer` : fenêtre inconnue, le joueur choisit le jeu ;
//! - `import` : images choisies, pas encore confirmées.
//!
//! Le nom du fichier (`farfa-AAAAMMJJ-HHMMSS-xxxxxxxx.jpg`, heure UTC) est unique et porte la
//! date de la capture. RomM remplace une image du même nom : un envoi recommencé après une
//! coupure ne crée donc pas de doublon.

use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;

use crate::error::{log_err, AppError, AppResult};
use crate::romm::auth;
use crate::romm::client::{parse_json, RommClient};
use crate::state::AppState;

pub const UNSORTED: &str = "a-classer";
pub const IMPORT: &str = "import";
/// Suppressions à refaire au retour du serveur : un fichier vide `<romId>/<nom>` par capture.
const TO_DELETE: &str = "a-supprimer";
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);

/// Dossier des captures en attente.
pub fn root(config_dir: &Path) -> PathBuf {
    config_dir.join("captures")
}

/// Nom d'une nouvelle capture prise à `date`.
pub fn new_name(date: OffsetDateTime) -> String {
    name(date, &uuid::Uuid::new_v4().simple().to_string())
}

/// `unique` : au moins 8 chiffres hexadécimaux en minuscules.
fn name(date: OffsetDateTime, unique: &str) -> String {
    let d = date.to_offset(time::UtcOffset::UTC);
    format!(
        "farfa-{:04}{:02}{:02}-{:02}{:02}{:02}-{}.jpg",
        d.year(), u8::from(d.month()), d.day(), d.hour(), d.minute(), d.second(), &unique[..8]
    )
}

/// Date portée par le nom d'une capture. `None` : ce n'est pas un nom de `new_name`.
fn date_of(name: &str) -> Option<String> {
    let rest = name.strip_prefix("farfa-")?.strip_suffix(".jpg")?;
    let b = rest.as_bytes();
    let hex = |c: &u8| c.is_ascii_digit() || (b'a'..=b'f').contains(c);
    if b.len() != 24 || b[8] != b'-' || b[15] != b'-' || !b[16..].iter().all(hex) || !b[..8].iter().chain(&b[9..15]).all(u8::is_ascii_digit) {
        return None;
    }
    Some(format!("{}-{}-{}T{}:{}:{}Z", &rest[..4], &rest[4..6], &rest[6..8], &rest[9..11], &rest[11..13], &rest[13..15]))
}

/// Fichier d'une capture en attente, désignée par « dossier/nom ». Refuse tout autre chemin :
/// ces noms reviennent de l'interface.
pub fn local_file(config_dir: &Path, key: &str) -> Option<PathBuf> {
    let (dir, name) = key.split_once('/')?;
    let known = dir == UNSORTED || dir == IMPORT || dir.parse::<i64>().is_ok_and(|id| id.to_string() == dir);
    (known && date_of(name).is_some()).then(|| root(config_dir).join(dir).join(name))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shot {
    /// Identifiant RomM ; `None` : pas encore envoyée.
    pub id: Option<i64>,
    /// « dossier/nom » d'une capture gardée sur ce PC.
    pub file: Option<String>,
    /// Adresse à donner à `image_path`.
    pub url: String,
    pub user_id: Option<i64>,
    pub username: Option<String>,
    pub avatar: bool,
    pub mine: bool,
    pub date: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotList {
    pub shots: Vec<Shot>,
    /// Serveur injoignable : dernière liste connue.
    pub offline: bool,
}

/// Captures de `dir` en attente sur ce PC.
pub fn local(config_dir: &Path, dir: &str) -> Vec<Shot> {
    let Ok(files) = std::fs::read_dir(root(config_dir).join(dir)) else { return Vec::new() };
    let mut shots: Vec<Shot> = files
        .filter_map(Result::ok)
        .filter_map(|f| {
            let name = f.file_name().into_string().ok()?;
            let date = date_of(&name)?;
            let key = format!("{dir}/{name}");
            Some(Shot { id: None, url: format!("capture:{key}"), file: Some(key), user_id: None, username: None, avatar: false, mine: true, date })
        })
        .collect();
    shots.sort_by(|a, b| b.date.cmp(&a.date));
    shots
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RawShot {
    id: i64,
    user_id: i64,
    #[serde(default)]
    username: String,
    #[serde(default)]
    user_avatar_path: Option<String>,
    #[serde(default)]
    file_name: String,
    #[serde(default)]
    is_gallery: bool,
    created_at: String,
}

#[derive(Default, Serialize, Deserialize)]
struct RawGame {
    #[serde(default)]
    all_user_screenshots: Vec<RawShot>,
    /// Compte du joueur (ajouté par nous, pour la copie gardée hors ligne).
    #[serde(default)]
    me: i64,
}

/// Captures d'un jeu et compte du joueur, lus dans RomM.
async fn read_game(client: &RommClient, rom_id: i64) -> AppResult<RawGame> {
    let me = auth::me(client).await?;
    let game: RawGame = client.get_json(&format!("api/roms/{rom_id}")).await?;
    Ok(RawGame { me: me.id, ..game })
}

/// Captures d'un jeu, les plus récentes d'abord : celles de RomM puis celles qui attendent ici.
/// Serveur injoignable : la dernière liste connue.
pub async fn list(state: &AppState, rom_id: i64) -> AppResult<ShotList> {
    let copy = state.cache_dir.join("captures").join(format!("{rom_id}.json"));
    let client = state.client()?;
    let (game, offline) = match read_game(&client, rom_id).await {
        Ok(game) => {
            let saved = std::fs::create_dir_all(state.cache_dir.join("captures")).and_then(|_| crate::safe_file::write_atomic(&copy, json!(game).to_string()));
            if let Err(e) = saved {
                tracing::warn!("liste des captures non gardée: {e}");
            }
            (game, false)
        }
        Err(AppError::ServerUnreachable | AppError::Server) => {
            (std::fs::read(&copy).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default(), true)
        }
        Err(e) => return Err(e),
    };
    let mut shots = local(&state.config_dir, &rom_id.to_string());
    // Envoi pas fini (reçue mais pas encore publique) : une seule des deux est montrée.
    let waiting: Vec<String> = shots.iter().filter_map(|s| s.file.as_deref()?.rsplit('/').next().map(String::from)).collect();
    shots.extend(game.all_user_screenshots.into_iter().filter(|s| s.is_gallery && !waiting.contains(&s.file_name)).map(|s| Shot {
        id: Some(s.id),
        file: None,
        url: format!("{}/api/screenshots/{}/content", client.base(), s.id),
        user_id: Some(s.user_id),
        mine: s.user_id == game.me,
        username: Some(s.username),
        avatar: s.user_avatar_path.is_some_and(|p| !p.is_empty()),
        date: date_of(&s.file_name).unwrap_or(s.created_at),
    }));
    shots.sort_by(|a, b| b.date.cmp(&a.date));
    Ok(ShotList { shots, offline })
}

/// Range une capture en attente sur un jeu, avec une autre date si `date` (secondes) est donnée.
/// Rend sa nouvelle place, « jeu/nom ».
pub fn assign(config_dir: &Path, key: &str, rom_id: i64, date: Option<i64>) -> AppResult<String> {
    let from = local_file(config_dir, key).ok_or(AppError::Internal)?;
    let name = match date {
        Some(s) => new_name(OffsetDateTime::from_unix_timestamp(s).ok().filter(|d| (1970..=9999).contains(&d.year())).ok_or(AppError::Internal)?),
        None => from.file_name().unwrap_or_default().to_string_lossy().into_owned(),
    };
    let dir = root(config_dir).join(rom_id.to_string());
    std::fs::create_dir_all(&dir)
        .and_then(|_| std::fs::rename(&from, dir.join(&name)))
        .map_err(|e| log_err(AppError::Disk, "rangement d'une capture", e))?;
    Ok(format!("{rom_id}/{name}"))
}

/// Compte des captures en attente (« serveur numéro ») ; `None` : pas encore connecté.
pub fn current_owner(config_dir: &Path) -> Option<String> {
    std::fs::read_to_string(owner_file(config_dir)).ok()
}

/// Compte écrit dans le fichier `compte`.
fn owner(server: &str, user_id: i64) -> String {
    format!("{} {user_id}", server.trim_end_matches('/'))
}

fn owner_file(config_dir: &Path) -> PathBuf {
    root(config_dir).join("compte")
}

/// Retient à quel compte appartiennent les captures en attente. Un autre compte se connecte :
/// celles d'avant sont mises de côté, et reviennent avec leur joueur. En cas d'échec, le fichier
/// `compte` garde l'ancien compte : `send_pending` n'envoie alors rien.
pub fn set_owner(config_dir: &Path, server: &str, user_id: i64) {
    let file = owner_file(config_dir);
    let owner = owner(server, user_id);
    let before = current_owner(config_dir);
    if before.as_ref() == Some(&owner) {
        return;
    }
    let waiting = root(config_dir);
    let aside = |owner: &str| waiting.join(format!("compte-{}", &crate::cache::hash_name(owner)[..16]));
    let done = before
        .map_or(Ok(()), |before| move_captures(&waiting, &aside(&before)))
        .and_then(|_| move_captures(&aside(&owner), &waiting))
        .and_then(|_| std::fs::create_dir_all(&waiting))
        .and_then(|_| crate::safe_file::write_atomic(&file, &owner));
    if let Err(e) = done {
        tracing::warn!("compte des captures non retenu: {e}");
    }
}

/// Déplace toutes les captures d'un joueur (jeux, à classer, importées, à supprimer) d'un dossier
/// à l'autre.
fn move_captures(from: &Path, to: &Path) -> std::io::Result<()> {
    let games = |dir: &Path, prefix: &str| waiting_games(dir).into_iter().map(|id| format!("{prefix}{id}")).collect::<Vec<_>>();
    let mut dirs = games(from, "");
    dirs.extend(games(&from.join(TO_DELETE), &format!("{TO_DELETE}/")));
    dirs.extend([UNSORTED, IMPORT].iter().filter(|d| from.join(d).is_dir()).map(|d| d.to_string()));
    for dir in dirs {
        let (from, to) = (from.join(&dir), to.join(&dir));
        std::fs::create_dir_all(&to)?;
        for file in std::fs::read_dir(&from)?.filter_map(Result::ok) {
            std::fs::rename(file.path(), to.join(file.file_name()))?;
        }
    }
    Ok(())
}

/// Jeux qui ont un dossier de captures dans `dir`.
fn waiting_games(dir: &Path) -> Vec<i64> {
    std::fs::read_dir(dir).into_iter().flatten().filter_map(|d| d.ok()?.file_name().to_str()?.parse().ok()).collect()
}

/// Range sur un jeu les captures prises avec Steam (STEAM + R1) depuis `since`, dans le dossier
/// `steam`. Seulement celles du raccourci `shortcut` : une autre application ouverte pendant la
/// partie (navigateur…) ne doit pas être publiée.
/// Le nom vient du fichier : une capture reprise deux fois ne fait pas de doublon.
#[cfg_attr(feature = "gui", allow(dead_code))]
pub fn take_from_steam(config_dir: &Path, steam: &Path, shortcut: u32, rom_id: i64, since: std::time::SystemTime) -> usize {
    let entries = |dir: PathBuf| std::fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok).map(|e| e.path());
    let mut taken = 0;
    // Steam ne garde que les 24 derniers bits du raccourci : 0xF43D00A9 donne le dossier 0xD03D00A9
    // (0x3D00A9 avant décembre 2026).
    let ours = |dir: &PathBuf| dir.file_name().and_then(|n| n.to_str()?.parse::<u32>().ok()).is_some_and(|n| n & 0xFF_FFFF == shortcut & 0xFF_FFFF);
    for path in entries(steam.join("userdata")).flat_map(|user| entries(user.join("760/remote"))).filter(ours).flat_map(|app| entries(app.join("screenshots"))) {
        let Some(date) = path.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()).filter(|d| *d >= since) else { continue };
        let name = name(date.into(), &crate::cache::hash_name(&path.to_string_lossy()));
        let kept = std::fs::read(&path)
            .map_err(|e| log_err(AppError::ImageUnreadable, "lecture d'une capture Steam", e))
            .and_then(|bytes| crate::pictures::keep(config_dir, &rom_id.to_string(), &name, bytes));
        match kept {
            Ok(_) => taken += 1,
            Err(e) => tracing::warn!("capture Steam ignorée: {}", e.code()),
        }
    }
    taken
}

/// Efface une capture en attente et sa copie du cache. Partie entre-temps, même en partie : elle
/// est aussi supprimée de RomM, tout de suite ou au retour du serveur.
pub async fn delete_local(state: &AppState, key: &str) -> AppResult<()> {
    let file = local_file(&state.config_dir, key).ok_or(AppError::Internal)?;
    crate::pictures::forget(state, key);
    let was_here = match std::fs::remove_file(&file) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(log_err(AppError::Disk, "suppression d'une capture", e)),
    };
    let (dir, name) = key.split_once('/').unwrap_or_default();
    // À classer ou importée : jamais envoyée.
    let Ok(rom_id) = dir.parse::<i64>() else { return Ok(()) };
    // L'envoi en cours finit d'abord : il voit que le fichier n'est plus là.
    let _one = SENDING.lock().await;
    match delete_named(state, rom_id, name).await {
        // Serveur éteint : un envoi a pu commencer avant la coupure, on revérifiera à son retour.
        Err(AppError::ServerUnreachable | AppError::Server | AppError::AuthInvalid) if was_here => {
            let dir = root(&state.config_dir).join(TO_DELETE).join(rom_id.to_string());
            std::fs::create_dir_all(&dir)
                .and_then(|_| std::fs::write(dir.join(name), b""))
                .map_err(|e| log_err(AppError::Disk, "suppression à refaire", e))
        }
        result => result,
    }
}

/// Supprime de RomM la capture `name` du joueur, si elle y est.
async fn delete_named(state: &AppState, rom_id: i64, name: &str) -> AppResult<()> {
    for id in sent_ids(state, rom_id, name).await? {
        delete(state, id).await?;
    }
    Ok(())
}

/// Identifiants RomM de la capture `name` du joueur (vide : pas encore envoyée, ou supprimée).
pub async fn sent_ids(state: &AppState, rom_id: i64, name: &str) -> AppResult<Vec<i64>> {
    let game = read_game(&state.client()?, rom_id).await?;
    Ok(game.all_user_screenshots.iter().filter(|s| s.user_id == game.me && s.file_name == name).map(|s| s.id).collect())
}

/// Refait les suppressions demandées pendant que le serveur était éteint.
async fn delete_pending(state: &AppState) {
    let todo = root(&state.config_dir).join(TO_DELETE);
    for rom_id in waiting_games(&todo) {
        for mark in std::fs::read_dir(todo.join(rom_id.to_string())).into_iter().flatten().filter_map(Result::ok) {
            if !is_owner(state).await {
                return;
            }
            match delete_named(state, rom_id, &mark.file_name().to_string_lossy()).await {
                Ok(()) => drop(std::fs::remove_file(mark.path())),
                Err(AppError::ServerUnreachable) => return,
                // Jeu retiré de RomM… : celle-ci sera réessayée, sans bloquer les autres.
                Err(e) => tracing::warn!("capture pas encore supprimée (jeu {rom_id}): {}", e.code()),
            }
        }
    }
}

/// Le compte connecté est-il celui des captures en attente ? Sans réponse sûre : non.
pub async fn is_owner(state: &AppState) -> bool {
    let Ok(client) = state.online_client() else { return false };
    let Ok(me) = auth::me(&client).await else { return false };
    current_owner(&state.config_dir).is_some_and(|o| o == owner(client.base(), me.id))
}

/// Supprime une capture de RomM (le serveur refuse celles des autres).
pub async fn delete(state: &AppState, id: i64) -> AppResult<()> {
    let client = state.client()?;
    client.send(client.delete(&format!("api/screenshots/{id}"), &json!({}))).await?;
    Ok(())
}

/// Envoie une capture puis la rend publique. Supprimée ici pendant l'envoi : retirée de RomM.
async fn upload(client: &RommClient, rom_id: i64, name: &str, jpeg: Vec<u8>, file: &Path) -> AppResult<()> {
    let part = Part::bytes(jpeg)
        .file_name(name.to_string())
        .mime_str("image/jpeg")
        .map_err(|e| log_err(AppError::Internal, "envoi d'une capture", e))?;
    let form = Form::new().part("screenshotFile", part);
    let resp = client.send(client.post_multipart(&format!("api/screenshots?rom_id={rom_id}"), form).timeout(UPLOAD_TIMEOUT)).await?;
    #[derive(Deserialize)]
    struct Created {
        id: i64,
    }
    let shot: Created = parse_json(resp).await?;
    if !file.exists() {
        client.send(client.delete(&format!("api/screenshots/{}", shot.id), &json!({}))).await?;
        return Ok(());
    }
    client.send(client.put(&format!("api/screenshots/{}", shot.id), &json!({ "is_public": true }))).await?;
    Ok(())
}

/// Un seul envoi à la fois.
static SENDING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Envoie les captures en attente ; rend les jeux qui en ont reçu. S'arrête si le serveur ne
/// répond plus : le reste attend le prochain envoi.
/// `during` : passé ce temps, n'en commence plus d'autre. `only` : seulement ces captures (« jeu/nom »).
pub async fn send_pending(state: &AppState, during: Duration, only: &[String]) -> AppResult<Vec<i64>> {
    let _one = SENDING.lock().await;
    let started = std::time::Instant::now();
    let mut sent = Vec::new();
    delete_pending(state).await;
    for rom_id in waiting_games(&root(&state.config_dir)) {
        for shot in local(&state.config_dir, &rom_id.to_string()) {
            if !shot.file.as_ref().is_some_and(|f| only.contains(f)) {
                continue;
            }
            if started.elapsed() > during {
                return Ok(sent);
            }
            let Some(path) = shot.file.as_deref().and_then(|k| local_file(&state.config_dir, k)) else { continue };
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            // Compte vérifié avant de lire le fichier : si un autre joueur se connecte entre les deux,
            // `set_owner` l'a déjà mis de côté et la lecture échoue.
            let Ok(client) = state.online_client() else { return Ok(sent) };
            if !is_owner(state).await {
                return Ok(sent);
            }
            // Effacée par le joueur entre-temps.
            let Ok(jpeg) = std::fs::read(&path) else { continue };
            match upload(&client, rom_id, &name, jpeg, &path).await {
                Ok(()) => {
                    let _ = std::fs::remove_file(&path);
                    tracing::info!("capture envoyée (jeu {rom_id})");
                    if !sent.contains(&rom_id) {
                        sent.push(rom_id);
                    }
                }
                Err(AppError::ServerUnreachable) => return Ok(sent),
                // Refusée (jeu retiré de RomM…) : les autres partent quand même.
                Err(e) => tracing::warn!("capture non envoyée (jeu {rom_id}): {}", e.code()),
            }
        }
    }
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        std::env::temp_dir().join(format!("farfa-captures-{}", uuid::Uuid::new_v4()))
    }

    // Captures Steam : seulement celles du raccourci du jeu, prises pendant la partie, sans doublon.
    #[test]
    fn steam_captures_of_the_session() {
        let dir = temp();
        let shot = |app: &str, name: &str, secs: u64| {
            let folder = dir.join("steam/userdata/1/760/remote").join(app).join("screenshots");
            std::fs::create_dir_all(folder.join("thumbnails")).unwrap();
            let file = folder.join(name);
            image::RgbImage::from_pixel(8, 8, image::Rgb([9, 90, 200])).save(&file).unwrap();
            std::fs::File::options().write(true).open(file).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
        };
        // Numéros relevés sur un vrai Deck : raccourci 0xB4642B80, dossiers 0xD0642B80 et 0x642B80.
        shot("3496225664", "a.jpg", 1_796_000_100);
        shot("6564736", "ancien-steam.jpg", 1_796_000_100);
        shot("3496225664", "avant.jpg", 1_795_000_000);
        shot("3111222333", "navigateur.jpg", 1_796_000_100);
        shot("7", "accueil.jpg", 1_796_000_100);
        shot("11998720", "jeu-steam.jpg", 1_796_000_100);
        let since = std::time::UNIX_EPOCH + Duration::from_secs(1_796_000_000);
        for _ in 0..2 {
            assert_eq!(take_from_steam(&dir, &dir.join("steam"), 0xB464_2B80, 42, since), 2);
        }
        let kept = local(&dir, "42");
        assert_eq!((kept.len(), kept[0].date.as_str()), (2, "2026-11-30T00:55:00Z"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn name_carries_its_date() {
        let name = new_name(OffsetDateTime::from_unix_timestamp(1_796_000_000).unwrap());
        assert_eq!(date_of(&name).as_deref(), Some("2026-11-30T00:53:20Z"));
        assert_ne!(name, new_name(OffsetDateTime::from_unix_timestamp(1_796_000_000).unwrap()));
        assert_eq!(date_of("factice-1.png"), None);
    }

    // Les noms viennent de l'interface : aucun ne sort du dossier des captures.
    #[test]
    fn only_our_files() {
        let dir = Path::new("/c");
        let name = new_name(OffsetDateTime::now_utc());
        assert!(local_file(dir, &format!("42/{name}")).is_some() && local_file(dir, &format!("a-classer/{name}")).is_some());
        for bad in [format!("../{name}"), format!("4 2/{name}"), format!("+42/{name}"), "42/../../settings.json".into(), "42/farfa-é0261130-005320-12345678.jpg".into(), name.clone()] {
            assert!(local_file(dir, &bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn assign_moves_and_changes_the_date() {
        let dir = temp();
        let unsorted = root(&dir).join(UNSORTED);
        std::fs::create_dir_all(&unsorted).unwrap();
        let name = new_name(OffsetDateTime::now_utc());
        std::fs::write(unsorted.join(&name), b"x").unwrap();
        assign(&dir, &format!("{UNSORTED}/{name}"), 42, Some(1_796_000_000)).unwrap();
        assert!(local(&dir, UNSORTED).is_empty());
        assert_eq!(local(&dir, "42")[0].date, "2026-11-30T00:53:20Z");
        std::fs::remove_dir_all(dir).unwrap();
    }

    // Un autre compte se connecte : les captures d'avant ne partent pas sous son nom, et
    // reviennent avec leur joueur.
    #[test]
    fn another_account_does_not_send_them() {
        let dir = temp();
        for folder in ["42", UNSORTED, "a-supprimer/42"] {
            std::fs::create_dir_all(root(&dir).join(folder)).unwrap();
            std::fs::write(root(&dir).join(folder).join(new_name(OffsetDateTime::now_utc())), b"x").unwrap();
        }
        for (user, waiting) in [(1, 1), (1, 1), (2, 0), (1, 1)] {
            set_owner(&dir, "https://romm.example.org", user);
            for folder in ["42", UNSORTED, "a-supprimer/42"] {
                assert_eq!(local(&dir, folder).len(), waiting, "compte {user}, {folder}");
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Faux RomM : coupe la connexion au `cut`-ième appel ; note les appels reçus.
    fn fake_romm(cut: usize, shot: &str) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        // La même réponse convient à tous les appels : compte 7, capture 7, jeu avec cette capture.
        let body = json!({ "id": 7, "username": "ami", "role": "viewer", "all_user_screenshots": [
            { "id": 7, "user_id": 7, "file_name": shot, "created_at": "" }, { "id": 8, "user_id": 9, "file_name": shot, "created_at": "" }
        ] }).to_string();
        let reply = format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        let base = format!("http://{}", server.local_addr().unwrap());
        let calls: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let seen = calls.clone();
        std::thread::spawn(move || {
            for (n, stream) in server.incoming().enumerate() {
                let mut stream = stream.unwrap();
                let mut request = Vec::new();
                let mut buf = [0u8; 4096];
                // Le contenu entier est lu avant de répondre.
                loop {
                    let r = stream.read(&mut buf).unwrap();
                    request.extend_from_slice(&buf[..r]);
                    let text = String::from_utf8_lossy(&request).to_string();
                    let Some(end) = text.find("\r\n\r\n") else { continue };
                    let len = text.to_lowercase().split("content-length: ").nth(1).and_then(|t| t.split("\r\n").next()?.parse().ok()).unwrap_or(0usize);
                    if request.len() >= end + 4 + len {
                        let file = text.split("filename=\"").nth(1).and_then(|t| t.split('"').next()).unwrap_or("").to_string();
                        seen.lock().unwrap().push(format!("{} {file}", text.lines().next().unwrap().trim_end_matches(" HTTP/1.1")));
                        break;
                    }
                }
                if n + 1 != cut {
                    let _ = stream.write_all(reply.as_bytes());
                }
            }
        });
        (base, calls)
    }

    // Partie pendant que le joueur confirmait la suppression : supprimée aussi de RomM, sans
    // toucher à celle d'un autre joueur qui porterait le même nom.
    #[tokio::test]
    async fn deleting_a_capture_already_sent() {
        let dir = temp();
        let state = AppState::new(dir.clone(), dir.join("log"), dir.join("cache"), dir.join("jeux"));
        let name = new_name(OffsetDateTime::now_utc());
        let (base, calls) = fake_romm(0, &name);
        state.set_client(Some(RommClient::new(&base, Some("rmm_x".into())).unwrap()));
        delete_local(&state, &format!("42/{name}")).await.unwrap();
        let deleted: Vec<String> = calls.lock().unwrap().iter().filter(|c| c.starts_with("DELETE")).cloned().collect();
        assert_eq!(deleted, ["DELETE /api/screenshots/7 "]);
        let _ = std::fs::remove_dir_all(dir);
    }

    // Supprimée pendant une coupure : refaite au retour du serveur, seulement avec le bon compte.
    #[tokio::test]
    async fn deletion_is_replayed_when_the_server_returns() {
        let dir = temp();
        let state = AppState::new(dir.clone(), dir.join("log"), dir.join("cache"), dir.join("jeux"));
        let name = new_name(OffsetDateTime::now_utc());
        std::fs::create_dir_all(root(&dir).join("42")).unwrap();
        std::fs::write(root(&dir).join("42").join(&name), b"jpeg").unwrap();
        state.set_client(Some(RommClient::new("http://127.0.0.1:9", Some("rmm_x".into())).unwrap()));
        delete_local(&state, &format!("42/{name}")).await.unwrap();
        let (base, calls) = fake_romm(0, &name);
        state.set_client(Some(RommClient::new(&base, Some("rmm_x".into())).unwrap()));
        let deleted = || calls.lock().unwrap().iter().filter(|c| c.starts_with("DELETE")).count();
        for (user, count) in [(1, 0), (7, 1), (7, 1)] {
            std::fs::write(owner_file(&dir), owner(&base, user)).unwrap();
            send_pending(&state, Duration::MAX, &[]).await.unwrap();
            assert_eq!(deleted(), count, "compte {user}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    // Supprimée ici pendant l'envoi : retirée de RomM, jamais rendue publique.
    #[tokio::test]
    async fn deleting_during_the_upload() {
        let (base, calls) = fake_romm(0, "");
        let client = RommClient::new(&base, Some("rmm_x".into())).unwrap();
        upload(&client, 42, "a.jpg", b"jpeg".to_vec(), &temp()).await.unwrap();
        assert_eq!(*calls.lock().unwrap(), ["POST /api/screenshots?rom_id=42 a.jpg", "DELETE /api/screenshots/7 "]);
    }

    // Serveur coupé entre l'envoi et le passage en public : la capture reste ici, puis repart sous
    // le même nom (RomM remplace : pas de doublon) et n'est effacée qu'une fois publique.
    #[tokio::test]
    async fn interrupted_upload_is_retried_under_the_same_name() {
        let dir = temp();
        let state = AppState::new(dir.clone(), dir.join("log"), dir.join("cache"), dir.join("jeux"));
        let folder = root(&dir).join("42");
        std::fs::create_dir_all(&folder).unwrap();
        let name = new_name(OffsetDateTime::now_utc());
        std::fs::write(folder.join(&name), b"jpeg").unwrap();
        let (base, calls) = fake_romm(4, &name);
        let asked = [format!("42/{name}")];
        state.set_client(Some(RommClient::new(&base, Some("rmm_x".into())).unwrap()));
        // Compte des captures inconnu : rien ne part.
        assert!(send_pending(&state, Duration::MAX, &asked).await.unwrap().is_empty() && !calls.lock().unwrap().iter().any(|c| c.starts_with("POST")));
        set_owner(&dir, &base, 7);
        assert!(send_pending(&state, Duration::MAX, &asked).await.unwrap().is_empty());
        assert!(folder.join(&name).exists());
        assert_eq!(send_pending(&state, Duration::MAX, &asked).await.unwrap(), vec![42]);
        assert!(!folder.join(&name).exists());
        let post = format!("POST /api/screenshots?rom_id=42 {name}");
        let put = "PUT /api/screenshots/7 ".to_string();
        let calls: Vec<String> = calls.lock().unwrap().iter().filter(|c| !c.starts_with("GET")).cloned().collect();
        assert_eq!(calls, vec![post.clone(), put.clone(), post, put]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
