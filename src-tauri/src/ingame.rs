//! Menu en jeu : un appui maintenu sur Select + Start (lu par gamepad.rs pendant
//! la partie) fait glisser une colonne sur la gauche de l'écran, par-dessus le
//! jeu : durée de la partie, heure, nom du jeu, puis « Reprendre », « Prendre un
//! screenshot » et « Quitter le jeu ». Un raccourci clavier l'ouvre aussi (hotkeys.rs).
//! La colonne est une petite fenêtre à part, qui prend le clavier et la souris au jeu ; le
//! launcher, lui, reste où il est. Le jeu n'est jamais gelé : une partie en ligne continue.
//! Elle ne dépend ni de l'émulateur ni de la recomp : le launcher ferme lui-même le jeu
//! (voir launch::RunningGame).
//!
//! La photo est prise avant l'ouverture et gardée en mémoire : elle n'est enregistrée que si
//! le joueur la demande, sinon elle disparaît avec le menu.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::capture::{self, Shot};
use crate::error::{AppError, AppResult};
use crate::gamepad;
use crate::state::AppState;
use crate::error::LockOrRecover;

/// Fenêtre de la colonne (aussi dans capabilities/default.json et main.tsx).
pub const LABEL: &str = "ingame";
pub const EVENT: &str = "ingame-menu";
/// Largeur de la colonne (pixels logiques).
const WIDTH: f64 = 420.0;
const TITLE: &str = "Menu en jeu";

/// Partie en cours.
pub struct Playing {
    pub started: Instant,
    /// Levé pour fermer le jeu (voir `RunningGame::stop_flag`).
    pub stop: Arc<AtomicBool>,
    /// Reconnaît les processus du jeu (captures).
    pub control: crate::launch::GameControl,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuInfo {
    rom_id: i64,
    name: String,
    platform: Option<String>,
    /// Durée de la partie au moment de l'ouverture.
    session_ms: u64,
    /// Fermeture du jeu en cours.
    quitting: bool,
}

/// Menu affiché (relu par la colonne à son chargement).
static SHOWN: Mutex<Option<MenuInfo>> = Mutex::new(None);

/// Nom et console du jeu, d'après la bibliothèque (sinon l'installation).
fn describe(state: &AppState, rom_id: i64) -> (String, Option<String>) {
    if let Some(lib) = state.library.lock_or_recover().as_ref() {
        if let Some(g) = lib.games.iter().find(|g| g.id == rom_id) {
            let platform = lib.platforms.iter().find(|p| p.id == g.platform_id).map(|p| p.name.clone());
            return (g.name.clone(), platform);
        }
    }
    let name = crate::install::state::find(&state.config_dir, rom_id).map(|st| st.name).unwrap_or_else(|| "Jeu en cours".into());
    (name, None)
}

/// Prépare la colonne (cachée) dès le lancement d'un jeu : à l'ouverture, elle glisse déjà remplie.
pub fn prepare(app: &AppHandle) {
    if let Err(e) = column(app) {
        tracing::warn!("menu en jeu non préparé: {e}");
    }
    #[cfg(target_os = "linux")]
    {
        let (dir, name) = (app.state::<AppState>().config_dir.clone(), format!("{}-menu", instance(app)));
        std::thread::spawn(move || {
            let loaded = kwin::load(&dir, &name);
            if let Err(e) = &loaded {
                tracing::info!("menu en jeu placé sans KWin: {e}");
            }
            KWIN.store(loaded.is_ok(), Ordering::SeqCst);
        });
    }
}

/// Nom de ce launcher auprès du système : la version de test, au même moment, a le sien.
#[cfg(target_os = "linux")]
pub fn instance(app: &AppHandle) -> String {
    app.config().identifier.rsplit("farfaboulette.").next().unwrap_or_default().replace('.', "-")
}

/// KWin place la colonne et lui donne le clavier (KDE) : rien à déplacer nous-mêmes.
static KWIN: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "linux")]
mod kwin {
    use zbus::blocking::{Connection, Proxy};

