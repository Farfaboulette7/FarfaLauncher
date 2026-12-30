//! Onglet « Trophées » et sa gestion par l'administrateur. Le cœur (lecture, demandes gardées hors
//! ligne) est dans `trophies.rs`, partagé avec le moteur du Steam Deck. Ici, la gestion est relayée
//! telle quelle : le gestionnaire vérifie le compte et chaque champ.

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, State};

use super::fiches::manager;
use crate::error::{AppError, AppResult};
use crate::manager::send_explained;
use crate::romm::client::parse_json;
use crate::state::AppState;
use crate::trophies::{self, path, Proposal, Request, View};
use crate::videos::{self, Video};

/// Trophées changés : les écrans ouverts se relisent.
pub const CHANGED: &str = "trophies-changed";
const ADMIN: &str = "api/admin/trophies";

#[tauri::command]
pub async fn trophies_view(state: State<'_, AppState>) -> AppResult<View> {
    trophies::view(&state).await
}

/// Demande de validation : gardée ici, puis envoyée (avec ses captures) sans attendre.
#[tauri::command]
pub fn trophy_request(app: AppHandle, state: State<'_, AppState>, request: Request) -> AppResult<()> {
    trophies::request(&state, request)?;
    let _ = app.emit(CHANGED, ());
    super::shots::send_later(&app);
    Ok(())
}

#[tauri::command]
pub fn trophy_request_forget(app: AppHandle, state: State<'_, AppState>, key: String) -> AppResult<()> {
    trophies::forget(&state, &key)?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

/// Vidéos en cours d'envoi, pour leur avancement.
#[tauri::command]
pub fn trophy_videos(state: State<'_, AppState>) -> AppResult<Vec<Video>> {
    trophies::my_videos(&state)
}

#[tauri::command]
pub fn trophy_video_retry(app: AppHandle, state: State<'_, AppState>, key: String) -> AppResult<()> {
    videos::retry(&state, &key)?;
    let _ = app.emit(CHANGED, ());
    super::shots::send_later(&app);
    Ok(())
}

#[tauri::command]
pub async fn trophy_video_forget(app: AppHandle, state: State<'_, AppState>, key: String) -> AppResult<()> {
    videos::forget(&state, &key).await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

/// Adresse de la page qui lit une vidéo (`video_page.rs`).
#[tauri::command]
pub fn video_page(id: String) -> AppResult<String> {
    crate::video_page::url(&id)
}

/// Ouvre une vidéo dans le navigateur.
#[tauri::command]
pub fn video_open(app: AppHandle, id: String) -> AppResult<()> {
    if !crate::video_page::valid(&id) {
        return Err(AppError::Internal);
    }
    crate::external::open_url(&app, &format!("https://www.youtube.com/watch?v={id}"))
}

#[tauri::command]
pub async fn trophy_display(app: AppHandle, state: State<'_, AppState>, id: String, body: Value) -> AppResult<()> {
    trophies::display(&state, &id, &body).await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

/// Propose un trophée ou une modification : gardé ici, puis envoyé sans attendre. Rend son identifiant.
#[tauri::command]
pub fn trophy_propose(app: AppHandle, state: State<'_, AppState>, proposal: Proposal) -> AppResult<String> {
    let id = trophies::propose(&state, proposal)?;
    let _ = app.emit(CHANGED, ());
    super::shots::send_later(&app);
    Ok(id)
}

#[tauri::command]
pub async fn trophy_withdraw(app: AppHandle, state: State<'_, AppState>, id: String, sent: bool) -> AppResult<()> {
    trophies::withdraw(&state, &id, sent).await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

/// `admin` : route de l'administrateur ; sinon celle de l'auteur, que le gestionnaire vérifie.
#[tauri::command]
pub async fn trophy_archive(app: AppHandle, state: State<'_, AppState>, id: String, archived: bool, admin: bool) -> AppResult<()> {
    trophies::act(&state, admin, &id, "/archive", &json!({ "archived": archived })).await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

/// Accepte ou refuse une étape demandée par un joueur.
#[tauri::command]
pub async fn trophy_decide(app: AppHandle, state: State<'_, AppState>, id: String, body: Value, admin: bool) -> AppResult<()> {
    trophies::act(&state, admin, &id, "/decision", &body).await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

// ---------- Gestion (administrateur) ----------

/// Publie ou refuse un trophée proposé, ou la modification d'un auteur.
#[tauri::command]
pub async fn trophy_proposal_decide(app: AppHandle, state: State<'_, AppState>, id: String, body: Value) -> AppResult<()> {
    let client = manager(&state)?;
    send_explained(&client, client.post(&path("api/admin/trophy-proposals", &id, "/decision")?, &body)).await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn trophies_admin(state: State<'_, AppState>) -> AppResult<Value> {
    let client = manager(&state)?;
    parse_json(send_explained(&client, client.get(ADMIN)).await?).await
}

#[tauri::command]
pub async fn trophies_order(app: AppHandle, state: State<'_, AppState>, ids: Vec<String>) -> AppResult<()> {
    let client = manager(&state)?;
    send_explained(&client, client.put(&format!("{ADMIN}/order"), &json!({ "ids": ids }))).await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

/// Crée un trophée (`id` absent) ou le modifie.
#[tauri::command]
pub async fn trophy_save(app: AppHandle, state: State<'_, AppState>, id: Option<String>, body: Value) -> AppResult<()> {
    match id {
        Some(id) => {
            let client = manager(&state)?;
            send_explained(&client, client.put(&path(ADMIN, &id, "")?, &body)).await?;
        }
        None => trophies::create(&state, &body).await?,
    }
    let _ = app.emit(CHANGED, ());
    Ok(())
}

/// Accorde une étape à un ou plusieurs joueurs, ou corrige sa date et sa photo.
#[tauri::command]
pub async fn trophy_grant(app: AppHandle, state: State<'_, AppState>, id: String, body: Value) -> AppResult<()> {
    trophies::act(&state, true, &id, "/grant", &body).await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

/// Annule la validation d'une étape.
#[tauri::command]
pub async fn trophy_cancel(app: AppHandle, state: State<'_, AppState>, id: String, account: i64, step: String) -> AppResult<()> {
    let client = manager(&state)?;
    let route = path(&path(ADMIN, &id, &format!("/players/{account}"))?, &step, "")?;
    send_explained(&client, client.delete(&route, &json!({}))).await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}
