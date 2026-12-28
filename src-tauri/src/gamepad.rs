//! Manettes, lues par SDL3 (compilé dans le launcher) sur tous les systèmes.
//! SDL est aussi ce qu'utilisent Dolphin et la plupart des recomps : le
//! launcher voit chaque manette comme eux (nom, GUID, emplacement XInput), ce
//! qui permet d'attribuer les joueurs (voir controllers.rs).
//!
//! Les évènements partent vers l'interface (navigation, page « Contrôles »).
//! Pendant qu'un jeu tourne, SDL est rouvert en simple lecture (sans HIDAPI, qui
//! prendrait la main sur les manettes PlayStation et Nintendo) : rien ne part vers
//! l'interface, sauf Select + Start maintenus, qui ouvrent le menu en jeu (ingame.rs) ;
//! la manette pilote alors ce menu jusqu'à sa fermeture. Jeux PC sous Windows : les manettes
//! autres que Xbox sont aussi recopiées dans une manette Xbox virtuelle (virtual_pad.rs), avec
//! HIDAPI, sans quoi une manette Switch Pro branchée en USB reste muette.

use std::collections::BTreeMap;
use std::ffi::{c_char, CStr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use sdl3_sys::events::{SDL_Event, SDL_EventType, SDL_PollEvent, SDL_WaitEventTimeout};
use sdl3_sys::gamepad::*;
use sdl3_sys::guid::{SDL_GUIDToString, SDL_GUID};
use sdl3_sys::hints::*;
use sdl3_sys::init::{SDL_InitSubSystem, SDL_QuitSubSystem, SDL_INIT_GAMEPAD};
use sdl3_sys::joystick::SDL_JoystickID;
use serde::Serialize;
use crate::error::LockOrRecover;
#[cfg(feature = "gui")]
use tauri::{AppHandle, Emitter};

pub const EVENT: &str = "gamepad";

static GAMES: AtomicUsize = AtomicUsize::new(0);
/// Relecture demandée (fin d'un jeu).
static RESCAN: AtomicBool = AtomicBool::new(false);
/// Menu en jeu ouvert : la manette le pilote.
static MENU: AtomicBool = AtomicBool::new(false);
/// Durée d'appui sur Select + Start pour ouvrir le menu en jeu.
const MENU_HOLD: Duration = Duration::from_millis(1000);

pub fn set_menu(open: bool) {
    MENU.store(open, Ordering::Relaxed);
}
static PADS: Mutex<BTreeMap<usize, PadInfo>> = Mutex::new(BTreeMap::new());

pub fn game_started() {
    GAMES.fetch_add(1, Ordering::Relaxed);
}

/// Une partie est-elle en cours ?
pub fn in_game() -> bool {
    GAMES.load(Ordering::Relaxed) > 0
}

pub fn game_stopped() {
    if GAMES.load(Ordering::Relaxed) > 0 {
        GAMES.fetch_sub(1, Ordering::Relaxed);
    }
    #[cfg(all(windows, feature = "gui"))]
    crate::virtual_pad::stop();
    RESCAN.store(true, Ordering::Relaxed);
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PadEvent {
    Button { pad: usize, button: &'static str, pressed: bool },
    /// Valeur de -1 à 1 ; vers le bas positif pour les axes verticaux.
    Axis { pad: usize, axis: &'static str, value: f32 },
    Connected(PadInfo),
    Disconnected { pad: usize },
    /// Pendant une partie : famille d'une manette, pour les boutons du menu en jeu.
    Layout { pad: usize, layout: &'static str },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PadInfo {
    /// Numéro de la manette pour cette session de SDL (change à chaque rebranchement).
    pub pad: usize,
    pub name: String,
    /// Nom brut du joystick : `name` peut venir de Steam ou de la table des manettes de SDL.
    #[serde(skip)]
    pub joystick: String,
    /// Disposition des boutons : `xbox`, `playstation`, `nintendo` ou `generic`.
    pub layout: &'static str,
    /// Identifiant durable : GUID SDL et numéro de série (sinon chemin du périphérique).
    pub key: String,
    /// GUID SDL (32 caractères hexadécimaux), comme dans gamecontrollerdb.txt.
    pub guid: String,
    pub vendor: u16,
    pub product: u16,
    /// Emplacement XInput (0 à 3) d'une manette Xbox sous Windows.
    pub xinput: Option<u8>,
    /// Numéro de série donné par SDL (manettes Bluetooth, PlayStation…).
    pub serial: Option<String>,
    /// Ordre d'arrivée, pour l'attribution par défaut des joueurs.
    #[serde(skip)]
    pub order: u64,
    /// Entrée brute de chaque élément de la manette, comme l'écrit Eden
    /// (`south` → `button:0`, `lefttrigger` → `axis:2`, `dpup` → `hat:0,direction:up`).
    #[serde(skip)]
    pub bindings: Vec<(&'static str, String)>,
    /// Nombre d'axes du joystick brut : Snes9x (Linux) numérote ses croix après eux.
    #[serde(skip)]
    pub axes: i32,
    /// Chemin du périphérique donné par le système (hidhide.rs).
    #[serde(skip)]
    #[cfg_attr(not(all(windows, feature = "gui")), allow(dead_code))]
    pub path: Option<String>,
}

fn button_key(b: SDL_GamepadButton) -> Option<&'static str> {
    Some(match b {
        SDL_GamepadButton::SOUTH => "south",
        SDL_GamepadButton::EAST => "east",
        SDL_GamepadButton::WEST => "west",
        SDL_GamepadButton::NORTH => "north",
        SDL_GamepadButton::BACK => "back",
        SDL_GamepadButton::GUIDE => "guide",
        SDL_GamepadButton::START => "start",
        SDL_GamepadButton::LEFT_STICK => "leftstick",
        SDL_GamepadButton::RIGHT_STICK => "rightstick",
        SDL_GamepadButton::LEFT_SHOULDER => "leftshoulder",
        SDL_GamepadButton::RIGHT_SHOULDER => "rightshoulder",
        SDL_GamepadButton::DPAD_UP => "dpup",
        SDL_GamepadButton::DPAD_DOWN => "dpdown",
        SDL_GamepadButton::DPAD_LEFT => "dpleft",
        SDL_GamepadButton::DPAD_RIGHT => "dpright",
        SDL_GamepadButton::MISC1 => "misc1",
        _ => return None,
    })
}

fn axis_key(a: SDL_GamepadAxis) -> Option<&'static str> {
    Some(match a {
        SDL_GamepadAxis::LEFTX => "leftx",
        SDL_GamepadAxis::LEFTY => "lefty",
        SDL_GamepadAxis::RIGHTX => "rightx",
        SDL_GamepadAxis::RIGHTY => "righty",
        SDL_GamepadAxis::LEFT_TRIGGER => "lefttrigger",
        SDL_GamepadAxis::RIGHT_TRIGGER => "righttrigger",
        _ => return None,
    })
}

/// Correspondance de la manette (SDL_GetGamepadBindings), la première pour chaque élément.
///
/// # Safety
/// `pad` est une manette ouverte, sur le fil de SDL.
unsafe fn bindings(pad: *mut SDL_Gamepad) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = Vec::new();
    let mut count = 0;
    let list = SDL_GetGamepadBindings(pad, &mut count);
    if list.is_null() {
        return out;
    }
    for i in 0..count.max(0) as usize {
        let b = &**list.add(i);
        let key = match b.output_type {
            SDL_GamepadBindingType::BUTTON => button_key(b.output.button),
            SDL_GamepadBindingType::AXIS => axis_key(b.output.axis.axis),
            _ => None,
        };
        let input = match b.input_type {
            SDL_GamepadBindingType::BUTTON => Some(format!("button:{}", b.input.button)),
            SDL_GamepadBindingType::AXIS => Some(format!("axis:{}", b.input.axis.axis)),
            SDL_GamepadBindingType::HAT => {
                let direction = match b.input.hat.hat_mask {
                    1 => "up",
                    2 => "right",
                    4 => "down",
                    8 => "left",
                    _ => "",
                };
                (!direction.is_empty()).then(|| format!("hat:{},direction:{direction}", b.input.hat.hat))
            }
            _ => None,
        };
        if let (Some(key), Some(input)) = (key, input) {
            if !out.iter().any(|(k, _)| *k == key) {
                out.push((key, input));
            }
        }
    }
    sdl3_sys::stdinc::SDL_free(list.cast());
    out
}

pub fn connected() -> Vec<PadInfo> {
    let mut pads: Vec<PadInfo> = PADS.lock_or_recover().values().cloned().collect();
    pads.sort_by_key(|p| p.order);
    pads
}

/// Programme sans interface (Steam Deck) : relevé ponctuel des manettes
/// branchées, sans fil de lecture, juste avant de lancer un jeu.
#[cfg(not(feature = "gui"))]
pub fn snapshot() -> Vec<PadInfo> {
    let mut pads = Vec::new();
    // SAFETY : SDL initialisé, lu puis refermé sur ce seul fil ; pointeurs vérifiés.
    unsafe {
        // Pas d'accès exclusif aux manettes (HIDAPI) : le jeu doit les lire ensuite.
        SDL_SetHint(SDL_HINT_JOYSTICK_HIDAPI, c"0".as_ptr());
        if !SDL_InitSubSystem(SDL_INIT_GAMEPAD) {
            tracing::warn!("manettes indisponibles: {:?}", text(sdl3_sys::error::SDL_GetError()));
            return pads;
        }
        let mut count = 0;
        let ids = SDL_GetGamepads(&mut count);
        if !ids.is_null() {
            for i in 0..count.max(0) as usize {
                if let Some((pad, info)) = open(*ids.add(i), i as u64) {
                    SDL_CloseGamepad(pad);
                    pads.push(info);
                }
            }
            sdl3_sys::stdinc::SDL_free(ids.cast());
        }
        SDL_QuitSubSystem(SDL_INIT_GAMEPAD);
    }
    pads
}

/// Famille de la manette, d'après le fabricant puis le nom.
fn layout(vendor: Option<u16>, name: &str) -> &'static str {
    let name = name.to_ascii_lowercase();
    match vendor {
        Some(0x054c) => return "playstation",
        Some(0x057e) => return "nintendo",
        Some(0x045e) | Some(0x28de) => return "xbox",
        _ => {}
    }
    // « Wireless Controller » tout court : nom des manettes Sony.
    if ["xbox", "x-box", "xinput", "steam deck", "steam virtual"].iter().any(|k| name.contains(k)) {
        "xbox"
    } else if name == "wireless controller" || ["dualsense", "dualshock", "playstation", "ps4", "ps5"].iter().any(|k| name.contains(k)) {
        "playstation"
    } else if ["nintendo", "pro controller", "joy-con", "switch"].iter().any(|k| name.contains(k)) {
        "nintendo"
    } else {
        "generic"
    }
}

/// Le GUID SDL porte, en octet 14, le pilote qui lit la manette : `x` pour XInput.
fn is_xinput(guid: &SDL_GUID) -> bool {
    guid.data[14] == b'x'
}

fn guid_string(guid: SDL_GUID) -> String {
    let mut buf = [0 as c_char; 33];
    // SAFETY : tampon de 33 octets, la taille demandée par SDL.
    unsafe { SDL_GUIDToString(guid, buf.as_mut_ptr(), buf.len() as i32) };
    text(buf.as_ptr()).unwrap_or_default()
}

fn text(p: *const c_char) -> Option<String> {
    // SAFETY : chaîne terminée par un zéro, fournie par SDL, ou nulle.
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()).filter(|s| !s.is_empty())
}

/// Ouvre la manette et relève son identité.
fn open(id: SDL_JoystickID, order: u64) -> Option<(*mut SDL_Gamepad, PadInfo)> {
    // SAFETY : appels SDL sur le fil qui l'a initialisé ; pointeur vérifié.
    unsafe {
        let pad = SDL_OpenGamepad(id);
        if pad.is_null() {
            return None;
        }
        let guid = SDL_GetGamepadGUIDForID(id);
        let name = text(SDL_GetGamepadName(pad)).unwrap_or_else(|| "Manette".into());
        let joystick = text(sdl3_sys::joystick::SDL_GetJoystickName(SDL_GetGamepadJoystick(pad))).unwrap_or_else(|| name.clone());
        let vendor = SDL_GetGamepadVendor(pad);
        let product = SDL_GetGamepadProduct(pad);
        let layout = match SDL_GetGamepadType(pad) {
            SDL_GamepadType::XBOX360 | SDL_GamepadType::XBOXONE => "xbox",
            SDL_GamepadType::PS3 | SDL_GamepadType::PS4 | SDL_GamepadType::PS5 => "playstation",
            SDL_GamepadType::NINTENDO_SWITCH_PRO
            | SDL_GamepadType::NINTENDO_SWITCH_JOYCON_LEFT
            | SDL_GamepadType::NINTENDO_SWITCH_JOYCON_RIGHT
            | SDL_GamepadType::NINTENDO_SWITCH_JOYCON_PAIR
            | SDL_GamepadType::GAMECUBE => "nintendo",
            _ => layout((vendor != 0).then_some(vendor), &name),
        };
        let xinput = if is_xinput(&guid) {
            u8::try_from(SDL_GetGamepadPlayerIndex(pad)).ok().filter(|i| *i < 4)
        } else {
            None
        };
        let guid_text = guid_string(guid);
        let serial = text(SDL_GetGamepadSerial(pad));
        let path = text(SDL_GetGamepadPath(pad));
        let place = serial
            .clone()
            .or_else(|| path.clone())
            .or_else(|| xinput.map(|i| format!("xinput{i}")))
            .unwrap_or_default();
        let info = PadInfo {
            pad: id.0 as usize,
            name,
            joystick,
            layout,
            key: format!("{guid_text}/{place}"),
            guid: guid_text,
            vendor,
            product,
            xinput,
            serial,
            order,
            bindings: bindings(pad),
            axes: sdl3_sys::joystick::SDL_GetNumJoystickAxes(SDL_GetGamepadJoystick(pad)).max(0),
            path,
        };
        Some((pad, info))
    }
}

fn button_name(b: i32) -> Option<&'static str> {
    Some(match SDL_GamepadButton(b) {
        SDL_GamepadButton::SOUTH => "south",
        SDL_GamepadButton::EAST => "east",
        SDL_GamepadButton::WEST => "west",
        SDL_GamepadButton::NORTH => "north",
        SDL_GamepadButton::LEFT_SHOULDER => "lb",
        SDL_GamepadButton::RIGHT_SHOULDER => "rb",
        SDL_GamepadButton::BACK => "select",
        SDL_GamepadButton::START => "start",
        SDL_GamepadButton::GUIDE => "mode",
        SDL_GamepadButton::LEFT_STICK => "ls",
        SDL_GamepadButton::RIGHT_STICK => "rs",
        SDL_GamepadButton::DPAD_UP => "up",
        SDL_GamepadButton::DPAD_DOWN => "down",
        SDL_GamepadButton::DPAD_LEFT => "left",
        SDL_GamepadButton::DPAD_RIGHT => "right",
        _ => return None,
    })
}

