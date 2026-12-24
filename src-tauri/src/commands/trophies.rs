//! Onglet « Trophées » et sa gestion par l'administrateur. Le cœur (lecture, demandes gardées hors
//! ligne) est dans `trophies.rs`, partagé avec le moteur du Steam Deck. Ici, la gestion est relayée
//! telle quelle : le gestionnaire vérifie le compte, le lieu et chaque champ.

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, State};

use super::fiches::manager;
use crate::error::AppResult;
use crate::manager::send_explained;
use crate::romm::client::parse_json;
use crate::state::AppState;
use crate::trophies::{self, path, Request, View};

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

#[tauri::command]
pub async fn trophy_display(app: AppHandle, state: State<'_, AppState>, id: String, body: Value) -> AppResult<()> {
    trophies::display(&state, &id, &body).await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

// ---------- Gestion (administrateur) ----------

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
    let client = manager(&state)?;
    let req = match id {
        Some(id) => client.put(&path(ADMIN, &id, "")?, &body),
        None => client.post(ADMIN, &body),
    };
    send_explained(&client, req).await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

/// Envoie une action sur un trophée au gestionnaire.
async fn act(app: &AppHandle, state: &AppState, id: &str, action: &str, body: &Value) -> AppResult<()> {
    let client = manager(state)?;
    send_explained(&client, client.post(&path(ADMIN, id, action)?, body)).await?;
    let _ = app.emit(CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn trophy_archive(app: AppHandle, state: State<'_, AppState>, id: String, archived: bool) -> AppResult<()> {
    act(&app, &state, &id, "/archive", &json!({ "archived": archived })).await
}

/// Accepte ou refuse une étape demandée par un joueur.
#[tauri::command]
pub async fn trophy_decide(app: AppHandle, state: State<'_, AppState>, id: String, body: Value) -> AppResult<()> {
    act(&app, &state, &id, "/decision", &body).await
}

/// Accorde une étape à un ou plusieurs joueurs, ou corrige sa date et sa photo.
#[tauri::command]
pub async fn trophy_grant(app: AppHandle, state: State<'_, AppState>, id: String, body: Value) -> AppResult<()> {
    act(&app, &state, &id, "/grant", &body).await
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
