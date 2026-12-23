//! Raccourcis clavier globaux : capture d'écran et menu en jeu. Ils marchent pendant un jeu,
//! launcher réduit compris. Un raccourci déjà pris par un autre logiciel est remplacé par son
//! secours, et l'interface affiche celui qui est actif.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::error::{AppError, AppResult, LockOrRecover};
use crate::state::AppState;

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Capture,
    Menu,
}

impl Action {
    const ALL: [Action; 2] = [Action::Capture, Action::Menu];

    /// Nom interne, et texte montré dans les réglages de KDE.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Action::Capture => ("capture", "Prendre un screenshot"),
            Action::Menu => ("menu", "Ouvrir ou fermer le menu en jeu"),
        }
    }

    /// Raccourci par défaut, puis secours s'il est pris.
    fn defaults(self) -> [&'static str; 2] {
        match self {
            Action::Capture => ["Ctrl+Shift+F7", "Ctrl+Shift+F8"],
            Action::Menu => ["Ctrl+Shift+F6", "Ctrl+Shift+F9"],
        }
    }
}

/// Raccourci d'une action, pour l'interface.
#[derive(Clone, Debug, Serialize)]
pub struct Hotkey {
    /// En service (`None` : aucun n'a pu être posé).
    pub keys: Option<String>,
    /// Voulu : le choix du joueur, sinon le raccourci par défaut.
    pub wanted: String,
    pub default: &'static str,
    pub status: Status,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Pas encore posés (démarrage).
    Pending,
    Ready,
    /// Ce bureau n'a pas de raccourcis globaux pour nous (Linux hors KDE).
    Unsupported,
}

/// `Status` en cours : 0, 1 ou 2.
static STATUS: AtomicU8 = AtomicU8::new(0);

/// Évènement : les raccourcis en service ont changé.
const CHANGED: &str = "hotkeys";
/// Évènement : raccourci en service pressé pendant que le joueur en choisit un nouveau.
const PRESSED: &str = "hotkey-pressed";

/// En service : capture, puis menu.
static ACTIVE: Mutex<[Option<String>; 2]> = Mutex::new([None, None]);
/// Le joueur choisit une combinaison : les raccourcis ne font rien, ils sont juste signalés.
static EDITING: AtomicBool = AtomicBool::new(false);

fn wanted(state: &AppState, action: Action) -> Option<String> {
    let s = state.settings();
    match action {
        Action::Capture => s.hotkey_capture,
        Action::Menu => s.hotkey_menu,
    }
}

fn active(action: Action) -> Option<String> {
    ACTIVE.lock_or_recover()[action as usize].clone()
}

/// Raccourcis : `[capture, menu]`.
#[tauri::command]
pub fn hotkeys_active(state: State<'_, AppState>) -> [Hotkey; 2] {
    let status = [Status::Pending, Status::Ready, Status::Unsupported][usize::from(STATUS.load(Ordering::SeqCst))];
    Action::ALL.map(|a| Hotkey { keys: active(a), wanted: wanted(&state, a).unwrap_or(a.defaults()[0].into()), default: a.defaults()[0], status })
}

#[tauri::command]
pub fn hotkey_editing(on: bool) {
    EDITING.store(on, Ordering::Relaxed);
}

/// Change un raccourci (`keys` absent : celui par défaut), appliqué tout de suite. Refusé, avec
/// l'explication, s'il est déjà pris ; l'ancien reste alors en service.
#[tauri::command(async)]
pub fn hotkey_set(app: AppHandle, state: State<'_, AppState>, action: Action, keys: Option<String>) -> AppResult<()> {
    let refused = |message: &str| Err(AppError::Refused { message: message.into() });
    let new = keys.clone().unwrap_or(action.defaults()[0].into());
    if qt_code(&new).is_none() {
        return refused("Cette combinaison ne peut pas servir de raccourci.");
    }
    #[cfg(target_os = "macos")]
    if mac_code(&new).is_none() {
        return refused("Sur Mac, choisissez une touche F1 à F20, avec Ctrl, Option, Maj ou Commande.");
    }
    let other = if action == Action::Capture { Action::Menu } else { Action::Capture };
    if active(other).as_deref() == Some(&new) {
        return refused(if other == Action::Menu { "Cette combinaison ouvre déjà le menu en jeu." } else { "Cette combinaison prend déjà les captures." });
    }
    let old = active(action);
    if old.as_deref() != Some(&new) && !system::register(action, &new) {
        if let Some(old) = &old {
            system::register(action, old);
        }
        return refused("Cette combinaison est déjà prise par un autre logiciel.");
    }
    state.update_settings(|s| match action {
        Action::Capture => s.hotkey_capture = keys,
        Action::Menu => s.hotkey_menu = keys,
    })?;
    ACTIVE.lock_or_recover()[action as usize] = Some(new);
    let _ = app.emit(CHANGED, ());
    Ok(())
}

