//! Trophées : les défis de l'administrateur, gardés par FarfaRomManager (`/api/trophies`, son
//! `docs/architecture.md` §6.10). Rien à voir avec RetroAchievements (`achievements.rs`).
//! Partagé avec le moteur du Steam Deck.
//!
//! Les images sont des captures de RomM (`shots.rs`) : un trophée ne connaît que leur identifiant.
//!
//! Une demande de validation passe toujours par le fichier `<config>/demandes-trophees.json`, puis
//! part dès que possible : serveur éteint ou capture pas encore envoyée, elle attend. Sa clé
//! (`key`) la suit : le gestionnaire ignore une demande déjà reçue, donc pas de doublon.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{log_err, AppError, AppResult};
use crate::manager::send_explained;
use crate::romm::client::{parse_json, RommClient};
use crate::shots;
use crate::state::AppState;

/// Étape demandée, avec sa capture : déjà sur RomM (`shot`) ou en attente ici (`file`, « jeu/nom »).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub step: String,
    #[serde(default)]
    pub shot: Option<i64>,
    #[serde(default)]
    pub file: Option<String>,
    /// Date de réussite, en secondes.
    pub date: i64,
    #[serde(default)]
    pub comment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    /// Donnés par `request`.
    #[serde(default)]
    pub key: String,
    /// Compte qui demande (`shots::current_owner`) : un autre joueur ne l'envoie pas à sa place.
    #[serde(default)]
    pub owner: String,
    pub trophy: String,
    pub steps: Vec<Step>,
    /// Refus du serveur ou capture disparue : la demande ne repart plus, le joueur est prévenu.
    #[serde(default)]
    pub error: Option<String>,
}

/// Ce que montre l'onglet Trophées.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// Réponse de `GET /api/trophies`, relayée telle quelle ; `None` : jamais reçue.
    pub data: Option<Value>,
    /// Serveur injoignable : dernières données connues.
    pub offline: bool,
    /// Demandes du joueur pas encore reçues par le serveur.
    pub waiting: Vec<Request>,
    /// Adresse de RomM : l'image d'une capture est `<server>/api/screenshots/<id>/content`.
    pub server: String,
}

/// Dernière réponse gardée pour le mode hors ligne, avec le compte qui l'a reçue.
#[derive(Serialize, Deserialize)]
struct Copy {
    owner: Option<String>,
    data: Value,
}

/// Client du gestionnaire (même jeton que RomM), refusé hors ligne.
fn manager(state: &AppState) -> AppResult<RommClient> {
    let base = crate::manager::base_url(&state.settings()).ok_or(AppError::NotAvailable)?;
    Ok(state.online_client()?.with_base(&base))
}

/// Adresse d'une route d'un trophée. L'identifiant vient de l'interface : lettres et chiffres
/// seulement, il ne peut pas désigner une autre route.
pub fn path(prefix: &str, id: &str, action: &str) -> AppResult<String> {
    let valid = !id.is_empty() && id.len() <= 40 && id.bytes().all(|c| c.is_ascii_alphanumeric());
    valid.then(|| format!("{prefix}/{id}{action}")).ok_or(AppError::Internal)
}

pub async fn view(state: &AppState) -> AppResult<View> {
    let server = state.client()?.base().to_string();
    let owner = shots::current_owner(&state.config_dir);
    let copy = state.cache_dir.join("trophees.json");
    let received: AppResult<Value> = async { manager(state)?.get_json("api/trophies").await }.await;
    let (data, offline) = match received {
        Ok(data) => {
            let kept = std::fs::create_dir_all(&state.cache_dir).and_then(|_| crate::safe_file::write_atomic(&copy, json!(Copy { owner: owner.clone(), data: data.clone() }).to_string()));
            if let Err(e) = kept {
                tracing::warn!("trophées non gardés: {e}");
            }
            (Some(data), false)
        }
        Err(AppError::ServerUnreachable | AppError::Server) => {
            let kept: Option<Copy> = std::fs::read(&copy).ok().and_then(|t| serde_json::from_slice(&t).ok());
            (kept.filter(|c| c.owner == owner).map(|c| c.data), true)
        }
        Err(e) => return Err(e),
    };
    let waiting = read_queue(&state.config_dir)?.into_iter().filter(|r| Some(&r.owner) == owner.as_ref()).collect();
    Ok(View { data, offline, waiting, server })
}

// ---------- Demandes ----------

fn queue_file(config_dir: &Path) -> PathBuf {
    config_dir.join("demandes-trophees.json")
}

