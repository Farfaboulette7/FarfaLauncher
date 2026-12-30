//! Onglet « Screenshots » d'un jeu, captures à classer et import d'images. Le cœur est dans
//! `shots.rs`, partagé avec le moteur du Steam Deck.

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use time::OffsetDateTime;

use crate::error::{AppError, AppResult};
use crate::pictures;
use crate::shots::{self, Shot, ShotList};
use crate::state::AppState;

/// Captures changées (envoyées, classées) : les écrans ouverts se relisent.
const CHANGED: &str = "shots-changed";
/// Temps entre deux essais d'envoi des captures en attente.
const RETRY: std::time::Duration = std::time::Duration::from_secs(120);

/// Envoie les captures demandées pour un trophée, puis les demandes, sans bloquer.
pub fn send_later(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        match shots::send_pending(&state, std::time::Duration::MAX, &crate::trophies::wanted_shots(&state)).await {
            Ok(sent) if sent.is_empty() => {}
            Ok(_) => drop(app.emit(CHANGED, ())),
            Err(e) => tracing::info!("captures gardées ici ({})", e.code()),
        }
        // Après les captures : une demande a besoin de la sienne sur RomM.
        if crate::trophies::send_requests(&state).await {
            let _ = app.emit(super::trophies::CHANGED, ());
        }
        // En dernier : peut durer des heures. Un envoi déjà en cours continue seul.
        if crate::videos::send(&state).await {
            let _ = app.emit(super::trophies::CHANGED, ());
        }
    });
}

/// Au démarrage : oublie les images préparées mais jamais confirmées, puis renvoie régulièrement
/// ce qui attend (serveur éteint la nuit, coupure). Sans capture en attente, rien n'est demandé.
// shortcut: une capture refusée par RomM est renvoyée à chaque tour ; la mettre de côté si cela arrive.
pub fn start(app: &AppHandle) {
    let _ = std::fs::remove_dir_all(shots::root(&app.state::<AppState>().config_dir).join(shots::IMPORT));
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(RETRY).await;
            send_later(&app);
        }
    });
}

/// Au démarrage et à chaque retour du serveur.
#[tauri::command]
pub fn shots_send(app: AppHandle) {
    send_later(&app);
}

#[tauri::command]
pub async fn shots_list(state: State<'_, AppState>, rom_id: i64) -> AppResult<ShotList> {
    shots::list(&state, rom_id).await
}

/// Captures dont la fenêtre n'était pas un jeu du launcher.
#[tauri::command]
pub fn shots_unsorted(state: State<'_, AppState>) -> Vec<Shot> {
    shots::local(&state.config_dir, shots::UNSORTED)
}

/// Range une capture (à classer, ou importée) sur un jeu. Rend sa nouvelle place.
#[tauri::command]
pub fn shot_assign(app: AppHandle, state: State<'_, AppState>, file: String, rom_id: i64, date: Option<i64>) -> AppResult<String> {
    let key = shots::assign(&state.config_dir, &file, rom_id, date)?;
    let _ = app.emit(CHANGED, ());
    Ok(key)
}

/// Envoie tout de suite une capture (photo d'un trophée accordé par un administrateur) ; rend son
/// identifiant RomM.
#[tauri::command]
pub async fn shot_publish(app: AppHandle, state: State<'_, AppState>, file: String) -> AppResult<i64> {
    let (rom_id, name) = file.split_once('/').and_then(|(id, name)| Some((id.parse().ok()?, name))).ok_or(AppError::Internal)?;
    shots::send_pending(&state, std::time::Duration::MAX, std::slice::from_ref(&file)).await?;
    let id = shots::sent_ids(&state, rom_id, name).await?.first().copied().ok_or(AppError::ServerUnreachable)?;
    let _ = app.emit(CHANGED, ());
    Ok(id)
}

/// Supprime une capture : de RomM (`id`) ou de ce PC (`file`). Refusé si un trophée s'en sert.
#[tauri::command]
pub async fn shot_delete(app: AppHandle, state: State<'_, AppState>, id: Option<i64>, file: Option<String>) -> AppResult<()> {
    crate::trophies::check_unused(&state, id, file.as_deref()).await?;
    match (id, file) {
        (Some(id), _) => shots::delete(&state, id).await?,
        (None, Some(file)) => shots::delete_local(&state, &file).await?,
        (None, None) => return Err(AppError::Internal),
    }
    let _ = app.emit(CHANGED, ());
    Ok(())
}

/// Image prête à être confirmée par le joueur.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    /// Nom du fichier d'origine.
    pub name: String,
    pub shot: Option<Shot>,
    pub error: Option<AppError>,
}

/// Fiche d'une image qui vient d'être préparée.
fn prepared(state: &AppState, key: AppResult<String>) -> AppResult<Shot> {
    let key = key?;
    shots::local(&state.config_dir, shots::IMPORT).into_iter().find(|s| s.file.as_ref() == Some(&key)).ok_or(AppError::Internal)
}

/// Prépare des images choisies ou déposées. Date proposée : celle du fichier.
#[tauri::command(async)]
pub fn shots_import(state: State<'_, AppState>, paths: Vec<std::path::PathBuf>) -> Vec<Imported> {
    paths
        .iter()
        .map(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            match prepared(&state, pictures::keep_file(&state.config_dir, shots::IMPORT, path)) {
                Ok(shot) => Imported { name, shot: Some(shot), error: None },
                Err(e) => Imported { name, shot: None, error: Some(e) },
            }
        })
        .collect()
}

/// Prépare une image collée (contenu brut du presse-papiers).
#[tauri::command(async)]
pub fn shot_import_bytes(state: State<'_, AppState>, request: tauri::ipc::Request<'_>) -> AppResult<Shot> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else { return Err(AppError::Internal) };
    let name = shots::new_name(OffsetDateTime::now_utc());
    prepared(&state, pictures::keep(&state.config_dir, shots::IMPORT, &name, bytes.clone()))
}