    /// Charge `ingame_kwin.js` dans KWin, à la place de celui d'un lancement précédent.
    pub fn load(dir: &std::path::Path, name: &str) -> Result<(), Box<dyn std::error::Error>> {
        let script = include_str!("ingame_kwin.js")
            .replace("__PID__", &std::process::id().to_string())
            .replace("__TITRE__", super::TITLE)
            .replace("__LARGEUR__", &super::WIDTH.to_string());
        let file = dir.join("menu-kwin.js");
        std::fs::write(&file, script)?;
        let bus = Connection::session()?;
        let scripting = Proxy::new(&bus, "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting")?;
        let _: bool = scripting.call("unloadScript", &(name,))?;
        let id: i32 = scripting.call("loadScript", &(file.to_string_lossy().as_ref(), name))?;
        if id < 0 {
            return Err("script refusé par KWin".into());
        }
        Proxy::new(&bus, "org.kde.KWin", format!("/Scripting/Script{id}"), "org.kde.kwin.Script")?.call_method("run", &())?;
        Ok(())
    }
}

/// Photo du jeu prise juste avant le menu.
struct Pending {
    /// `None` : en cours, déjà enregistrée ou oubliée.
    shot: Option<AppResult<Shot>>,
    /// Le menu peut encore s'ouvrir : la photo en cours sera gardée.
    wanted: bool,
    /// Photo en cours : jamais deux à la fois, même si le joueur martèle Start.
    busy: bool,
}
static SHOT: Mutex<Pending> = Mutex::new(Pending { shot: None, wanted: false, busy: false });

/// Photographie le jeu sans attendre (manette : l'appui sur Select + Start commence).
pub fn pre_shot() {
    {
        let mut slot = SHOT.lock_or_recover();
        (slot.shot, slot.wanted) = (None, true);
        if std::mem::replace(&mut slot.busy, true) {
            return;
        }
    }
    std::thread::spawn(|| {
        // Simple appui sur Start : ce n'est pas le moment de demander une autorisation.
        let shot = capture::active_window(false);
        let mut slot = SHOT.lock_or_recover();
        slot.busy = false;
        if slot.wanted {
            slot.shot = Some(shot);
        }
    });
}

/// Oublie la photo gardée en mémoire.
pub fn drop_shot() {
    let mut slot = SHOT.lock_or_recover();
    (slot.shot, slot.wanted) = (None, false);
}

/// Raccourci clavier : ouvre le menu, ou le ferme s'il est ouvert. Passé derrière le jeu ou un
/// autre programme (KDE), il est ramené devant.
pub fn toggle(app: &AppHandle) {
    let shown = SHOWN.lock_or_recover().as_ref().map(|i| i.quitting);
    if let Some(quitting) = shown {
        let behind = app.get_webview_window(LABEL).filter(|w| KWIN.load(Ordering::SeqCst) && !quitting && w.is_focused().is_ok_and(|f| !f));
        let Some(w) = behind else { return close(app) };
        // Réaffiché, il est de nouveau placé et activé par KWin.
        hide(&w);
        std::thread::sleep(Duration::from_millis(60));
    }
    if app.state::<AppState>().playing.lock_or_recover().is_empty() {
        return;
    }
    // Quelques millisecondes : prise avant que le menu ne soit à l'écran.
    #[cfg(any(windows, target_os = "macos"))]
    front::remember();
    let shot = capture::active_window(true);
    drop_shot();
    SHOT.lock_or_recover().shot = Some(shot);
    // Le jeu a pu se fermer entre-temps.
    if !open(app) {
        return;
    }
    // Ouvert au clavier : la colonne prend le clavier et la souris au jeu. À la manette, elle ne
    // prend rien : un jeu en plein écran exclusif se réduirait.
    #[cfg(any(windows, target_os = "macos"))]
    if let Some(w) = app.get_webview_window(LABEL) {
        front::take(&w);
    }
}

