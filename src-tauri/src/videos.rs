//! Vidéos des trophées : envoyées par ce PC à la chaîne YouTube du groupe, sans passer par le NAS.
//! Partagé avec le moteur du Steam Deck. Côté serveur : `youtube.py` de FarfaRomManager.
//!
//! Le gestionnaire ouvre l'envoi et rend une adresse qui ne sert qu'à une vidéo : aucune clé YouTube
//! n'arrive ici, et le jeton RomM ne part jamais chez YouTube. L'envoi se fait par morceaux ; coupé
//! (réseau, launcher fermé, partie lancée), il reprend où YouTube s'est arrêté. Le fichier du joueur
//! n'est que lu.

use std::io::SeekFrom;
use std::path::Path;
use std::time::Duration;

use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::error::{log_err, AppError, AppResult, LockOrRecover};
use crate::manager::send_explained;
use crate::romm::client::parse_json;
use crate::state::AppState;
use crate::trophies::{edit_queue, manager, path, send_all, Request};

/// YouTube demande des multiples de 256 Ko.
const CHUNK: u64 = 8 * 1024 * 1024;
/// Pour un morceau : une connexion de 0,2 Mbit/s suffit.
const CHUNK_TIMEOUT: Duration = Duration::from_secs(360);
const YOUTUBE: &str = "https://www.googleapis.com/upload/youtube/";
const EXTENSIONS: [&str; 8] = ["mp4", "mkv", "webm", "mov", "m4v", "avi", "wmv", "flv"];

/// Vidéo à envoyer : sa demande de trophée est déjà reçue par le serveur.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Video {
    pub key: String,
    /// Clé de la demande (`Request::key`).
    pub request: String,
    pub owner: String,
    pub trophy: String,
    pub step: String,
    pub path: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub sent: u64,
    /// Adresse de l'envoi ouvert.
    #[serde(default)]
    pub url: Option<String>,
    /// Arrivée sur YouTube : reste à la lier au trophée.
    #[serde(default)]
    pub video: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Fichier que le joueur peut proposer.
pub fn is_video(file: &str) -> bool {
    let path = Path::new(file);
    let known = path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.contains(&e.to_lowercase().as_str()));
    known && path.is_absolute() && path.is_file()
}

/// Demande reçue par le serveur : ses vidéos peuvent partir. Elles remplacent celles des mêmes étapes.
pub fn queue(state: &AppState, request: &Request) -> AppResult<()> {
    edit_queue(&state.config_dir, |queue: &mut Vec<Video>| {
        queue.retain(|v| v.owner != request.owner || v.trophy != request.trophy || !request.steps.iter().any(|s| s.step == v.step));
        queue.extend(request.steps.iter().filter_map(|s| {
            Some(Video {
                key: uuid::Uuid::new_v4().to_string(),
                request: request.key.clone(),
                owner: request.owner.clone(),
                trophy: request.trophy.clone(),
                step: s.step.clone(),
                path: s.video.clone()?,
                size: 0,
                sent: 0,
                url: None,
                video: None,
                error: None,
            })
        }));
    })
}

/// Un seul envoi à la fois.
static SENDING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Envoie les vidéos en attente ; peut durer des heures. Vrai si quelque chose a changé.
pub async fn send(state: &AppState) -> bool {
    let Ok(_one) = SENDING.try_lock() else { return false };
    send_all::<Video>(state).await
}

/// Réessaie une vidéo arrêtée par une erreur.
pub fn retry(state: &AppState, key: &str) -> AppResult<()> {
    record(state, key, |v| v.error = None).map(|_| ())
}

/// Abandonne une vidéo : la demande continue avec sa photo.
pub async fn forget(state: &AppState, key: &str) -> AppResult<()> {
    let mut found = None;
    edit_queue(&state.config_dir, |q: &mut Vec<Video>| found = q.iter().find(|v| v.key == key).cloned())?;
    let Some(video) = found else { return Ok(()) };
    match attach(state, &video, None).await {
        Ok(()) | Err(AppError::Refused { .. }) => {}
        Err(e) => return Err(e),
    }
    edit_queue(&state.config_dir, |q: &mut Vec<Video>| q.retain(|v| v.key != key))
}

/// Change une vidéo de la file. Faux : elle n'y est plus (abandonnée, remplacée).
fn record(state: &AppState, key: &str, change: impl FnOnce(&mut Video)) -> AppResult<bool> {
    let mut there = false;
    edit_queue(&state.config_dir, |q: &mut Vec<Video>| {
        if let Some(v) = q.iter_mut().find(|v| v.key == key) {
            change(v);
            there = true;
        }
    })?;
    Ok(there)
}

