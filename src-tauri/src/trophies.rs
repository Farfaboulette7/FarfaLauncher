//! Trophées : les défis des administrateurs et des joueurs, gardés par FarfaRomManager (`/api/trophies`, son
//! `docs/architecture.md` §6.10). Rien à voir avec RetroAchievements (`achievements.rs`).
//! Partagé avec le moteur du Steam Deck.
//!
//! Les images sont des captures de RomM (`shots.rs`) : un trophée ne connaît que leur identifiant.
//!
//! Une demande de validation passe toujours par le fichier `<config>/demandes-trophees.json`, puis
//! part dès que possible : serveur éteint ou capture pas encore envoyée, elle attend. Sa clé
//! (`key`) la suit : le gestionnaire ignore une demande déjà reçue, donc pas de doublon. Un trophée
//! proposé, ou la modification d'un des siens, suit le même chemin (`propositions-trophees.json`).

use std::path::Path;

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{log_err, AppError, AppResult};
use crate::manager::send_explained;
use crate::romm::client::{parse_json, RommClient};
use crate::shots;
use crate::state::AppState;
use crate::videos::{self, send_video, Video};

/// Étape demandée, avec sa capture : déjà sur RomM (`shot`) ou en attente ici (`file`, « jeu/nom »).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub step: String,
    #[serde(default)]
    pub shot: Option<i64>,
    #[serde(default)]
    pub file: Option<String>,
    /// Fichier vidéo de ce PC, en plus de la capture (`videos.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<String>,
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

/// Trophée proposé, ou modification d'un trophée du joueur (`trophy`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    /// Gardé quand le joueur corrige sa proposition ; vide : nouvelle, donné par `propose`.
    #[serde(default)]
    pub id: String,
    /// Change à chaque envoi ; donnée par `propose`.
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub trophy: Option<String>,
    /// Empreinte de la version modifiée (`print` du trophée) : changé entre-temps, le serveur refuse.
    #[serde(default)]
    pub seen: Option<String>,
    pub rom: i64,
    pub game: String,
    pub title: String,
    pub description: String,
    pub steps: Vec<Value>,
    /// Difficulté, de C à S. Absente (NieRDeck) : jamais envoyée, le serveur garde la sienne.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Élément d'une file gardée ici jusqu'à sa réception par le serveur.
pub trait Queued: Serialize + DeserializeOwned {
    const FILE: &'static str;
    fn key(&self) -> &str;
    fn owner(&self) -> &str;
    fn error(&mut self) -> &mut Option<String>;
    /// L'envoie au serveur. Faux : pas encore prêt (une capture n'est pas partie).
    fn send(&self, state: &AppState) -> impl std::future::Future<Output = AppResult<bool>> + Send;
}

macro_rules! queued {
    ($t:ty, $file:literal, $send:ident) => {
        impl Queued for $t {
            const FILE: &'static str = $file;
            fn key(&self) -> &str {
                &self.key
            }
            fn owner(&self) -> &str {
                &self.owner
            }
            fn error(&mut self) -> &mut Option<String> {
                &mut self.error
            }
            fn send(&self, state: &AppState) -> impl std::future::Future<Output = AppResult<bool>> + Send {
                $send(state, self)
            }
        }
    };
}
queued!(Request, "demandes-trophees.json", send_request);
queued!(Proposal, "propositions-trophees.json", send_proposal);
queued!(Video, "videos-trophees.json", send_video);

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
    /// Ses propositions pas encore reçues.
    pub waiting_proposals: Vec<Proposal>,
    /// Ses vidéos pas encore sur YouTube.
    pub videos: Vec<Video>,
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
pub fn manager(state: &AppState) -> AppResult<RommClient> {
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
    let (waiting, waiting_proposals, videos) = (mine(state, &owner)?, mine(state, &owner)?, mine(state, &owner)?);
    Ok(View { data, offline, waiting, waiting_proposals, videos, server })
}

/// Vidéos du joueur en cours d'envoi, sans rien demander au serveur (avancement).
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn my_videos(state: &AppState) -> AppResult<Vec<Video>> {
    mine(state, &shots::current_owner(&state.config_dir))
}