#[cfg(target_os = "macos")]
mod front {
    //! Programme au premier plan : la colonne prend le clavier au jeu, puis le lui rend.

    use std::sync::atomic::{AtomicU32, Ordering};

    use tauri::WebviewWindow;

    /// Processus du jeu à qui rendre la main (0 : la colonne n'a rien pris).
    static GAME: AtomicU32 = AtomicU32::new(0);

    pub fn remember() {
        GAME.store(crate::mac::front_window().map_or(0, |(_, pid)| pid), Ordering::SeqCst);
    }

    pub fn take(w: &WebviewWindow) {
        let _ = w.set_focus();
    }

    pub fn give_back() {
        match GAME.swap(0, Ordering::SeqCst) {
            0 => {}
            pid => crate::mac::activate(pid),
        }
    }
}

#[cfg(windows)]
mod front {
    //! Fenêtre au premier plan : la colonne la prend au jeu, puis la lui rend.

    use std::sync::atomic::{AtomicIsize, Ordering};

    use tauri::WebviewWindow;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ClipCursor, GetForegroundWindow, GetWindowLongPtrW, SetForegroundWindow, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE,
    };

    /// Fenêtre du jeu à qui rendre la main (0 : la colonne n'a rien pris).
    static GAME: AtomicIsize = AtomicIsize::new(0);

    pub fn remember() {
        // SAFETY : appel sans argument.
        GAME.store(unsafe { GetForegroundWindow() } as isize, Ordering::SeqCst);
    }

    /// La colonne accepte ou non d'être activée par un clic. Ouverte à la manette : non, elle
    /// laisse la main au jeu. Au clavier : oui, sinon un clic lui faisait perdre le clavier.
    pub fn set_clickable(hwnd: HWND, on: bool) {
        // SAFETY : fenêtre de la colonne, ou disparue (Windows refuse alors).
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let flag = WS_EX_NOACTIVATE as isize;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, if on { style & !flag } else { style | flag });
        }
    }

    /// Permis par Windows : le launcher vient de recevoir le raccourci.
    pub fn take(w: &WebviewWindow) {
        let Ok(hwnd) = w.hwnd() else { return };
        set_clickable(hwnd.0 as _, true);
        // SAFETY : fenêtre de la colonne ; ClipCursor(null) libère la souris retenue par le jeu.
        unsafe {
            if SetForegroundWindow(hwnd.0 as _) == 0 {
                tracing::warn!("le menu en jeu n'a pas pu prendre le clavier");
            }
            ClipCursor(std::ptr::null());
        }
        // Le clavier va à la page, pas seulement à la fenêtre.
        let webview: &tauri::Webview = w.as_ref();
        let _ = webview.set_focus();
    }

    /// Rend la main au jeu. Fenêtre fermée entre-temps : sans effet.
    pub fn give_back() {
        let game = GAME.swap(0, Ordering::SeqCst);
        if game != 0 {
            // SAFETY : Windows refuse une fenêtre qui n'existe plus.
            unsafe { SetForegroundWindow(game as _) };
        }
    }
}

/// Bouton « Prendre un screenshot » : enregistre la photo prise avant l'ouverture du menu.
#[tauri::command(async)]
pub fn ingame_shot(app: AppHandle) -> AppResult<()> {
    let shot = SHOT.lock_or_recover().shot.take().ok_or(AppError::CaptureFailed)?;
    #[cfg(target_os = "macos")]
    if matches!(shot, Err(AppError::CapturePermission)) {
        // Le joueur veut une photo : c'est le moment de demander l'autorisation.
        crate::mac::capture_allowed(true);
    }
    capture::keep(&app, shot?)
}