/// Envoie une vidéo puis la lie au trophée. Faux : arrêtée en route, à reprendre plus tard.
pub async fn send_video(state: &AppState, video: &Video) -> AppResult<bool> {
    let id = match &video.video {
        Some(id) => id.clone(),
        None => match upload(state, video).await {
            Ok(Some(id)) => id,
            Ok(None) => return Ok(false),
            Err(e) => {
                // Refusée par YouTube : « Réessayer » ouvre un nouvel envoi. Fichier absent (disque
                // débranché) : l'envoi reprendra où il en était.
                if matches!(e, AppError::Refused { .. }) && is_video(&video.path) {
                    record(state, &video.key, |v| (v.url, v.sent) = (None, 0))?;
                }
                return Err(e);
            }
        },
    };
    // Même abandonnée pendant le dernier morceau : le gestionnaire la retire alors de la chaîne.
    attach(state, video, Some(&id)).await?;
    Ok(true)
}

/// `id` : vidéo arrivée sur YouTube ; `None` : abandonnée.
async fn attach(state: &AppState, video: &Video, id: Option<&str>) -> AppResult<()> {
    let client = manager(state)?;
    let body = json!({ "key": video.request, "step": video.step, "video": id });
    send_explained(&client, client.put(&path("api/trophies", &video.trophy, "/video")?, &body)).await?;
    Ok(())
}

/// Nouvelle adresse d'envoi.
async fn open(state: &AppState, video: &Video, size: u64) -> AppResult<String> {
    #[derive(Deserialize)]
    struct Opened {
        url: String,
    }
    let client = manager(state)?;
    let body = json!({ "key": video.request, "step": video.step, "size": size });
    let opened: Opened = parse_json(send_explained(&client, client.post(&path("api/trophies", &video.trophy, "/video")?, &body)).await?).await?;
    // Version de test : faux YouTube sur ce PC.
    if !opened.url.starts_with(YOUTUBE) && !cfg!(debug_assertions) {
        return Err(log_err(AppError::Server, "envoi d'une vidéo", "adresse inattendue"));
    }
    Ok(opened.url)
}

/// Ce que YouTube a reçu.
#[derive(Debug, PartialEq)]
enum Received {
    All(String),
    /// Octets reçus.
    Part(u64),
    /// Adresse expirée : tout est à renvoyer.
    Expired,
}

/// Envoie un morceau commençant à `start`, ou, vide, demande où en est l'envoi.
async fn put(http: &reqwest::Client, url: &str, size: u64, start: u64, chunk: Vec<u8>) -> AppResult<Received> {
    let range = match chunk.len() as u64 {
        0 => format!("bytes */{size}"),
        n => format!("bytes {start}-{}/{size}", start + n - 1),
    };
    let failed = |e: reqwest::Error| log_err(AppError::ServerUnreachable, "envoi d'une vidéo", e.without_url());
    let resp = http.put(url).header(CONTENT_RANGE, range).header(CONTENT_LENGTH, chunk.len()).body(chunk).send().await.map_err(failed)?;
    match resp.status().as_u16() {
        200 | 201 => {
            let done: Value = resp.json().await.map_err(failed)?;
            Ok(Received::All(done["id"].as_str().ok_or(AppError::Server)?.to_string()))
        }
        308 => {
            let last = resp.headers().get(RANGE).and_then(|r| r.to_str().ok()?.rsplit('-').next()?.parse::<u64>().ok());
            Ok(Received::Part(last.map_or(0, |n| n + 1)))
        }
        404 | 410 => Ok(Received::Expired),
        429 | 500..=599 => Err(AppError::Server),
        code => Err(AppError::Refused { message: format!("YouTube a refusé la vidéo (erreur {code}).") }),
    }
}