fn read_queue(config_dir: &Path) -> AppResult<Vec<Request>> {
    let file = queue_file(config_dir);
    match std::fs::read(&file) {
        // Abîmé (coupure de courant) : mis de côté, sinon plus aucune demande ni suppression ne passe.
        Ok(text) => Ok(serde_json::from_slice(&text).unwrap_or_else(|e| {
            crate::safe_file::set_aside(&file, &e.to_string());
            Vec::new()
        })),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(log_err(AppError::Disk, "lecture des demandes de trophées", e)),
    }
}

/// Change la file des demandes, un programme à la fois (plusieurs moteurs tournent sur le Deck).
fn edit_queue(config_dir: &Path, change: impl FnOnce(&mut Vec<Request>)) -> AppResult<()> {
    let failed = |e: std::io::Error| log_err(AppError::Disk, "écriture des demandes de trophées", e);
    let lock = std::fs::create_dir_all(config_dir).and_then(|_| std::fs::File::create(config_dir.join("demandes-trophees.lock"))).map_err(failed)?;
    lock.lock().map_err(failed)?;
    let mut queue = read_queue(config_dir)?;
    change(&mut queue);
    crate::safe_file::write_atomic(&queue_file(config_dir), json!(queue).to_string()).map_err(failed)
}

/// Garde une demande, à envoyer ensuite avec `send_requests`. Elle remplace celle qui attendait
/// pour les mêmes étapes.
pub fn request(state: &AppState, mut new: Request) -> AppResult<()> {
    path("", &new.trophy, "")?;
    let has_shot = |s: &Step| s.shot.is_some() || s.file.as_deref().is_some_and(|f| shots::local_file(&state.config_dir, f).is_some());
    if new.steps.is_empty() || !new.steps.iter().all(has_shot) {
        return Err(AppError::Internal);
    }
    new.key = uuid::Uuid::new_v4().to_string();
    new.owner = shots::current_owner(&state.config_dir).ok_or(AppError::AuthInvalid)?;
    new.error = None;
    edit_queue(&state.config_dir, |queue| {
        for old in queue.iter_mut().filter(|r| r.trophy == new.trophy && r.owner == new.owner) {
            old.steps.retain(|s| !new.steps.iter().any(|n| n.step == s.step));
        }
        queue.retain(|r| !r.steps.is_empty());
        queue.push(new);
    })
}

/// Oublie une demande pas encore reçue par le serveur.
pub fn forget(state: &AppState, key: &str) -> AppResult<()> {
    edit_queue(&state.config_dir, |queue| queue.retain(|r| r.key != key))
}

/// Un seul envoi à la fois.
static SENDING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Envoie les demandes en attente dont les captures sont sur RomM. Vrai si quelque chose a changé.
/// Sans demande, rien n'est demandé au serveur.
pub async fn send_requests(state: &AppState) -> bool {
    let _one = SENDING.lock().await;
    let owner = shots::current_owner(&state.config_dir);
    let queue = read_queue(&state.config_dir).unwrap_or_default();
    let mine: Vec<Request> = queue.into_iter().filter(|r| r.error.is_none() && Some(&r.owner) == owner.as_ref()).collect();
    let mut changed = false;
    for request in mine {
        if !shots::is_owner(state).await {
            return changed;
        }
        let result = match send(state, &request).await {
            Ok(false) => continue,
            Ok(true) => {
                tracing::info!("demande de trophée envoyée");
                edit_queue(&state.config_dir, |q| q.retain(|r| r.key != request.key))
            }
            // Refusée pour de bon : dite au joueur, qui choisira quoi en faire.
            Err(AppError::Refused { message }) => edit_queue(&state.config_dir, |q| {
                q.iter_mut().filter(|r| r.key == request.key).for_each(|r| r.error = Some(message.clone()));
            }),
            Err(e) => {
                tracing::info!("demande de trophée gardée ici ({})", e.code());
                continue;
            }
        };
        changed |= result.is_ok();
    }
    changed
}