/// Ouvre le menu sur la partie la plus récente (appelé aussi par le fil des manettes). Faux :
/// rien d'ouvert.
pub fn open(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let latest = state.playing.lock_or_recover().iter().max_by_key(|(_, p)| p.started).map(|(id, p)| (*id, p.started.elapsed()));
    let Some((rom_id, elapsed)) = latest else { return false };
    let (name, platform) = describe(&state, rom_id);
    tracing::info!("menu en jeu ouvert ({name})");
    let info = MenuInfo { rom_id, name, platform, session_ms: elapsed.as_millis() as u64, quitting: false };
    *SHOWN.lock_or_recover() = Some(info.clone());
    gamepad::set_menu(true);
    let _ = app.emit_to(LABEL, EVENT, Some(info));
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let w = match column(app) {
        Ok(w) => w,
        Err(e) => {
            tracing::error!("menu en jeu indisponible: {e}");
            return false;
        }
    };
    if KWIN.load(Ordering::SeqCst) {
        let _ = w.show();
        return true;
    }
    let Some(rect) = screen_rect(app) else { return false };
    // Hors de l'écran à gauche, puis glisse jusqu'au bord.
    show_at(&w, rect, rect.x - rect.w);
    std::thread::spawn(move || slide(&w, rect, generation, true));
    true
}

/// Referme le menu : la colonne repart vers la gauche, la manette retourne au jeu.
pub fn close(app: &AppHandle) {
    gamepad::set_menu(false);
    drop_shot();
    *SHOWN.lock_or_recover() = None;
    #[cfg(any(windows, target_os = "macos"))]
    front::give_back();
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let Some(w) = app.get_webview_window(LABEL) else { return };
    #[cfg(windows)]
    if let Ok(hwnd) = w.hwnd() {
        front::set_clickable(hwnd.0 as _, false);
    }
    if KWIN.load(Ordering::SeqCst) {
        let app = app.clone();
        std::thread::spawn(move || {
            // Cachée pendant qu'elle reçoit encore les touches du raccourci, la colonne
            // (WebKitGTK) perdait la première touche de l'ouverture suivante.
            std::thread::sleep(Duration::from_millis(60));
            if GENERATION.load(Ordering::SeqCst) == generation {
                hide(&w);
                let _ = app.emit_to(LABEL, EVENT, None::<MenuInfo>);
            }
        });
        return;
    }
    let Some(rect) = *RECT.lock_or_recover() else { return };
    let app = app.clone();
    std::thread::spawn(move || {
        if slide(&w, rect, generation, false) {
            hide(&w);
            // Contenu vidé une fois la colonne partie (elle repart telle quelle).
            let _ = app.emit_to(LABEL, EVENT, None::<MenuInfo>);
        }
    });
}

/// Ouverture ou fermeture en cours : une plus récente interrompt l'animation.
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// Place de la colonne ouverte, en pixels physiques.
static RECT: Mutex<Option<Rect>> = Mutex::new(None);
/// Durée du glissement.
const SLIDE: Duration = Duration::from_millis(220);

#[derive(Clone, Copy)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// Glisse la colonne vers l'écran (`entering`) ou hors de l'écran. Faux si une autre
/// ouverture ou fermeture a pris la main entre-temps.
fn slide(w: &WebviewWindow, rect: Rect, generation: u64, entering: bool) -> bool {
    let started = Instant::now();
    loop {
        if GENERATION.load(Ordering::SeqCst) != generation {
            return false;
        }
        let t = (started.elapsed().as_secs_f64() / SLIDE.as_secs_f64()).min(1.0);
        // Arrivée qui ralentit, départ qui accélère.
        let shown = if entering { 1.0 - (1.0 - t).powi(3) } else { 1.0 - t.powi(3) };
        move_to(w, rect, rect.x - rect.w + (rect.w as f64 * shown).round() as i32);
        if t >= 1.0 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

/// Bord gauche de l'écran du launcher (celui où le jeu est lancé), sur toute la hauteur.
fn screen_rect(app: &AppHandle) -> Option<Rect> {
    let m = app
        .get_webview_window("main")
        .and_then(|m| m.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())?;
    let rect = Rect {
        x: m.position().x,
        y: m.position().y,
        w: (WIDTH * m.scale_factor()).round() as i32,
        h: m.size().height as i32,
    };
    *RECT.lock_or_recover() = Some(rect);
    Some(rect)
}

/// Déplace la colonne (sans la taille, sans prendre le focus).
fn move_to(w: &WebviewWindow, rect: Rect, x: i32) {
    #[cfg(windows)]
    if let Ok(hwnd) = w.hwnd() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOSIZE};
        // SAFETY : fenêtre de la colonne.
        unsafe { SetWindowPos(hwnd.0 as _, HWND_TOPMOST, x, rect.y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE) };
        return;
    }
    let _ = w.set_position(PhysicalPosition::new(x, rect.y));
}