/// Envoie le fichier ; rend l'identifiant YouTube. `None` : à reprendre plus tard.
async fn upload(state: &AppState, video: &Video) -> AppResult<Option<String>> {
    let gone = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => AppError::Refused { message: format!("Le fichier n'est plus à sa place : {}", video.path) },
        _ => log_err(AppError::Disk, "lecture d'une vidéo", e),
    };
    // Une partie en ligne souffrirait de l'envoi : il reprend après.
    let paused = || !state.running.lock_or_recover().is_empty();
    if paused() {
        return Ok(None);
    }
    let mut file = tokio::fs::File::open(&video.path).await.map_err(gone)?;
    let size = file.metadata().await.map_err(gone)?.len();
    // Sans le client de RomM : son jeton ne doit pas partir chez YouTube.
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(CHUNK_TIMEOUT)
        .build()
        .map_err(|e| log_err(AppError::Internal, "envoi d'une vidéo", e))?;

    let (url, mut received) = match &video.url {
        // Fichier changé entre-temps : on repart de zéro.
        Some(url) if video.size == size => (url.clone(), put(&http, url, size, 0, Vec::new()).await?),
        _ => {
            let url = open(state, video, size).await?;
            record(state, &video.key, |v| (v.url, v.size, v.sent) = (Some(url.clone()), size, 0))?;
            (url, Received::Part(0))
        }
    };
    loop {
        let start = match received {
            Received::All(id) => {
                record(state, &video.key, |v| (v.video, v.sent) = (Some(id.clone()), size))?;
                return Ok(Some(id));
            }
            Received::Expired => {
                record(state, &video.key, |v| (v.url, v.sent) = (None, 0))?;
                return Ok(None);
            }
            Received::Part(n) => n,
        };
        // Abandonnée, remplacée, autre joueur connecté, ou partie lancée.
        if !record(state, &video.key, |v| v.sent = start)? || crate::shots::current_owner(&state.config_dir).as_ref() != Some(&video.owner) || paused() {
            return Ok(None);
        }
        let mut chunk = Vec::new();
        file.seek(SeekFrom::Start(start)).await.map_err(gone)?;
        (&mut file).take(CHUNK.min(size.saturating_sub(start))).read_to_end(&mut chunk).await.map_err(gone)?;
        // Fichier raccourci pendant l'envoi, ou tout reçu sans réponse finale.
        if chunk.is_empty() {
            return Ok(None);
        }
        received = put(&http, &url, size, start, chunk).await?;
        if received == Received::Part(start) {
            return Err(AppError::Server);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trophies::{my_videos, send_requests};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::{Arc, Mutex};

    /// Un test à la fois : `SENDING` est commun, `send` ne fait rien pendant l'envoi de l'autre.
    static ALONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// Ce que les faux serveurs ont vu.
    #[derive(Default)]
    struct Seen {
        opened: u32,
        /// Octets reçus par YouTube.
        data: Vec<u8>,
        attached: Vec<Value>,
        /// Coupe après ce nombre d'octets, une fois.
        cut: Option<usize>,
        /// Le jeton RomM est arrivé chez YouTube.
        leak: bool,
        expired: bool,
    }

    /// Faux RomM, gestionnaire et YouTube ensemble (compte 7, capture 70).
    fn fake_servers() -> (String, Arc<Mutex<Seen>>) {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let seen: Arc<Mutex<Seen>> = Default::default();
        let (base2, seen2) = (base.clone(), seen.clone());
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut head, mut line) = (String::new(), String::new());
                while reader.read_line(&mut line).unwrap() > 2 {
                    head.push_str(&line.to_lowercase());
                    line.clear();
                }
                let header = |name: &str| head.lines().find_map(|l| l.strip_prefix(&format!("{name}: ")).map(str::to_string));
                let mut content = vec![0; header("content-length").map_or(0, |n| n.parse().unwrap())];
                reader.read_exact(&mut content).unwrap();
                let mut seen = seen2.lock().unwrap();
                let mut answer = |status: &str, extra: String, body: String| {
                    let _ = write!(stream, "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\n\r\n{body}", body.len());
                };
                if head.starts_with("put /youtube") {
                    seen.leak |= head.contains("authorization");
                    if std::mem::take(&mut seen.expired) {
                        answer("404 Not Found", String::new(), String::new());
                        continue;
                    }
                    let range = header("content-range").unwrap();
                    let total: usize = range.rsplit('/').next().unwrap().parse().unwrap();
                    if let Some(start) = range.strip_prefix("bytes ").and_then(|r| r.split('-').next()?.parse::<usize>().ok()) {
                        assert_eq!(start, seen.data.len(), "reprend où YouTube s'est arrêté");
                        // Coupure : une partie du morceau est arrivée, sans réponse.
                        if let Some(n) = seen.cut.take() {
                            seen.data.extend(&content[..n]);
                            continue;
                        }
                        seen.data.extend(&content);
                    }
                    match seen.data.len() {
                        n if n == total => answer("200 OK", String::new(), r#"{"id":"abcdefghijk"}"#.into()),
                        0 => answer("308 Resume Incomplete", String::new(), String::new()),
                        n => answer("308 Resume Incomplete", format!("Range: bytes=0-{}\r\n", n - 1), String::new()),
                    }
                } else if head.starts_with("post") && head.contains("/video ") {
                    seen.opened += 1;
                    seen.data.clear();
                    answer("200 OK", String::new(), json!({ "url": format!("{base2}/youtube?upload_id=1") }).to_string());
                } else if head.starts_with("put") {
                    seen.attached.push(serde_json::from_slice(&content).unwrap());
                    answer("200 OK", String::new(), r#"{"attached":true}"#.into());
                } else {
                    answer("200 OK", String::new(), json!({ "id": 7, "username": "ami" }).to_string());
                }
            }
        });
        (base, seen)
    }

    /// Une demande déjà reçue par le serveur, avec une vidéo de `len` octets.
    async fn asked(len: usize) -> (AppState, std::path::PathBuf, Arc<Mutex<Seen>>, Vec<u8>) {
        let (base, seen) = fake_servers();
        let dir = std::env::temp_dir().join(format!("farfa-videos-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), json!({ "server_url": base, "manager_url": base }).to_string()).unwrap();
        let state = AppState::new(dir.clone(), dir.join("log"), dir.join("cache"), dir.join("jeux"));
        state.set_client(Some(crate::romm::client::RommClient::new(&base, Some("rmm_x".into())).unwrap()));
        crate::shots::set_owner(&dir, &base, 7);
        let bytes: Vec<u8> = (0..len).map(|i| (i / 1000) as u8).collect();
        std::fs::write(dir.join("souvenir.MP4"), &bytes).unwrap();
        let request = |file: &str| serde_json::from_value(json!({ "trophy": "abc", "steps": [{ "step": "s1", "shot": 70, "date": 5, "video": dir.join(file) }] })).unwrap();
        std::fs::write(dir.join("secret.txt"), "x").unwrap();
        for bad in ["secret.txt", "absente.mp4"] {
            assert!(matches!(crate::trophies::request(&state, request(bad)), Err(AppError::Refused { .. })), "{bad}");
        }
        crate::trophies::request(&state, request("souvenir.MP4")).unwrap();
        assert!(my_videos(&state).unwrap().is_empty(), "pas avant que la demande soit reçue");
        assert!(send_requests(&state).await);
        (state, dir, seen, bytes)
    }

    // Coupée au milieu d'un morceau, la vidéo reprend au bon octet, arrive entière, puis est liée.
    #[tokio::test]
    async fn resumes_after_a_cut() {
        let _alone = ALONE.lock().await;
        let (state, dir, seen, bytes) = asked(CHUNK as usize * 2 + 12345).await;
        seen.lock().unwrap().cut = Some(700_000);
        assert!(!send(&state).await, "coupée");
        assert!(send(&state).await);
        let s = seen.lock().unwrap();
        assert!(s.data == bytes && s.opened == 1 && !s.leak);
        assert_eq!((s.attached.len(), &s.attached[0]["video"], &s.attached[0]["step"]), (1, &json!("abcdefghijk"), &json!("s1")));
        assert!(my_videos(&state).unwrap().is_empty() && dir.join("souvenir.MP4").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    // Adresse expirée : nouvel envoi. Partie lancée : rien ne part. Fichier absent : dit au joueur,
    // et « Réessayer » reprend. Abandonnée : le serveur le sait, la demande reste.
    #[tokio::test]
    async fn expired_paused_missing_and_dropped() {
        let _alone = ALONE.lock().await;
        let (state, dir, seen, bytes) = asked(300_000).await;
        state.running.lock_or_recover().insert(1);
        assert!(!send(&state).await && seen.lock().unwrap().opened == 0);
        state.running.lock_or_recover().clear();
        let file = dir.join("souvenir.MP4");
        std::fs::rename(&file, dir.join("ailleurs")).unwrap();
        assert!(send(&state).await);
        let stopped = my_videos(&state).unwrap().remove(0);
        assert!(stopped.error.unwrap().contains("souvenir.MP4"));
        assert!(!send(&state).await, "arrêtée : ne repart pas seule");
        std::fs::rename(dir.join("ailleurs"), &file).unwrap();
        retry(&state, &stopped.key).unwrap();
        {
            let mut s = seen.lock().unwrap();
            (s.expired, s.cut) = (false, Some(1000));
        }
        assert!(!send(&state).await);
        seen.lock().unwrap().expired = true;
        assert!(!send(&state).await, "expirée");
        assert!(send(&state).await);
        {
            let s = seen.lock().unwrap();
            assert!(s.data == bytes && s.opened == 2);
        }

        let (state, dir2, seen, _) = asked(10).await;
        let key = my_videos(&state).unwrap()[0].key.clone();
        forget(&state, &key).await.unwrap();
        assert!(my_videos(&state).unwrap().is_empty() && seen.lock().unwrap().attached[0]["video"].is_null());
        for d in [dir, dir2] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }
}