// ---------- Demandes ----------

fn read_queue<T: Queued>(config_dir: &Path) -> AppResult<Vec<T>> {
    let file = config_dir.join(T::FILE);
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

/// Ce que le joueur connecté a en attente ici.
fn mine<T: Queued>(state: &AppState, owner: &Option<String>) -> AppResult<Vec<T>> {
    Ok(read_queue::<T>(&state.config_dir)?.into_iter().filter(|x| Some(x.owner()) == owner.as_deref()).collect())
}

/// Change une file, un programme à la fois (plusieurs moteurs tournent sur le Deck).
pub fn edit_queue<T: Queued>(config_dir: &Path, change: impl FnOnce(&mut Vec<T>)) -> AppResult<()> {
    let failed = |e: std::io::Error| log_err(AppError::Disk, "écriture des demandes de trophées", e);
    let lock = std::fs::create_dir_all(config_dir).and_then(|_| std::fs::File::create(config_dir.join("demandes-trophees.lock"))).map_err(failed)?;
    lock.lock().map_err(failed)?;
    let mut queue = read_queue(config_dir)?;
    change(&mut queue);
    crate::safe_file::write_atomic(&config_dir.join(T::FILE), json!(queue).to_string()).map_err(failed)
}

/// Garde une demande, à envoyer ensuite avec `send_requests`. Elle remplace celle qui attendait
/// pour les mêmes étapes.
pub fn request(state: &AppState, mut new: Request) -> AppResult<()> {
    path("", &new.trophy, "")?;
    let has_shot = |s: &Step| s.shot.is_some() || s.file.as_deref().is_some_and(|f| shots::local_file(&state.config_dir, f).is_some());
    if new.steps.is_empty() || !new.steps.iter().all(has_shot) {
        return Err(AppError::Internal);
    }
    if !new.steps.iter().filter_map(|s| s.video.as_deref()).all(videos::is_video) {
        return Err(AppError::Refused { message: "Cette vidéo ne peut pas être lue : choisissez un autre fichier.".into() });
    }
    new.key = uuid::Uuid::new_v4().to_string();
    new.owner = shots::current_owner(&state.config_dir).ok_or(AppError::AuthInvalid)?;
    new.error = None;
    edit_queue(&state.config_dir, |queue: &mut Vec<Request>| {
        for old in queue.iter_mut().filter(|r| r.trophy == new.trophy && r.owner == new.owner) {
            old.steps.retain(|s| !new.steps.iter().any(|n| n.step == s.step));
        }
        queue.retain(|r| !r.steps.is_empty());
        queue.push(new);
    })
}

/// Captures de ce PC demandées pour un trophée (« jeu/nom ») : les seules envoyées sans autre demande.
pub fn wanted_shots(state: &AppState) -> Vec<String> {
    let waiting = mine::<Request>(state, &shots::current_owner(&state.config_dir)).unwrap_or_default();
    waiting.into_iter().filter(|r| r.error.is_none()).flat_map(|r| r.steps).filter(|s| s.shot.is_none()).filter_map(|s| s.file).collect()
}

/// Oublie une demande pas encore reçue par le serveur.
pub fn forget(state: &AppState, key: &str) -> AppResult<()> {
    edit_queue(&state.config_dir, |queue: &mut Vec<Request>| queue.retain(|r| r.key != key))
}

/// Garde une proposition, à envoyer ensuite avec `send_requests`. Elle remplace celle de même `id`.
pub fn propose(state: &AppState, mut new: Proposal) -> AppResult<String> {
    if new.id.is_empty() {
        new.id = uuid::Uuid::new_v4().simple().to_string();
    }
    path("", &new.id, "")?;
    new.key = uuid::Uuid::new_v4().to_string();
    new.owner = shots::current_owner(&state.config_dir).ok_or(AppError::AuthInvalid)?;
    new.error = None;
    let id = new.id.clone();
    edit_queue(&state.config_dir, |queue: &mut Vec<Proposal>| {
        // Une seule modification en attente par trophée.
        queue.retain(|p| p.id != new.id && !(p.owner == new.owner && new.trophy.is_some() && p.trophy == new.trophy));
        queue.push(new);
    })?;
    Ok(id)
}

/// Retire une proposition : d'ici et, si le serveur l'a reçue (`sent`), du serveur d'abord.
pub async fn withdraw(state: &AppState, id: &str, sent: bool) -> AppResult<()> {
    if sent {
        let client = manager(state)?;
        send_explained(&client, client.delete(&path("api/trophy-proposals", id, "")?, &json!({}))).await?;
    }
    edit_queue(&state.config_dir, |queue: &mut Vec<Proposal>| queue.retain(|p| p.id != id))
}

/// Action sur un trophée (`/archive`, `/decision`) : route de l'administrateur, ou de l'auteur.
pub async fn act(state: &AppState, admin: bool, id: &str, action: &str, body: &Value) -> AppResult<()> {
    let client = manager(state)?;
    let route = path(if admin { "api/admin/trophies" } else { "api/trophies" }, id, action)?;
    send_explained(&client, client.post(&route, body)).await?;
    Ok(())
}

/// Crée un trophée, publié aussitôt (administrateur).
pub async fn create(state: &AppState, body: &Value) -> AppResult<()> {
    let client = manager(state)?;
    send_explained(&client, client.post("api/admin/trophies", body)).await?;
    Ok(())
}

/// Un seul envoi à la fois.
static SENDING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Envoie les propositions et les demandes en attente dont les captures sont sur RomM. Vrai si
/// quelque chose a changé. Sans rien en attente, rien n'est demandé au serveur.
pub async fn send_requests(state: &AppState) -> bool {
    let _one = SENDING.lock().await;
    let proposals = send_all::<Proposal>(state).await;
    send_all::<Request>(state).await | proposals
}

/// Envoie une file ; ce qui est reçu en sort.
pub async fn send_all<T: Queued + Send + Sync>(state: &AppState) -> bool {
    let owner = shots::current_owner(&state.config_dir);
    let mut changed = false;
    for mut item in mine::<T>(state, &owner).unwrap_or_default() {
        if item.error().is_some() {
            continue;
        }
        if !shots::is_owner(state).await {
            return changed;
        }
        let key = item.key().to_string();
        let result = match item.send(state).await {
            Ok(false) => continue,
            Ok(true) => {
                tracing::info!("trophées : demande envoyée");
                edit_queue(&state.config_dir, |q: &mut Vec<T>| q.retain(|x| x.key() != key))
            }
            // Refusée pour de bon : dite au joueur, qui choisira quoi en faire.
            Err(AppError::Refused { message }) => edit_queue(&state.config_dir, |q: &mut Vec<T>| {
                q.iter_mut().filter(|x| x.key() == key).for_each(|x| *x.error() = Some(message.clone()));
            }),
            Err(e) => {
                tracing::info!("trophées : demande gardée ici ({})", e.code());
                continue;
            }
        };
        changed |= result.is_ok();
    }
    changed
}

async fn send_proposal(state: &AppState, proposal: &Proposal) -> AppResult<bool> {
    let client = manager(state)?;
    send_explained(&client, client.put(&path("api/trophy-proposals", &proposal.id, "")?, &json!(proposal))).await?;
    Ok(true)
}

/// Envoie une demande. Faux : une de ses captures n'est pas encore partie.
async fn send_request(state: &AppState, request: &Request) -> AppResult<bool> {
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
        steps.push(json!({ "step": s.step, "shot": shot, "date": s.date, "comment": s.comment, "video": s.video.is_some() }));
    }
    let client = manager(state)?;
    let body = json!({ "key": request.key, "steps": steps });
    send_explained(&client, client.post(&path("api/trophies", &request.trophy, "/request")?, &body)).await?;
    videos::queue(state, request)?;
    Ok(true)
}