/// Envoie une demande. Faux : une de ses captures n'est pas encore partie.
async fn send(state: &AppState, request: &Request) -> AppResult<bool> {
    let mut steps = Vec::new();
    for s in &request.steps {
        let shot = match (s.shot, s.file.as_deref()) {
            (Some(id), _) => id,
            (None, Some(file)) => {
                if shots::local_file(&state.config_dir, file).is_some_and(|f| f.exists()) {
                    return Ok(false);
                }
                let (rom_id, name) = file.split_once('/').unwrap_or_default();
                let sent = shots::sent_ids(state, rom_id.parse().map_err(|_| AppError::Internal)?, name).await?;
                *sent.first().ok_or(AppError::Refused { message: "La capture n'existe plus : choisissez-en une autre.".into() })?
            }
            (None, None) => return Err(AppError::Internal),
        };
        steps.push(json!({ "step": s.step, "shot": shot, "date": s.date, "comment": s.comment }));
    }
    let client = manager(state)?;
    let body = json!({ "key": request.key, "steps": steps });
    send_explained(&client, client.post(&path("api/trophies", &request.trophy, "/request")?, &body)).await?;
    Ok(true)
}

/// Refuse la suppression d'une capture qui sert à un trophée ou à une demande.
pub async fn check_unused(state: &AppState, id: Option<i64>, file: Option<&str>) -> AppResult<()> {
    let owner = shots::current_owner(&state.config_dir);
    let used = |s: &Step| (id.is_some() && s.shot == id) || (file.is_some() && s.file.as_deref() == file);
    if read_queue(&state.config_dir)?.iter().any(|r| r.error.is_none() && Some(&r.owner) == owner.as_ref() && r.steps.iter().any(used)) {
        return Err(AppError::ShotInTrophy);
    }
    let ids = match (id, file.and_then(|f| f.split_once('/'))) {
        (Some(id), _) => vec![id],
        // Capture montrée « en attente » mais partie entre-temps : elle a maintenant un identifiant.
        (None, Some((rom_id, name))) if !shots::local_file(&state.config_dir, file.unwrap_or_default()).is_some_and(|f| f.exists()) => match rom_id.parse() {
            Ok(rom_id) => shots::sent_ids(state, rom_id, name).await?,
            Err(_) => return Ok(()),
        },
        _ => return Ok(()),
    };
    let client = match manager(state) {
        // Aucun gestionnaire configuré : pas de trophées.
        Err(AppError::NotAvailable) => return Ok(()),
        client => client?,
    };
    #[derive(Deserialize)]
    struct Linked {
        linked: bool,
    }
    for id in ids {
        match send_explained(&client, client.get(&format!("api/trophies/shots/{id}"))).await {
            Ok(resp) => {
                if parse_json::<Linked>(resp).await?.linked {
                    return Err(AppError::ShotInTrophy);
                }
            }
            // Refus expliqué : gestionnaire d'avant les trophées, aucune capture n'y est liée.
            Err(AppError::Refused { .. }) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Photo et recadrage montrés dans le cadre d'un trophée obtenu.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub async fn display(state: &AppState, trophy: &str, body: &Value) -> AppResult<()> {
    let client = manager(state)?;
    send_explained(&client, client.put(&path("api/trophies", trophy, "/display")?, body)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};

    const SHOT: &str = "farfa-20261130-005320-12345678.jpg";

    /// Faux RomM et faux gestionnaire ensemble : compte 7, capture 70 ; `status` et `body` sont la
    /// réponse aux demandes de validation. Note les demandes reçues.
    fn fake_servers(status: &'static str, body: &'static str) -> (String, Arc<Mutex<Vec<Value>>>) {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let requests: Arc<Mutex<Vec<Value>>> = Default::default();
        let seen = requests.clone();
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = stream.unwrap();
                let (mut text, mut buf) = (String::new(), [0u8; 4096]);
                let content = loop {
                    let n = stream.read(&mut buf).unwrap();
                    text.push_str(&String::from_utf8_lossy(&buf[..n]));
                    let Some((head, content)) = text.split_once("\r\n\r\n") else { continue };
                    let len = head.to_lowercase().split("content-length: ").nth(1).and_then(|t| t.lines().next()?.parse().ok()).unwrap_or(0usize);
                    if content.len() >= len {
                        break content.to_string();
                    }
                };
                let romm = json!({ "id": 7, "username": "ami", "all_user_screenshots": [{ "id": 70, "user_id": 7, "file_name": SHOT, "created_at": "" }] }).to_string();
                let (status, body) = if text.starts_with("POST") {
                    seen.lock().unwrap().push(serde_json::from_str(&content).unwrap());
                    (status, body.to_string())
                } else if text.contains("/trophies/shots/70") || text.contains("/trophies/shots/71") {
                    ("200 OK", r#"{"linked":true}"#.to_string())
                } else if text.contains("/trophies/shots/72") {
                    ("404 Not Found", r#"{"detail":"Not Found"}"#.to_string())
                } else {
                    ("200 OK", romm)
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            }
        });
        (base, requests)
    }

    fn state_for(base: &str) -> (AppState, PathBuf) {
        let dir = std::env::temp_dir().join(format!("farfa-trophees-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), json!({ "server_url": base, "manager_url": base }).to_string()).unwrap();
        let state = AppState::new(dir.clone(), dir.join("log"), dir.join("cache"), dir.join("jeux"));
        state.set_client(Some(RommClient::new(base, Some("rmm_x".into())).unwrap()));
        shots::set_owner(&dir, base, 7);
        (state, dir)
    }

    fn asking(step: &str) -> Request {
        serde_json::from_value(json!({ "trophy": "abc", "steps": [{ "step": step, "file": format!("42/{SHOT}"), "date": 5 }] })).unwrap()
    }

    // La demande attend sa capture, part une seule fois avec l'identifiant RomM, et n'est jamais
    // envoyée au nom d'un autre joueur.
    #[tokio::test]
    async fn request_waits_for_its_shot_and_its_player() {
        let (base, received) = fake_servers("200 OK", "{}");
        let (state, dir) = state_for(&base);
        let shot = shots::root(&dir).join("42").join(SHOT);
        std::fs::create_dir_all(shot.parent().unwrap()).unwrap();
        std::fs::write(&shot, b"jpeg").unwrap();
        request(&state, asking("s1")).unwrap();
        request(&state, asking("s1")).unwrap();
        assert!(!send_requests(&state).await, "capture pas encore envoyée");
        assert!(matches!(check_unused(&state, None, Some(&format!("42/{SHOT}"))).await, Err(AppError::ShotInTrophy)));
        std::fs::remove_file(&shot).unwrap();

        shots::set_owner(&dir, &base, 8);
        assert!(!send_requests(&state).await && received.lock().unwrap().is_empty(), "autre joueur");
        shots::set_owner(&dir, &base, 7);
        assert!(send_requests(&state).await);
        assert!(!send_requests(&state).await);
        let received = received.lock().unwrap().clone();
        assert_eq!((received.len(), &received[0]["steps"][0]["shot"]), (1, &json!(70)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    // Serveur en panne : gardée avec la même clé. Refus expliqué : gardée avec son message, plus envoyée.
    #[tokio::test]
    async fn outage_and_refusal() {
        for (status, body, error) in [("503 Service Unavailable", "", None), ("409 Conflict", r#"{"detail":"Ce trophée est archivé."}"#, Some("Ce trophée est archivé."))] {
            let (base, received) = fake_servers(status, body);
            let (state, dir) = state_for(&base);
            request(&state, asking("s1")).unwrap();
            send_requests(&state).await;
            send_requests(&state).await;
            let queue = read_queue(&dir).unwrap();
            assert_eq!((queue.len(), queue[0].error.as_deref()), (1, error));
            let keys: Vec<Value> = received.lock().unwrap().iter().map(|r| r["key"].clone()).collect();
            assert_eq!(keys, vec![json!(queue[0].key); if error.is_none() { 2 } else { 1 }]);
            forget(&state, &queue[0].key).unwrap();
            assert!(read_queue(&dir).unwrap().is_empty());
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[tokio::test]
    async fn shot_of_a_trophy_is_kept() {
        let (base, _) = fake_servers("200 OK", "{}");
        let (state, dir) = state_for(&base);
        assert!(matches!(check_unused(&state, Some(71), None).await, Err(AppError::ShotInTrophy)));
        assert!(check_unused(&state, Some(72), None).await.is_ok(), "gestionnaire d'avant les trophées");
        let gone = format!("42/{SHOT}");
        assert!(matches!(check_unused(&state, None, Some(&gone)).await, Err(AppError::ShotInTrophy)), "partie entre-temps");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn broken_queue_is_set_aside() {
        let dir = std::env::temp_dir().join(format!("farfa-trophees-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(queue_file(&dir), "[{\"tro").unwrap();
        assert!(read_queue(&dir).unwrap().is_empty());
        edit_queue(&dir, |q| q.push(asking("s1"))).unwrap();
        assert_eq!(read_queue(&dir).unwrap().len(), 1);
        assert!(std::fs::read_dir(&dir).unwrap().flatten().any(|f| f.file_name().to_string_lossy().contains("illisible")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn trophy_ids_cannot_leave_their_route() {
        assert_eq!(path("api/trophies", "a1b2", "/request").unwrap(), "api/trophies/a1b2/request");
        for bad in ["", "../fiches", "a/b", "a?b", "é"] {
            assert!(path("api/trophies", bad, "").is_err(), "{bad}");
        }
    }
}