/// Lecture des manettes ouverte : manettes SDL en cours et dernières valeurs envoyées.
#[cfg(feature = "gui")]
struct Session {
    open: BTreeMap<u32, *mut SDL_Gamepad>,
    sent: BTreeMap<(usize, &'static str), f32>,
    triggers: BTreeMap<(usize, &'static str), bool>,
    /// Pendant une partie : rien vers l'interface hors du menu en jeu.
    watch: bool,
    /// Pendant une partie : manettes recopiées en manettes Xbox (virtual_pad.rs).
    copy: bool,
    /// Boutons Select et Start enfoncés, par manette.
    held: BTreeMap<usize, (bool, bool)>,
    layouts: BTreeMap<usize, &'static str>,
    combo_since: Option<Instant>,
    /// Menu déjà ouvert pour cet appui (il faut relâcher pour recommencer).
    combo_fired: bool,
    /// Familles des manettes envoyées à l'interface depuis l'ouverture du menu.
    layouts_sent: bool,
}

#[cfg(feature = "gui")]
impl Session {
    fn start(watch: bool, copy: bool) -> Option<Session> {
        // SAFETY : réglages et initialisation sur le fil des manettes.
        unsafe {
            // Lire la manette même quand la fenêtre n'a pas le focus (moteur web
            // dans un autre processus sous Windows).
            SDL_SetHint(SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS, c"1".as_ptr());
            // Ne pas changer les voyants des manettes PlayStation et Xbox.
            SDL_SetHint(SDL_HINT_JOYSTICK_HIDAPI_PS5_PLAYER_LED, c"0".as_ptr());
            SDL_SetHint(SDL_HINT_JOYSTICK_HIDAPI_XBOX_ONE_HOME_LED, c"0".as_ptr());
            // Pendant une partie, pas d'accès exclusif aux manettes (HIDAPI), sauf pour les recopier.
            SDL_SetHint(SDL_HINT_JOYSTICK_HIDAPI, if watch && !copy { c"0".as_ptr() } else { c"1".as_ptr() });
            if !SDL_InitSubSystem(SDL_INIT_GAMEPAD) {
                tracing::warn!("manettes indisponibles: {:?}", text(sdl3_sys::error::SDL_GetError()));
                return None;
            }
        }
        Some(Session {
            open: BTreeMap::new(),
            sent: BTreeMap::new(),
            triggers: BTreeMap::new(),
            watch,
            copy,
            held: BTreeMap::new(),
            layouts: BTreeMap::new(),
            combo_since: None,
            combo_fired: false,
            layouts_sent: false,
        })
    }

    /// Referme les manettes et SDL.
    fn close(&mut self) {
        // SAFETY : manettes ouvertes par cette session, fermées une seule fois.
        unsafe {
            for (_, pad) in std::mem::take(&mut self.open) {
                SDL_CloseGamepad(pad);
            }
            SDL_QuitSubSystem(SDL_INIT_GAMEPAD);
        }
    }

    fn stop(mut self, app: &AppHandle) {
        self.close();
        if self.watch {
            return;
        }
        let old = std::mem::take(&mut *PADS.lock_or_recover());
        for pad in old.keys() {
            let _ = app.emit(EVENT, PadEvent::Disconnected { pad: *pad });
        }
    }

    fn handle(&mut self, app: &AppHandle, ev: &SDL_Event, order: &mut u64) {
        // SAFETY : le champ lu correspond au type de l'évènement.
        let kind = SDL_EventType(unsafe { ev.r#type });
        let out = match kind {
            SDL_EventType::GAMEPAD_ADDED => {
                let id = unsafe { ev.gdevice.which };
                if self.open.contains_key(&id.0) {
                    return;
                }
                *order += 1;
                let Some((handle, info)) = open(id, *order) else { return };
                self.open.insert(id.0, handle);
                if self.watch {
                    #[cfg(windows)]
                    if self.copy {
                        crate::virtual_pad::attach(id.0, &info);
                    }
                    self.layouts.insert(info.pad, info.layout);
                    self.layouts_sent = false;
                    return;
                }
                tracing::info!("manette « {} » ({}, {}{})", info.name, info.layout, info.guid,
                    info.xinput.map(|i| format!(", XInput {i}")).unwrap_or_default());
                PADS.lock_or_recover().insert(info.pad, info.clone());
                Some(PadEvent::Connected(info))
            }
            SDL_EventType::GAMEPAD_REMOVED => {
                let id = unsafe { ev.gdevice.which };
                if let Some(handle) = self.open.remove(&id.0) {
                    // SAFETY : manette ouverte par cette session.
                    unsafe { SDL_CloseGamepad(handle) };
                }
                let pad = id.0 as usize;
                self.sent.retain(|(p, _), _| *p != pad);
                if self.watch {
                    #[cfg(windows)]
                    crate::virtual_pad::detach(id.0);
                    self.held.remove(&pad);
                    self.layouts.remove(&pad);
                    return;
                }
                PADS.lock_or_recover().remove(&pad);
                Some(PadEvent::Disconnected { pad })
            }
            SDL_EventType::GAMEPAD_BUTTON_DOWN | SDL_EventType::GAMEPAD_BUTTON_UP => {
                let b = unsafe { ev.gbutton };
                button_name(b.button as i32).map(|button| PadEvent::Button { pad: b.which.0 as usize, button, pressed: b.down })
            }
            SDL_EventType::GAMEPAD_AXIS_MOTION => {
                let a = unsafe { ev.gaxis };
                let pad = a.which.0 as usize;
                let raw = a.value as f32 / 32767.0;
                match SDL_GamepadAxis(a.axis as i32) {
                    // Gâchettes : vues comme des boutons.
                    SDL_GamepadAxis::LEFT_TRIGGER | SDL_GamepadAxis::RIGHT_TRIGGER => {
                        let button = if SDL_GamepadAxis(a.axis as i32) == SDL_GamepadAxis::LEFT_TRIGGER { "lt" } else { "rt" };
                        let pressed = raw > 0.4;
                        let before = self.triggers.insert((pad, button), pressed).unwrap_or(false);
                        (pressed != before).then_some(PadEvent::Button { pad, button, pressed })
                    }
                    axis => {
                        let name = match axis {
                            SDL_GamepadAxis::LEFTX => "lx",
                            SDL_GamepadAxis::LEFTY => "ly",
                            SDL_GamepadAxis::RIGHTX => "rx",
                            SDL_GamepadAxis::RIGHTY => "ry",
                            _ => return,
                        };
                        let value = if raw.abs() < 0.24 { 0.0 } else { (raw.clamp(-1.0, 1.0) * 20.0).round() / 20.0 };
                        let last = self.sent.insert((pad, name), value).unwrap_or(0.0);
                        (value != last).then_some(PadEvent::Axis { pad, axis: name, value })
                    }
                }
            }
            _ => None,
        };
        let Some(out) = out else { return };
        if self.watch {
            if let PadEvent::Button { pad, button: b @ ("select" | "start"), pressed } = out {
                // Photo du jeu dès le premier des deux boutons : le jeu n'a pas encore réagi.
                if pressed && !MENU.load(Ordering::Relaxed) && !self.held.values().any(|&(select, start)| select || start) {
                    crate::ingame::pre_shot();
                }
                let h = self.held.entry(pad).or_default();
                if b == "select" {
                    h.0 = pressed
                } else {
                    h.1 = pressed
                }
                // Relâchés sans ouvrir le menu : la photo ne sert à rien.
                if !MENU.load(Ordering::Relaxed) && !self.held.values().any(|&(select, start)| select || start) {
                    crate::ingame::drop_shot();
                }
            }
            if !MENU.load(Ordering::Relaxed) {
                self.layouts_sent = false;
                return;
            }
            // Menu en jeu : seule sa colonne reçoit la manette (le launcher ne bouge pas).
            if !self.layouts_sent {
                self.layouts_sent = true;
                for (&pad, &layout) in &self.layouts {
                    let _ = app.emit_to(crate::ingame::LABEL, EVENT, PadEvent::Layout { pad, layout });
                }
            }
            let _ = app.emit_to(crate::ingame::LABEL, EVENT, out);
            return;
        }
        let _ = app.emit(EVENT, out);
    }

    /// Recopie l'état de chaque manette dans sa manette Xbox virtuelle, et lui rend sa vibration.
    #[cfg(windows)]
    fn copy_pads(&self) {
        let menu = MENU.load(Ordering::Relaxed);
        for (&id, &pad) in &self.open {
            // SAFETY : manette ouverte par cette session, sur son fil.
            if let Some((large, small)) = crate::virtual_pad::update(id, menu, |s| unsafe { source_value(pad, s) }) {
                // Durée maximale de SDL : le jeu dit lui-même quand arrêter.
                unsafe { SDL_RumbleGamepad(pad, u16::from(large) * 257, u16::from(small) * 257, 0xffff) };
            }
        }
    }

    /// Pendant une partie : Select + Start maintenus ouvrent le menu en jeu.
    fn check_combo(&mut self, app: &AppHandle) {
        if !self.held.values().any(|&(select, start)| select && start) {
            self.combo_since = None;
            self.combo_fired = false;
            return;
        }
        let since = *self.combo_since.get_or_insert_with(Instant::now);
        if !self.combo_fired && since.elapsed() >= MENU_HOLD {
            self.combo_fired = true;
            if !MENU.load(Ordering::Relaxed) {
                crate::ingame::open(app);
            }
        }
    }
}

/// Valeur (0 à 1) d'une source de la page « Contrôles » (`south`, `lt`, `lx-`…).
///
/// # Safety
/// `pad` est une manette ouverte, sur le fil de SDL.
#[cfg(all(windows, feature = "gui"))]
unsafe fn source_value(pad: *mut SDL_Gamepad, source: &str) -> f32 {
    let axis = |a| f32::from(SDL_GetGamepadAxis(pad, a)) / 32767.0;
    match source {
        "lt" => axis(SDL_GamepadAxis::LEFT_TRIGGER),
        "rt" => axis(SDL_GamepadAxis::RIGHT_TRIGGER),
        "lx-" => -axis(SDL_GamepadAxis::LEFTX),
        "lx+" => axis(SDL_GamepadAxis::LEFTX),
        "ly-" => -axis(SDL_GamepadAxis::LEFTY),
        "ly+" => axis(SDL_GamepadAxis::LEFTY),
        "rx-" => -axis(SDL_GamepadAxis::RIGHTX),
        "rx+" => axis(SDL_GamepadAxis::RIGHTX),
        "ry-" => -axis(SDL_GamepadAxis::RIGHTY),
        "ry+" => axis(SDL_GamepadAxis::RIGHTY),
        _ => (0..SDL_GamepadButton::COUNT.0).find(|b| button_name(*b) == Some(source)).map_or(0.0, |b| f32::from(u8::from(SDL_GetGamepadButton(pad, SDL_GamepadButton(b))))),
    }
}

/// Démarre la lecture des manettes sur un fil dédié (SDL veut un seul fil).
#[cfg(feature = "gui")]
pub fn start(app: AppHandle) {
    std::thread::Builder::new()
        .name("manettes".into())
        .spawn(move || {
            let mut session: Option<Session> = None;
            let mut order = 0u64;
            loop {
                let playing = GAMES.load(Ordering::Relaxed) > 0;
                #[cfg(windows)]
                let copy = playing && crate::virtual_pad::active();
                #[cfg(not(windows))]
                let copy = false;
                // Début ou fin de partie : SDL rouvert dans l'autre mode.
                let rescan = RESCAN.swap(false, Ordering::Relaxed);
                if rescan || session.as_ref().is_some_and(|s| (s.watch, s.copy) != (playing, copy)) {
                    if let Some(s) = session.take() {
                        s.stop(&app);
                    }
                }
                if session.is_none() {
                    session = Session::start(playing, copy);
                    if session.is_none() {
                        std::thread::sleep(Duration::from_secs(5));
                        continue;
                    }
                }
                let s = session.as_mut().unwrap();
                let mut ev = SDL_Event::default();
                // SAFETY : évènement écrit par SDL sur ce fil.
                if unsafe { SDL_WaitEventTimeout(&mut ev, if s.copy { 10 } else if s.watch { 100 } else { 250 }) } {
                    s.handle(&app, &ev, &mut order);
                    // Tout ce qui est arrivé ensemble, avant de recopier la manette une seule fois.
                    while s.copy && unsafe { SDL_PollEvent(&mut ev) } {
                        s.handle(&app, &ev, &mut order);
                    }
                }
                #[cfg(windows)]
                if s.copy {
                    s.copy_pads();
                }
                if s.watch {
                    s.check_combo(&app);
                }
            }
        })
        .expect("fil des manettes");
}

#[cfg(test)]
pub mod tests {
    use super::{layout, PadInfo};

    /// Manette inventée, pour les essais.
    pub fn info(name: &str, layout: &'static str) -> PadInfo {
        PadInfo {
            pad: 1,
            name: name.into(),
            joystick: name.into(),
            layout,
            key: format!("{name}/1"),
            guid: name.into(),
            vendor: 0,
            product: 0,
            xinput: None,
            serial: None,
            order: 1,
            bindings: Vec::new(),
            axes: 6,
            path: None,
        }
    }

    #[test]
    fn layouts() {
        assert_eq!(layout(Some(0x054c), "Wireless Controller"), "playstation");
        assert_eq!(layout(Some(0x057e), "Pro Controller"), "nintendo");
        assert_eq!(layout(None, "Xbox Wireless Controller"), "xbox");
        assert_eq!(layout(None, "DualSense Wireless Controller"), "playstation");
        assert_eq!(layout(Some(0x1234), "HHL GCU 1"), "generic");
    }

    /// Une manette PlayStation (fausse, donnée par ViGEmBus) lue par SDL comme pendant une partie
    /// arrive aux jeux en manette Xbox (cargo test -- --ignored playstation_pad_becomes_xbox --nocapture).
    #[test]
    #[ignore]
    #[cfg(all(windows, feature = "gui"))]
    fn playstation_pad_becomes_xbox() {
        use super::*;
        #[link(name = "xinput9_1_0")]
        extern "system" {
            fn XInputGetState(index: u32, state: *mut [u8; 16]) -> u32;
        }
        let xinput = || (0..4).filter_map(|i| { let mut s = [0u8; 16]; (unsafe { XInputGetState(i, &mut s) } == 0).then_some(s) }).collect::<Vec<_>>();
        let before = xinput().len();
        let mut ds4 = vigem_client::DualShock4Wired::new(vigem_client::Client::connect().unwrap(), vigem_client::TargetId::DUALSHOCK4_WIRED);
        ds4.plugin().unwrap();
        ds4.wait_ready().unwrap();
        crate::virtual_pad::prepare(&Default::default(), &[]);
        let mut s = Session::start(true, true).expect("SDL");
        let (mut ev, mut order, mut pads) = (SDL_Event::default(), 0, Vec::new());
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            // Croix, stick gauche à droite, gâchette L2 à fond.
            let _ = ds4.update(&vigem_client::DS4Report { thumb_lx: 0xff, thumb_ly: 0x80, thumb_rx: 0x80, thumb_ry: 0x80, buttons: 0x8 | 0x20, special: 0, trigger_l: 0xff, trigger_r: 0 });
            while unsafe { SDL_WaitEventTimeout(&mut ev, 10) } {
                if SDL_EventType(unsafe { ev.r#type }) == SDL_EventType::GAMEPAD_ADDED {
                    let id = unsafe { ev.gdevice.which };
                    order += 1;
                    let Some((handle, info)) = open(id, order) else { continue };
                    println!("{} ({}, XInput {:?})", info.name, info.layout, info.xinput);
                    pads.push(info.layout);
                    s.open.insert(id.0, handle);
                    crate::virtual_pad::attach(id.0, &info);
                }
                if Instant::now() > until {
                    break;
                }
                s.copy_pads();
            }
        }
        let seen = xinput();
        println!("XInput : {seen:?}");
        crate::virtual_pad::stop();
        assert!(pads.contains(&"playstation"));
        // Une par manette autre que Xbox, celles du PC comprises : la virtuelle ne se recopie pas elle-même.
        assert_eq!(seen.len(), before + pads.iter().filter(|l| **l != "xbox").count());
        assert!(seen.iter().any(|s| s[5] & 0x10 != 0 && s[6] == 255 && i16::from_le_bytes([s[8], s[9]]) > 32000));
    }

    /// Manette PlayStation (fausse, donnée par ViGEmBus) et manettes branchées, avec HidHide : cachées
    /// pendant 12 s alors que leur fréquence était mesurée,
    /// toujours lues par le launcher, puis rendues. À regarder depuis un autre programme
    /// (cargo test -- --ignored pad_is_hidden_from_games --nocapture, dans la session Windows du joueur).
    #[test]
    #[ignore]
    #[cfg(all(windows, feature = "gui"))]
    fn pad_is_hidden_from_games() {
        use super::*;
        let dir = std::env::temp_dir().join(format!("farfa-hidhide-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        crate::hidhide::init(&dir);
        let mut ds4 = vigem_client::DualShock4Wired::new(vigem_client::Client::connect().unwrap(), vigem_client::TargetId::DUALSHOCK4_WIRED);
        ds4.plugin().unwrap();
        ds4.wait_ready().unwrap();
        crate::pad_rate::recent();
        // Lecture par SDL pendant `secs` ; rend les manettes ouvertes et le nombre d'états reçus.
        let mut stick = 0u8;
        let mut read = |secs: u64, copy: bool| {
            let mut s = Session::start(copy, copy).expect("SDL");
            let (mut ev, mut order, mut pads) = (SDL_Event::default(), 0, Vec::new());
            let until = Instant::now() + Duration::from_secs(secs);
            while Instant::now() < until {
                if unsafe { SDL_WaitEventTimeout(&mut ev, 10) } && SDL_EventType(unsafe { ev.r#type }) == SDL_EventType::GAMEPAD_ADDED {
                    let id = unsafe { ev.gdevice.which };
                    order += 1;
                    if let Some((handle, info)) = open(id, order) {
                        s.open.insert(id.0, handle);
                        if copy {
                            crate::virtual_pad::attach(id.0, &info);
                        }
                        pads.push(info);
                    }
                }
                s.copy_pads();
                // Un stick qui bouge : la manette envoie un état à chaque fois.
                stick = stick.wrapping_add(1);
                let _ = ds4.update(&vigem_client::DS4Report { thumb_lx: stick, thumb_ly: 0x80, thumb_rx: 0x80, thumb_ry: 0x80, buttons: 0x8, special: 0, trigger_l: 0, trigger_r: 0 });
            }
            s.close();
            pads
        };
        let before = read(4, false);
        println!("fréquence : {:?}", crate::pad_rate::recent());
        crate::virtual_pad::prepare(&Default::default(), &before);
        println!("CACHEE");
        let during = read(12, true);
        assert_eq!(crate::pad_rate::recent(), Some(Vec::new()));
        crate::virtual_pad::stop();
        println!("RENDUE");
        let names = |l: &[PadInfo]| l.iter().filter(|p| crate::virtual_pad::eligible(p)).map(|p| p.name.clone()).collect::<Vec<_>>();
        println!("lues par le launcher : avant {:?}, cachées {:?}", names(&before), names(&during));
        assert!(!names(&before).is_empty());
        assert_eq!(names(&before), names(&during));
        assert!(!dir.join("manettes-cachees.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Liste les manettes vues par SDL pendant 3 s (cargo test -- --ignored sdl_pads --nocapture).
    #[test]
    #[ignore]
    #[cfg(feature = "gui")] // `Session` n'existe qu'avec l'interface (tests du moteur du Deck)
    fn sdl_pads() {
        use super::*;
        let s = Session::start(false, false).expect("SDL");
        let mut order = 0;
        let mut ev = SDL_Event::default();
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < until {
            if unsafe { SDL_WaitEventTimeout(&mut ev, 100) } && SDL_EventType(unsafe { ev.r#type }) == SDL_EventType::GAMEPAD_ADDED {
                let id = unsafe { ev.gdevice.which };
                order += 1;
                if let Some((_, info)) = open(id, order) {
                    println!("{info:?}");
                }
            }
        }
        drop(s);
    }
}