/// Affiche la colonne en `x`, au-dessus de tout, sans prendre le focus au jeu.
fn show_at(w: &WebviewWindow, rect: Rect, x: i32) {
    #[cfg(windows)]
    if let Ok(hwnd) = w.hwnd() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SW_SHOWNOACTIVATE};
        // SAFETY : fenêtre de la colonne.
        unsafe {
            let h = hwnd.0 as _;
            SetWindowPos(h, HWND_TOPMOST, x, rect.y, rect.w, rect.h, SWP_NOACTIVATE);
            ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        return;
    }
    let _ = w.set_size(PhysicalSize::new(rect.w as u32, rect.h as u32));
    let _ = w.set_position(PhysicalPosition::new(x, rect.y));
    let _ = w.show();
    let _ = w.set_always_on_top(true);
}

/// Cache la colonne (montrée par Windows directement : Tauri la croit déjà cachée).
fn hide(w: &WebviewWindow) {
    #[cfg(windows)]
    if let Ok(hwnd) = w.hwnd() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
        // SAFETY : fenêtre de la colonne.
        unsafe { ShowWindow(hwnd.0 as _, SW_HIDE) };
        return;
    }
    let _ = w.hide();
}

/// La fenêtre de la colonne, créée cachée à la première ouverture.
fn column(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    if let Some(w) = app.get_webview_window(LABEL) {
        return Ok(w);
    }
    let w = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title(TITLE)
        .decorations(false)
        .shadow(false)
        // KWin l'agrandit à la hauteur de l'écran.
        .resizable(cfg!(target_os = "linux"))
        .skip_taskbar(true)
        .always_on_top(true)
        .focused(false)
        .visible(false)
        .inner_size(WIDTH, 600.0)
        .build()?;
    #[cfg(windows)]
    if let Ok(hwnd) = w.hwnd() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW};
        // SAFETY : fenêtre que l'on vient de créer. Pas activée par un clic : ouverte à la manette, elle laisse la main au jeu (voir `front`).
        unsafe {
            let h = hwnd.0 as _;
            let style = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, style | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize);
        }
    }
    Ok(w)
}

/// Menu affiché, pour la colonne qui vient de se charger.
#[tauri::command]
pub fn ingame_state() -> Option<MenuInfo> {
    SHOWN.lock_or_recover().clone()
}

/// Reprendre la partie : la colonne disparaît.
#[tauri::command]
pub fn ingame_resume(app: AppHandle) {
    close(&app);
}

/// Quitter la partie : le jeu est prié de se fermer, puis arrêté s'il ne le fait pas.
/// La colonne reste affichée (« Fermeture du jeu… ») jusqu'à la fin du jeu.
#[tauri::command]
pub fn quit_game(app: AppHandle, state: State<'_, AppState>, rom_id: i64) -> AppResult<()> {
    let stop = state.playing.lock_or_recover().get(&rom_id).map(|p| p.stop.clone()).ok_or(AppError::NotInstalled)?;
    tracing::info!("quitter le jeu {rom_id} depuis le menu en jeu");
    gamepad::set_menu(false);
    stop.store(true, Ordering::Relaxed);
    let info = SHOWN.lock_or_recover().as_mut().map(|i| {
        i.quitting = true;
        i.clone()
    });
    let _ = app.emit_to(LABEL, EVENT, info);
    Ok(())
}