/// Un raccourci a été pressé (une seule fois par appui, même maintenu).
fn pressed(app: &AppHandle, action: Action) {
    if EDITING.load(Ordering::Relaxed) {
        let _ = app.emit(PRESSED, active(action));
        return;
    }
    match action {
        Action::Capture => crate::capture::take(app),
        Action::Menu => crate::ingame::toggle(app),
    }
}

/// Pose les raccourcis et les écoute, sur un fil à part, jusqu'à la fin du launcher.
pub fn start(app: AppHandle) {
    std::thread::Builder::new()
        .name("raccourcis".into())
        .spawn(move || {
            if let Err(e) = system::run(&app) {
                tracing::warn!("raccourcis globaux indisponibles: {e}");
                *ACTIVE.lock_or_recover() = [None, None];
                STATUS.store(2, Ordering::SeqCst);
                let _ = app.emit(CHANGED, ());
            }
        })
        .expect("fil des raccourcis");
}

/// À la fermeture du launcher : rend les raccourcis aux autres logiciels (Windows et Mac le font
/// d'eux-mêmes, pas KDE).
pub fn stop() {
    #[cfg(target_os = "linux")]
    system::release();
}

/// Au démarrage : essaie le raccourci voulu, puis ceux par défaut, et retient le premier posé.
fn choose(action: Action, wanted: Option<String>, mut register: impl FnMut(&str) -> bool) {
    let mut tries = wanted.into_iter().chain(action.defaults().map(String::from));
    let chosen = tries.find(|keys| register(keys));
    match &chosen {
        Some(k) => tracing::info!("raccourci « {} » : {k}", action.names().0),
        None => tracing::warn!("raccourci « {} » : tous pris", action.names().0),
    }
    ACTIVE.lock_or_recover()[action as usize] = chosen;
}

/// Pose les raccourcis au démarrage et prévient l'interface.
fn choose_all(app: &AppHandle) {
    for action in Action::ALL {
        choose(action, wanted(&app.state::<AppState>(), action), |keys| system::register(action, keys));
    }
    STATUS.store(1, Ordering::SeqCst);
    let _ = app.emit(CHANGED, ());
}

/// Raccourci (« Ctrl+Shift+F7 ») vers le code de touche de Qt, celui de KDE. `None` : refusé
/// (une lettre ou F1 à F24, précédée ou non de Ctrl, Shift, Alt ou Meta).
fn qt_code(keys: &str) -> Option<i32> {
    let mut parts = keys.split('+').rev();
    let key = parts.next()?;
    let mut code = match key.as_bytes() {
        [c @ b'A'..=b'Z'] => i32::from(*c),
        _ => match key.strip_prefix('F')?.parse::<i32>().ok()? {
            n @ 1..=24 => 0x0100_002f + n,
            _ => return None,
        },
    };
    for modifier in parts {
        code |= match modifier {
            "Shift" => 0x0200_0000,
            "Ctrl" => 0x0400_0000,
            "Alt" => 0x0800_0000,
            "Meta" => 0x1000_0000,
            _ => return None,
        };
    }
    Some(code)
}

#[cfg(target_os = "linux")]
mod system {
    //! KDE (KGlobalAccel). shortcut: les autres bureaux n'ont pas de raccourci ; passer par le
    //! portail GlobalShortcuts si un joueur en utilise un.

    use std::sync::OnceLock;

    use tauri::AppHandle;
    use zbus::blocking::{Connection, Proxy};

    use super::{choose_all, pressed, qt_code, Action};

    const SERVICE: &str = "org.kde.kglobalaccel";
    /// Notre nom chez KDE, posé au démarrage : la version de test a le sien.
    static COMPONENT: OnceLock<String> = OnceLock::new();
    /// SetPresent (actif tant que le launcher tourne) et NoAutoloading (notre raccourci, pas l'ancien).
    const FLAGS: u32 = 2 | 4;