/// Refuse la suppression d'une capture qui sert à un trophée ou à une demande.
pub async fn check_unused(state: &AppState, id: Option<i64>, file: Option<&str>) -> AppResult<()> {
    let owner = shots::current_owner(&state.config_dir);
    let used = |s: &Step| (id.is_some() && s.shot == id) || (file.is_some() && s.file.as_deref() == file);
    if read_queue::<Request>(&state.config_dir)?.iter().any(|r| r.error.is_none() && Some(&r.owner) == owner.as_ref() && r.steps.iter().any(used)) {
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
                let (status, body) = if text.starts_with("POST") || text.starts_with("PUT") {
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

    fn state_for(base: &str) -> (AppState, std::path::PathBuf) {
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
        // Seule la capture demandée part, et pas sous un autre compte.
        assert_eq!(wanted_shots(&state), [format!("42/{SHOT}")]);
        shots::send_pending(&state, std::time::Duration::MAX, &["42/autre.jpg".into()]).await.unwrap();
        assert!(shot.exists() && received.lock().unwrap().is_empty(), "les autres captures restent ici");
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
            let queue = read_queue::<Request>(&dir).unwrap();
            assert_eq!((queue.len(), queue[0].error.as_deref()), (1, error));
            let keys: Vec<Value> = received.lock().unwrap().iter().map(|r| r["key"].clone()).collect();
            assert_eq!(keys, vec![json!(queue[0].key); if error.is_none() { 2 } else { 1 }]);
            forget(&state, &queue[0].key).unwrap();
            assert!(read_queue::<Request>(&dir).unwrap().is_empty());
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    // Serveur éteint : la proposition attend avec la même clé. Corrigée, elle garde son identifiant et
    // change de clé ; refusée, elle dit pourquoi ; jamais envoyée au nom d'un autre joueur.
    #[tokio::test]
    async fn proposals_wait_for_the_server() {
        let proposal = |id: &str, title: &str| -> Proposal { serde_json::from_value(json!({ "id": id, "rom": 7, "game": "BO3", "title": title, "description": "", "steps": [{ "text": "" }] })).unwrap() };
        let (base, received) = fake_servers("503 Service Unavailable", "");
        let (state, dir) = state_for(&base);
        propose(&state, proposal("", "Un")).unwrap();
        assert!(!send_requests(&state).await && !send_requests(&state).await);
        let first = read_queue::<Proposal>(&dir).unwrap().remove(0);
        assert_eq!((first.id.len(), received.lock().unwrap().iter().filter(|r| r["key"] == json!(first.key)).count()), (32, 2));
        propose(&state, proposal(&first.id, "Deux")).unwrap();
        let queue = read_queue::<Proposal>(&dir).unwrap();
        assert!(queue.len() == 1 && queue[0].title == "Deux" && queue[0].key != first.key);
        withdraw(&state, &first.id, false).await.unwrap();
        assert!(read_queue::<Proposal>(&dir).unwrap().is_empty());
        std::fs::remove_dir_all(dir).unwrap();

        let (base, received) = fake_servers("409 Conflict", r#"{"detail":"Déjà 5 propositions."}"#);
        let (state, dir) = state_for(&base);
        propose(&state, proposal("", "Un")).unwrap();
        shots::set_owner(&dir, &base, 8);
        assert!(!send_requests(&state).await && received.lock().unwrap().is_empty(), "autre joueur");
        shots::set_owner(&dir, &base, 7);
        assert!(send_requests(&state).await && !send_requests(&state).await);
        assert_eq!(read_queue::<Proposal>(&dir).unwrap()[0].error.as_deref(), Some("Déjà 5 propositions."));
        // Rang choisi : envoyé ; pas choisi : le serveur ne doit rien recevoir (il garderait « sans rang »).
        propose(&state, Proposal { rank: Some("S".into()), ..proposal("", "Deux") }).unwrap();
        assert!(send_requests(&state).await);
        let sent = received.lock().unwrap().clone();
        assert!(sent[0].get("rank").is_none() && sent[1]["rank"] == json!("S"));
        std::fs::remove_dir_all(dir).unwrap();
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
        std::fs::write(dir.join(Request::FILE), "[{\"tro").unwrap();
        assert!(read_queue::<Request>(&dir).unwrap().is_empty());
        edit_queue(&dir, |q: &mut Vec<Request>| q.push(asking("s1"))).unwrap();
        assert_eq!(read_queue::<Request>(&dir).unwrap().len(), 1);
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
