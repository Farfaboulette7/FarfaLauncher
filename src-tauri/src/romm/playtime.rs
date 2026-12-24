//! Temps de jeu via les sessions de jeu RomM (docs/romm-api.md §5).
//!
//! Chaque session terminée est d'abord écrite dans une file locale
//! (`pending_sessions.json`), puis envoyée à RomM. Si le serveur est
//! injoignable, elle part au prochain envoi ; RomM ignore les doublons, donc
//! renvoyer une session déjà reçue est sans risque.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use super::client::{parse_json, RommClient};
use crate::error::{log_err, AppError, AppResult};
use crate::error::LockOrRecover;

const PAGE: usize = 500;
/// Taille maximale d'un lot accepté par RomM.
const MAX_BATCH: usize = 100;

/// Sérialise les accès à la file (plusieurs jeux peuvent se fermer en même temps).
static QUEUE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Deserialize)]
struct RawSession {
    duration_ms: u64,
}

/// Temps total (ms) de l'utilisateur sur un jeu, tous appareils confondus.
/// `None` si le token n'a pas le droit `devices.read` (on n'en fait pas une
/// déconnexion : c'est un droit optionnel).
pub async fn total_ms(client: &RommClient, rom_id: i64) -> AppResult<Option<u64>> {
    let mut total = 0u64;
    let mut offset = 0usize;
    loop {
        let path = format!("api/play-sessions?rom_id={rom_id}&limit={PAGE}&offset={offset}");
        let page: Vec<RawSession> = match client.get_json(&path).await {
            Ok(p) => p,
            Err(AppError::Forbidden) => {
                tracing::warn!("lecture du temps de jeu refusée (scope devices.read manquant ?)");
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        total += page.iter().map(|s| s.duration_ms).sum::<u64>();
        if page.len() < PAGE {
            return Ok(Some(total));
        }
        offset += PAGE;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingSession {
    pub rom_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub start_time: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub end_time: OffsetDateTime,
    pub duration_ms: u64,
}

impl PendingSession {
    /// `played` : temps mesuré par `Instant`, arrêté pendant la veille sous Linux (Steam Deck).
    /// Fin moins début comptait les nuits en veille comme du jeu.
    pub fn new(rom_id: i64, start: OffsetDateTime, end: OffsetDateTime, played: std::time::Duration) -> Self {
        // RomM tronque aux secondes et exige fin > début.
        let start = start.replace_nanosecond(0).unwrap_or(start);
        let end = end.replace_nanosecond(0).unwrap_or(end);
        let duration_ms = ((end - start).whole_milliseconds().max(0) as u64).min(played.as_millis() as u64);
        Self { rom_id, start_time: start, end_time: end, duration_ms }
    }
}

fn queue_path(config_dir: &Path) -> PathBuf {
    config_dir.join("pending_sessions.json")
}

fn load_queue(config_dir: &Path) -> Vec<PendingSession> {
    std::fs::read_to_string(queue_path(config_dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_queue(config_dir: &Path, queue: &[PendingSession]) -> AppResult<()> {
    let path = queue_path(config_dir);
    if queue.is_empty() {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }
    let text = serde_json::to_string_pretty(queue).map_err(|e| log_err(AppError::Internal, "file des sessions", e))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| log_err(AppError::Disk, "écriture de la file des sessions", e))
}

/// Ajoute une session terminée à la file locale.
pub fn enqueue(config_dir: &Path, session: PendingSession) -> AppResult<()> {
    let _guard = QUEUE_LOCK.lock_or_recover();
    let mut queue = load_queue(config_dir);
    if !queue.contains(&session) {
        queue.push(session);
    }
    save_queue(config_dir, &queue)
}

pub fn pending_count(config_dir: &Path) -> usize {
    let _guard = QUEUE_LOCK.lock_or_recover();
    load_queue(config_dir).len()
}

#[derive(Serialize)]
struct IngestEntry {
    rom_id: i64,
    start_time: String,
    end_time: String,
    duration_ms: u64,
}

#[derive(Deserialize)]
struct IngestResponse {
    results: Vec<IngestResult>,
}

#[derive(Deserialize)]
struct IngestResult {
    index: usize,
    status: String,
    #[serde(default)]
    detail: Option<String>,
}

/// Envoie la file à RomM. Renvoie le nombre de sessions restant en attente.
pub async fn flush(client: &RommClient, config_dir: &Path) -> AppResult<usize> {
    let queue = {
        let _guard = QUEUE_LOCK.lock_or_recover();
        load_queue(config_dir)
    };
    if queue.is_empty() {
        return Ok(0);
    }
    let mut done: Vec<PendingSession> = Vec::new();
    let mut failure = None;
    for batch in queue.chunks(MAX_BATCH) {
        let sessions: Vec<IngestEntry> = batch
            .iter()
            .map(|s| IngestEntry {
                rom_id: s.rom_id,
                start_time: s.start_time.format(&Rfc3339).unwrap_or_default(),
                end_time: s.end_time.format(&Rfc3339).unwrap_or_default(),
                duration_ms: s.duration_ms,
            })
            .collect();
        // device_id omis : RomM prend l'appareil lié au token.
        let resp = match client.send(client.post("api/play-sessions", &serde_json::json!({ "sessions": sessions }))).await {
            Ok(r) => r,
            Err(e) => {
                failure = Some(e);
                break;
            }
        };
        let body: IngestResponse = match parse_json(resp).await {
            Ok(b) => b,
            Err(e) => {
                failure = Some(e);
                break;
            }
        };
        for r in body.results {
            let Some(s) = batch.get(r.index) else { continue };
            match r.status.as_str() {
                "created" | "duplicate" => tracing::info!("session de jeu enregistrée ({}, rom {}, {} ms)", r.status, s.rom_id, s.duration_ms),
                // Refusée définitivement (jeu supprimé…) : inutile de la renvoyer.
                _ => tracing::warn!("session de jeu refusée par RomM (rom {}): {:?}", s.rom_id, r.detail),
            }
            done.push(s.clone());
        }
    }
    let remaining = {
        let _guard = QUEUE_LOCK.lock_or_recover();
        let mut current = load_queue(config_dir);
        current.retain(|s| !done.contains(s));
        save_queue(config_dir, &current)?;
        current.len()
    };
    match failure {
        Some(e) if remaining > 0 => {
            tracing::warn!("{remaining} session(s) de jeu en attente d'envoi ({})", e.code());
            Err(e)
        }
        _ => Ok(remaining),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_truncates_and_computes_duration() {
        let start = OffsetDateTime::from_unix_timestamp(1_792_800_000).unwrap() + time::Duration::milliseconds(700);
        let end = start + time::Duration::seconds(90);
        let s = PendingSession::new(42, start, end, std::time::Duration::from_secs(90));
        assert_eq!(s.duration_ms, 90_000);
        assert_eq!(s.start_time.nanosecond(), 0);
    }

    #[test]
    fn queue_roundtrip_dedups() {
        let dir = std::env::temp_dir().join(format!("farfa-queue-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let start = OffsetDateTime::from_unix_timestamp(1_792_800_000).unwrap();
        let s = PendingSession::new(1, start, start + time::Duration::minutes(5), std::time::Duration::from_secs(300));
        enqueue(&dir, s.clone()).unwrap();
        enqueue(&dir, s.clone()).unwrap();
        assert_eq!(pending_count(&dir), 1);
        let json = std::fs::read_to_string(queue_path(&dir)).unwrap();
        assert!(json.contains("2026-10-24T"), "{json}");
        save_queue(&dir, &[]).unwrap();
        assert_eq!(pending_count(&dir), 0);
    }

    /// Dossier de config temporaire et une session de `minutes` minutes sur le jeu `rom_id`.
    fn temp_config(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("farfa-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn session(rom_id: i64, minutes: i64) -> PendingSession {
        let start = OffsetDateTime::from_unix_timestamp(1_792_800_000).unwrap();
        PendingSession::new(rom_id, start, start + time::Duration::minutes(minutes), std::time::Duration::from_secs(minutes as u64 * 60))
    }

    // Session 711 (23/12/2026) : 13 h 44 entre début et fin, dont 12 h 45 de veille du Deck.
    #[test]
    fn sleep_is_not_playtime() {
        let start = OffsetDateTime::from_unix_timestamp(1_792_800_000).unwrap();
        let end = start + time::Duration::seconds(49_478);
        let s = PendingSession::new(3402, start, end, std::time::Duration::from_secs(3_540));
        assert_eq!(s.duration_ms, 3_540_000);
        assert_eq!(s.end_time, end);
    }

    // Une fin avant le début (horloge changée) donne une durée nulle, jamais négative.
    #[test]
    fn end_before_start_gives_zero() {
        let start = OffsetDateTime::from_unix_timestamp(1_792_800_000).unwrap();
        assert_eq!(PendingSession::new(1, start, start - time::Duration::minutes(5), std::time::Duration::ZERO).duration_ms, 0);
    }

    // Plusieurs parties hors ligne : toutes gardées, dans l'ordre, et relues après un redémarrage.
    #[test]
    fn several_offline_sessions_are_all_kept() {
        let dir = temp_config("sessions-plusieurs");
        enqueue(&dir, session(1, 5)).unwrap();
        enqueue(&dir, session(2, 10)).unwrap();
        enqueue(&dir, session(1, 15)).unwrap();
        let queue = load_queue(&dir);
        assert_eq!(queue.iter().map(|s| (s.rom_id, s.duration_ms)).collect::<Vec<_>>(), [(1, 300_000), (2, 600_000), (1, 900_000)]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    // File vide : rien n'est envoyé (le serveur, injoignable, n'est même pas contacté).
    #[tokio::test]
    async fn empty_queue_sends_nothing() {
        let dir = temp_config("sessions-vide");
        let client = RommClient::new("http://127.0.0.1:9", None).unwrap();
        assert_eq!(flush(&client, &dir).await.unwrap(), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    // Serveur injoignable : l'envoi échoue et les sessions restent dans la file, intactes.
    #[tokio::test]
    async fn unreachable_server_keeps_the_queue() {
        let dir = temp_config("sessions-hors-ligne");
        enqueue(&dir, session(1, 5)).unwrap();
        enqueue(&dir, session(2, 10)).unwrap();
        // Port local fermé : la connexion est refusée tout de suite, sans réseau.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let client = RommClient::new(&format!("http://127.0.0.1:{port}"), None).unwrap();
        assert!(flush(&client, &dir).await.is_err());
        assert_eq!(load_queue(&dir), [session(1, 5), session(2, 10)]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    // Comportement actuel : une file illisible compte pour vide (sans panique).
    #[test]
    fn unreadable_queue_counts_as_empty() {
        let dir = temp_config("sessions-illisible");
        std::fs::write(queue_path(&dir), "[ tronqué").unwrap();
        assert_eq!(pending_count(&dir), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