    fn component() -> &'static str {
        COMPONENT.get().map_or("farfalauncher", String::as_str)
    }

    fn accel(bus: &Connection) -> zbus::Result<Proxy<'_>> {
        Proxy::new(bus, SERVICE, "/kglobalaccel", "org.kde.KGlobalAccel")
    }

    /// Pose un raccourci à la place du précédent ; faux s'il est déjà pris.
    pub fn register(action: Action, keys: &str) -> bool {
        let Some(code) = qt_code(keys) else { return false };
        let (id, label) = action.names();
        let ident = [component(), id, "FaRFa project", label];
        // KDE rend le raccourci vraiment posé : vide s'il appartient déjà à un autre.
        let set = || -> zbus::Result<Vec<i32>> { accel(&Connection::session()?)?.call("setShortcut", &(&ident[..], &[code][..], FLAGS)) };
        set().is_ok_and(|set| set.contains(&code))
    }

    pub fn release() {
        let done = Connection::session().and_then(|bus| {
            let accel = accel(&bus)?;
            for action in Action::ALL {
                let (id, label) = action.names();
                accel.call_method("setInactive", &(&[component(), id, "FaRFa project", label][..],))?;
            }
            Ok(())
        });
        if let Err(e) = done {
            tracing::warn!("raccourcis non rendus à KDE: {e}");
        }
    }

    pub fn run(app: &AppHandle) -> zbus::Result<()> {
        let _ = COMPONENT.set(crate::ingame::instance(app));
        let bus = Connection::session()?;
        let accel = accel(&bus)?;
        for action in Action::ALL {
            let (id, label) = action.names();
            accel.call_method("doRegister", &(&[component(), id, "FaRFa project", label][..],))?;
        }
        choose_all(app);
        let path: zbus::zvariant::OwnedObjectPath = accel.call("getComponent", &(component(),))?;
        let component = Proxy::new(&bus, SERVICE, path, "org.kde.kglobalaccel.Component")?;
        for signal in component.receive_signal("globalShortcutPressed")? {
            let (_, id, _): (String, String, i64) = signal.body().deserialize()?;
            if let Some(action) = Action::ALL.into_iter().find(|a| a.names().0 == id) {
                pressed(app, action);
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
mod system {
    //! `RegisterHotKey` : un raccourci appartient au fil qui le pose, et seul ce fil est prévenu.
    //! Les changements venus de l'interface lui sont donc transmis par message.

    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{mpsc, Mutex};
    use std::time::Duration;

    use tauri::AppHandle;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_APP, WM_HOTKEY};

    use super::{choose_all, pressed, qt_code, Action};
    use crate::error::LockOrRecover;

    /// Fil des raccourcis (0 : pas encore démarré).
    static THREAD: AtomicU32 = AtomicU32::new(0);
    type Order = (Action, String, mpsc::Sender<bool>);
    /// Changements demandés au fil des raccourcis.
    static ORDERS: Mutex<Vec<Order>> = Mutex::new(Vec::new());

    /// Modificateurs et touche de Windows, d'après le code de Qt.
    pub(super) fn win_code(keys: &str) -> Option<(u32, u32)> {
        let code = qt_code(keys)? as u32;
        let mods = [(0x0200_0000, MOD_SHIFT), (0x0400_0000, MOD_CONTROL), (0x0800_0000, MOD_ALT), (0x1000_0000, MOD_WIN)];
        let mods = mods.into_iter().filter(|(bit, _)| code & bit != 0).fold(0, |all, (_, m)| all | m);
        // Lettres : même code. F1 : 0x70 chez Windows, 0x01000030 chez Qt.
        let key = if code & 0x0100_0000 != 0 { (code & 0xff) + 0x40 } else { code & 0xff };
        Some((mods, key))
    }

    /// Pose un raccourci à la place du précédent ; faux s'il est déjà pris.
    pub fn register(action: Action, keys: &str) -> bool {
        let thread = THREAD.load(Ordering::SeqCst);
        // SAFETY : appels sans pointeur ; le raccourci est lié au fil courant.
        if unsafe { GetCurrentThreadId() } == thread {
            let Some((mods, key)) = win_code(keys) else { return false };
            let id = action as i32 + 1;
            return unsafe {
                UnregisterHotKey(std::ptr::null_mut(), id);
                RegisterHotKey(std::ptr::null_mut(), id, mods | MOD_NOREPEAT, key) != 0
            };
        }
        let (reply, answer) = mpsc::channel();
        ORDERS.lock_or_recover().push((action, keys.into(), reply));
        // SAFETY : message sans données au fil des raccourcis.
        thread != 0 && unsafe { PostThreadMessageW(thread, WM_APP, 0, 0) } != 0 && answer.recv_timeout(Duration::from_secs(2)).unwrap_or(false)
    }

    pub fn run(app: &AppHandle) -> Result<(), &'static str> {
        // SAFETY : `msg` vit pendant toute la boucle ; PeekMessage crée la file de messages du fil.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
            THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
            choose_all(app);
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                match msg.message {
                    WM_HOTKEY => {
                        if let Some(action) = Action::ALL.into_iter().find(|a| *a as usize + 1 == msg.wParam) {
                            pressed(app, action);
                        }
                    }
                    WM_APP => {
                        for (action, keys, reply) in std::mem::take(&mut *ORDERS.lock_or_recover()) {
                            let _ = reply.send(register(action, &keys));
                        }
                    }
                    _ => {}
                }
            }
        }
        Err("boucle de messages interrompue")
    }
}

/// Raccourci numéro `id` (1 : capture, 2 : menu) pressé.
#[cfg(target_os = "macos")]
pub fn pressed_id(app: &AppHandle, id: u32) {
    if let Some(action) = Action::ALL.into_iter().find(|a| *a as u32 + 1 == id) {
        pressed(app, action);
    }
}

/// Code de touche du Mac pour F1 à F20. Les codes du Mac désignent une place sur le clavier, pas
/// une lettre (A et Q s'échangent sur un clavier français) : les lettres sont donc refusées.
#[cfg(any(target_os = "macos", test))]
fn mac_code(keys: &str) -> Option<(u32, u32)> {
    const F: [u32; 20] = [0x7a, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6d, 0x67, 0x6f, 0x69, 0x6b, 0x71, 0x6a, 0x40, 0x4f, 0x50, 0x5a];
    let code = qt_code(keys)? as u32;
    let key = *F.get((code & 0x0100_00ff).checked_sub(0x0100_0030)? as usize)?;
    // Commande, Maj, Option, Contrôle.
    let mods = [(0x1000_0000, 0x100), (0x0200_0000, 0x200), (0x0800_0000, 0x800), (0x0400_0000, 0x1000)];
    Some((key, mods.into_iter().filter(|(bit, _)| code & bit != 0).fold(0, |all, (_, m)| all | m)))
}

#[cfg(target_os = "macos")]
mod system {
    //! Carbon (mac.rs). Un raccourci pris par un autre logiciel n'est signalé par macOS que si
    //! ce logiciel l'a réservé.

    use super::{choose_all, mac_code, Action};

    pub fn register(action: Action, keys: &str) -> bool {
        mac_code(keys).is_some_and(|(key, mods)| crate::mac::register(action as u32 + 1, key, mods))
    }

    pub fn run(app: &tauri::AppHandle) -> Result<(), &'static str> {
        if !crate::mac::listen(app) {
            return Err("refusé par macOS");
        }
        choose_all(app);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qt_codes() {
        assert_eq!(qt_code("Ctrl+Shift+F7"), Some(0x0600_0000 | 0x0100_0036));
        assert_eq!(qt_code("Alt+K"), Some(0x0800_0000 | 0x4b));
        for bad in ["Ctrl+Truc", "Ctrl+Shift", "F25", "K+A", ""] {
            assert_eq!(qt_code(bad), None, "{bad}");
        }
    }

    #[test]
    fn mac_codes() {
        assert_eq!(mac_code("Ctrl+Shift+F7"), Some((0x62, 0x1200)));
        assert_eq!(mac_code("F20"), Some((0x5a, 0)));
        assert_eq!((mac_code("Ctrl+K"), mac_code("F21")), (None, None));
    }

    #[cfg(windows)]
    #[test]
    fn windows_codes() {
        assert_eq!(system::win_code("Ctrl+Shift+F7"), Some((2 | 4, 0x76)));
        assert_eq!(system::win_code("Alt+K"), Some((1, 0x4b)));
    }

    // Le choix du joueur d'abord, puis le raccourci par défaut, puis son secours ; tout pris : aucun.
    #[test]
    fn taken_shortcut_uses_the_fallback() {
        let pick = |wanted: Option<&str>, free: &'static str| {
            choose(Action::Capture, wanted.map(String::from), |k| k == free);
            active(Action::Capture)
        };
        assert_eq!(pick(Some("Alt+K"), "Alt+K").as_deref(), Some("Alt+K"));
        assert_eq!(pick(Some("Alt+K"), "Ctrl+Shift+F7").as_deref(), Some("Ctrl+Shift+F7"));
        assert_eq!(pick(None, "Ctrl+Shift+F8").as_deref(), Some("Ctrl+Shift+F8"));
        assert_eq!(pick(None, "F1"), None);
    }
}
