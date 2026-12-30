//! Attribution des manettes aux joueurs, posée dans la configuration de
//! l'émulateur ou de la recomp juste avant le lancement.
//!
//! Le format vient de la ligne `manettes:` du catalogue de FarfaRomManager
//! (`dolphin`, `punes`…). Les manettes sont celles que voit SDL (gamepad.rs).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::buttons::{raw, wanted, Posed, Raw};
use crate::controls::PlayerBinds;
use crate::gamepad::PadInfo;
use crate::language::{expand, set_ini, set_ini_key};

/// Manette choisie pour un joueur, gardée dans l'état du jeu installé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerPad {
    /// Identifiant durable de la manette (voir `PadInfo::key`).
    pub key: String,
    /// Nom affiché quand elle n'est pas branchée.
    pub name: String,
}

/// Nombre de joueurs attribués. Par défaut, tous ceux que le format sait attribuer ; la fiche
/// peut en demander moins avec `joueurs=N` (`manettes: dolphin | joueurs=2`, écart E11), jamais
/// plus : le code de chaque format ne connaît que ses ports. 0 : format inconnu.
pub fn ports(format: &str) -> usize {
    let max = max_ports(format_name(format));
    match params(format).iter().find(|(k, _)| k == "joueurs").and_then(|(_, v)| v.parse::<usize>().ok()) {
        Some(wanted) => wanted.min(max),
        None => max,
    }
}

/// Nombre de joueurs qu'un format sait attribuer (0 : format inconnu).
fn max_ports(name: &str) -> usize {
    match name {
        "dolphin" | "punes" | "aurora" | "recharged" | "eden" => 4,
        "snes9x" | "duckstation" | "pcsx2" => 2,
        "mgba" | "ppsspp" | "melonds" | "azahar" => 1,
        _ => 0,
    }
}

fn format_name(format: &str) -> &str {
    format.split('|').next().unwrap_or("").trim()
}

/// Réglages après le nom : `aurora | windows={documents}/X | linux={appdata}/Y`.
fn params(format: &str) -> Vec<(String, String)> {
    format
        .split('|')
        .skip(1)
        .filter_map(|p| p.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
        .collect()
}

/// Réglage pour ce système (`windows=`, `linux=`), sinon commun (`dir=`).
fn param_here<'a>(params: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let system = crate::language::current_system();
    params.iter().find(|(k, _)| k == system).or_else(|| params.iter().find(|(k, _)| k == name)).map(|(_, v)| v.as_str())
}

/// Manette de chaque port. Sans attribution enregistrée : ordre de branchement.
/// Une manette absente laisse sa case vide, sans faire remonter les suivantes.
pub fn resolve(players: &[Option<PlayerPad>], pads: &[PadInfo], ports: usize) -> Vec<Option<PadInfo>> {
    if players.iter().all(Option::is_none) {
        return pads.iter().take(ports).cloned().map(Some).collect();
    }
    let mut free: Vec<&PadInfo> = pads.iter().collect();
    let mut out: Vec<Option<PadInfo>> = vec![None; players.len().min(ports)];
    // D'abord la manette exacte, puis une du même modèle (autre prise, autre emplacement XInput).
    for same_model in [false, true] {
        for (i, wanted) in players.iter().take(ports).enumerate() {
            let Some(wanted) = wanted else { continue };
            if out[i].is_some() {
                continue;
            }
            let guid = wanted.key.split('/').next().unwrap_or("");
            if let Some(at) = free.iter().position(|p| if same_model { p.guid == guid } else { p.key == wanted.key }) {
                out[i] = Some(free.remove(at).clone());
            }
        }
    }
    out
}

/// Joueurs au clavier et à la souris : ceux qui l'ont choisi, sinon (aucun choix enregistré)
/// le joueur 1 quand aucune manette n'est branchée.
pub fn keyboard_ports(players: &[Option<PlayerPad>], pads: &[PadInfo], ports: usize) -> Vec<bool> {
    let mut out = vec![false; ports];
    if players.iter().all(Option::is_none) {
        if pads.is_empty() && ports > 0 {
            out[0] = true;
        }
        return out;
    }
    for (i, p) in players.iter().take(ports).enumerate() {
        out[i] = p.as_ref().is_some_and(|p| p.key == crate::controls::KEYBOARD);
    }
    out
}

/// Pose l'attribution pour ce format. `exe_dir` : dossier de l'exécutable. `binds` : boutons
/// réassignés de chaque joueur (page « Contrôles »), de la famille `layout` (buttons.rs).
pub fn apply(format: &str, players: &[Option<PlayerPad>], pads: &[PadInfo], exe_dir: &Path, layout: &str, binds: &[Option<PlayerBinds>]) -> Result<(), String> {
    let n = ports(format);
    let ports = resolve(players, pads, n);
    let keyboard = if format_name(format) == "dolphin" && crate::controls::keyboard_here() { keyboard_ports(players, pads, n) } else { Vec::new() };
    if ports.iter().all(Option::is_none) && !keyboard.contains(&true) {
        return Ok(()); // aucune manette : la configuration du joueur reste telle quelle
    }
    let mut posed = Posed::open(exe_dir);
    let mine = Mine { layout, binds, posed: &mut posed };
    let result = match format_name(format) {
        "dolphin" => dolphin::apply(&ports, &keyboard, mine, pads, exe_dir),
        "eden" => eden::apply(&ports, mine, pads, exe_dir),
        "punes" => punes::apply(&ports, mine, pads, exe_dir),
        "aurora" => aurora::apply(&ports, &params(format), exe_dir),
        "recharged" => recharged::apply(&ports, pads, exe_dir),
        "mgba" => mgba::apply(&ports, mine, exe_dir),
        "ppsspp" => ppsspp::apply(&ports, mine, exe_dir),
        "melonds" => melonds::apply(&ports, mine, pads, exe_dir),
        "azahar" => azahar::apply(&ports, mine, exe_dir),
        "snes9x" => snes9x::apply(&ports, mine, pads, exe_dir),
        "duckstation" => duckstation::apply(&ports, mine, pads, exe_dir),
        "pcsx2" => pcsx2::apply(&ports, mine, pads, exe_dir),
        other => Err(format!("format de manettes inconnu : {other}")),
    };
    // Recomps : rien à retenir, et leur dossier n'a pas à recevoir de carnet.
    if layout.is_empty() { result } else { result.and(posed.save()) }
}

/// Boutons réglés dans le launcher, et ce qu'ils remplacent. Chaque émulateur suit le même ordre :
/// remettre ce que le jeu d'avant avait changé, poser la manette, puis les boutons du joueur.
struct Mine<'a> {
    layout: &'a str,
    binds: &'a [Option<PlayerBinds>],
    posed: &'a mut Posed,
}

impl<'a> Mine<'a> {
    /// Boutons du joueur `i` (`None` : jamais réglés, la configuration de l'émulateur reste).
    fn player(&self, i: usize) -> Option<&'a PlayerBinds> {
        self.binds.get(i)?.as_ref()
    }

    /// Joueurs réglés dans le launcher et dont la manette est branchée.
    fn players<'p>(&self, ports: &'p [Option<PadInfo>]) -> Vec<(usize, &'p PadInfo, &'a PlayerBinds)> {
        ports.iter().enumerate().filter_map(|(i, p)| Some((i, p.as_ref()?, self.player(i)?))).collect()
    }
}

/// Pose les raccourcis de Dolphin (accéléré, états) du joueur 1, après [`apply`]. Launcher PC
/// seulement : le Deck a L4 et L5 (deck_buttons.rs).
#[cfg(feature = "gui")]
pub fn apply_hotkeys(format: &str, players: &[Option<PlayerPad>], pads: &[PadInfo], exe_dir: &Path, binds: &[Option<PlayerBinds>], gamecube: bool) -> Result<(), String> {
    if format_name(format) != "dolphin" {
        return Ok(());
    }
    let n = ports(format);
    let pad = resolve(players, pads, n).into_iter().next().flatten();
    let keyboard = crate::controls::keyboard_here() && keyboard_ports(players, pads, n).first() == Some(&true);
    if pad.is_none() && !keyboard {
        return Ok(());
    }
    dolphin::apply_hotkeys(pad.as_ref().filter(|_| !keyboard), binds.first().and_then(Option::as_ref), pads, exe_dir, gamecube)
}

pub(crate) fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

pub(crate) fn write(path: &Path, before: &str, after: &str) -> Result<(), String> {
    if before == after {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, after).map_err(|e| format!("{}: {e}", path.display()))
}

/// Fichier des manettes. Un chemin hors de l'émulateur (`{config}/dolphin-emu/…` sous Linux)
/// reste écrit à cet endroit : si la fiche a un `lien:` de ce dossier vers l'émulateur
/// (écart E20), posé avant les manettes (play.rs), l'écriture passe par le lien et arrive dans
/// le dossier de l'émulateur. Sans lien, rien ne change.
pub(crate) fn path_for(windows: &str, linux: &str, exe_dir: &Path) -> Result<PathBuf, String> {
    let rel = if cfg!(windows) { windows } else { linux };
    expand(rel, exe_dir).ok_or_else(|| format!("dossier introuvable : {rel}"))
}

/// Rang d'une manette parmi celles qui lui ressemblent (`same`), dans l'ordre
/// où SDL et les émulateurs les énumèrent.
fn rank(pad: &PadInfo, all: &[PadInfo], same: impl Fn(&PadInfo) -> bool) -> usize {
    all.iter().filter(|p| same(p) && p.pad < pad.pad).count()
}

/// Rang XInput : Dolphin et puNES numérotent les emplacements occupés, sans trou.
fn xinput_rank(slot: u8, all: &[PadInfo]) -> usize {
    all.iter().filter(|p| p.xinput.is_some_and(|s| s < slot)).count()
}

/// Remplace (ou ajoute) toute une section d'un fichier INI.
fn replace_section(text: &str, section: &str, body: &[String]) -> String {
    let header = format!("[{section}]");
    let mut out: Vec<String> = Vec::new();
    let mut lines = text.lines().peekable();
    let mut done = false;
    while let Some(line) = lines.next() {
        if line.trim() == header && !done {
            out.push(header.clone());
            out.extend(body.iter().cloned());
            while lines.peek().is_some_and(|l| !l.trim().starts_with('[')) {
                lines.next();
            }
            done = true;
        } else {
            out.push(line.to_string());
        }
    }
    if !done {
        out.push(header);
        out.extend(body.iter().cloned());
    }
    let mut s = out.join(if text.contains("\r\n") { "\r\n" } else { "\n" });
    s.push_str(if text.contains("\r\n") { "\r\n" } else { "\n" });
    s
}

fn ini_value<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut current = "";
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            current = &t[1..t.len() - 1];
        } else if current == section {
            if let Some((k, v)) = t.split_once('=') {
                if k.trim() == key {
                    return Some(v.trim());
                }
            }
        }
    }
    None
}

mod dolphin {
    use super::*;

    /// Nom du périphérique tel que Dolphin l'écrit (`XInput/0/Gamepad`, `SDL/0/PS5 Controller`).
    pub fn device(pad: &PadInfo, all: &[PadInfo]) -> String {
        match pad.xinput {
            Some(slot) if cfg!(windows) => format!("XInput/{}/Gamepad", xinput_rank(slot, all)),
            _ => format!("SDL/{}/{}", rank(pad, all, |p| p.name == pad.name && !(cfg!(windows) && p.xinput.is_some())), pad.name),
        }
    }

    /// Manette GameCube complète. Noms de boutons communs à XInput et SDL
    /// (Dolphin fait correspondre « Button A » au bouton du bas des manettes SDL).
    fn gc(device: &str) -> Vec<String> {
        [
            ("Device", device),
            ("Buttons/A", "`Button A`"),
            ("Buttons/B", "`Button B`"),
            ("Buttons/X", "`Button X`"),
            ("Buttons/Y", "`Button Y`"),
            ("Buttons/Z", "`Shoulder R`"),
            ("Buttons/Start", "Start"),
            ("Main Stick/Up", "`Left Y+`"),
            ("Main Stick/Down", "`Left Y-`"),
            ("Main Stick/Left", "`Left X-`"),
            ("Main Stick/Right", "`Left X+`"),
            ("Main Stick/Calibration", "100.00 141.42 100.00 141.42 100.00 141.42 100.00 141.42"),
            ("C-Stick/Up", "`Right Y+`"),
            ("C-Stick/Down", "`Right Y-`"),
            ("C-Stick/Left", "`Right X-`"),
            ("C-Stick/Right", "`Right X+`"),
            ("C-Stick/Calibration", "100.00 141.42 100.00 141.42 100.00 141.42 100.00 141.42"),
            ("Triggers/L", "`Trigger L`"),
            ("Triggers/R", "`Trigger R`"),
            ("Triggers/L-Analog", "`Trigger L`"),
            ("Triggers/R-Analog", "`Trigger R`"),
            ("D-Pad/Up", "`Pad N`"),
            ("D-Pad/Down", "`Pad S`"),
            ("D-Pad/Left", "`Pad W`"),
            ("D-Pad/Right", "`Pad E`"),
            ("Rumble/Motor", "`Motor L`|`Motor R`"),
        ]
        .iter()
        .map(|(k, v)| format!("{k} = {v}"))
        .collect()
    }

    /// Wiimote émulée tenue à l'horizontale (jeux de plateforme), sans extension.
    fn wiimote(device: &str) -> Vec<String> {
        [
            ("Device", device),
            ("Source", "1"),
            ("Buttons/A", "`Button B`"),
            ("Buttons/B", "`Shoulder R`"),
            ("Buttons/1", "`Button X`"),
            ("Buttons/2", "`Button A`"),
            ("Buttons/-", "Back"),
            ("Buttons/+", "Start"),
            ("Buttons/Home", "Guide"),
            ("D-Pad/Up", "`Pad N`"),
            ("D-Pad/Down", "`Pad S`"),
            ("D-Pad/Left", "`Pad W`"),
            ("D-Pad/Right", "`Pad E`"),
            ("IR/Up", "`Right Y+`"),
            ("IR/Down", "`Right Y-`"),
            ("IR/Left", "`Right X-`"),
            ("IR/Right", "`Right X+`"),
            ("Shake/X", "`Shoulder L`"),
            ("Shake/Y", "`Shoulder L`"),
            ("Shake/Z", "`Shoulder L`"),
            ("Options/Sideways Wiimote", "True"),
            ("Extension", "None"),
            ("Rumble/Motor", "`Motor L`|`Motor R`"),
        ]
        .iter()
        .map(|(k, v)| format!("{k} = {v}"))
        .collect()
    }

    /// Boutons réglés dans le launcher, posés un à un (les autres réglages de la section, faits
    /// dans Dolphin, restent). `keys` : au clavier et à la souris.
    fn set_binds(text: &str, section: &str, binds: Option<&PlayerBinds>, keys: bool) -> String {
        let mut text = text.to_string();
        for b in crate::controls::gc_buttons() {
            let chosen = binds.and_then(|p| if keys { p.keys.get(b.id) } else { p.pad.get(b.id) });
            let source = chosen.map(String::as_str).unwrap_or(if keys { b.keys } else { b.pad });
            let value = if keys { crate::controls::dolphin_keys(source) } else { crate::controls::dolphin_pad(source).map(str::to_string) };
            let Some(value) = value else { continue };
            for k in b.config {
                if ini_value(&text, section, k) != Some(value.as_str()) {
                    text = set_ini(&text, &format!("{section}.{k}"), &value);
                }
            }
        }
        text
    }

    /// Manette GameCube au clavier et à la souris (stick C à la souris).
    fn gc_keyboard() -> Vec<String> {
        let mut lines = vec![format!("Device = {}", crate::controls::dolphin_keyboard_device())];
        for b in crate::controls::gc_buttons() {
            if let Some(v) = crate::controls::dolphin_keys(b.keys) {
                lines.extend(b.config.iter().map(|k| format!("{k} = {v}")));
            }
        }
        lines
    }

    /// Dossier de réglages de Dolphin.
    fn config_dir(exe_dir: &Path) -> Result<PathBuf, String> {
        // Dolphin portable (portable.txt, aussi dans le .app sur Mac) : User/ à côté. Pas sous
        // Linux : l'AppImage ignore portable.txt (son exécutable est dans l'image) et lit
        // ~/.config/dolphin-emu, comme le dit la fiche. Écrire dans User/ y laissait Dolphin
        // avec sa configuration par défaut, au clavier (manette sans effet sur le Deck).
        if exe_dir.join("portable.txt").is_file() && !cfg!(target_os = "linux") {
            Ok(exe_dir.join("User").join("Config"))
        } else {
            path_for("{exedir}/User/Config", "{config}/dolphin-emu", exe_dir)
        }
    }

    /// Raccourcis par défaut de Dolphin (`HotkeyManager::LoadDefaults`). Sans Hotkeys.ini, Dolphin les
    /// a tous ; dès que le fichier existe, il n'a plus que ceux qui y sont : on les écrit tous.
    const HOTKEYS: &str = "\
General/Open = @(Ctrl+O)
General/Toggle Pause = F10
General/Stop = Escape
General/Toggle Fullscreen = @(Alt+Return)
General/Take Screenshot = F9
General/Open Achievements = @(Alt+A)
Emulation Speed/Disable Emulation Speed Limit = Tab
Stepping/Step Into = F11
Stepping/Step Over = @(Shift+F10)
Stepping/Step Out = @(Shift+F11)
Breakpoint/Toggle Breakpoint = @(Shift+F9)
Wii/Connect Wii Remote 1 = @(Alt+F5)
Wii/Connect Wii Remote 2 = @(Alt+F6)
Wii/Connect Wii Remote 3 = @(Alt+F7)
Wii/Connect Wii Remote 4 = @(Alt+F8)
Wii/Connect Balance Board = @(Alt+F9)
Other State Hotkeys/Undo Load State = F12
Other State Hotkeys/Undo Save State = @(Shift+F12)
GBA Core/Load ROM = @(`Ctrl`+`Shift`+`O`)
GBA Core/Unload ROM = @(`Ctrl`+`Shift`+`W`)
GBA Core/Reset = @(`Ctrl`+`Shift`+`R`)
GBA Volume/Volume Down = `KP_Subtract`
GBA Volume/Volume Up = `KP_Add`
GBA Volume/Volume Toggle Mute = `M`
GBA Window Size/1x = `KP_1`
GBA Window Size/2x = `KP_2`
GBA Window Size/3x = `KP_3`
GBA Window Size/4x = `KP_4`
USB Emulation Devices/Show Skylanders Portal = @(Ctrl+P)
USB Emulation Devices/Show Infinity Base = @(Ctrl+I)
";

    fn default_hotkeys() -> String {
        let mut text = format!("[Hotkeys]\nDevice = {}\n{HOTKEYS}", crate::controls::dolphin_keyboard_device());
        for i in 1..=8 {
            text += &format!("Load State/Load State Slot {i} = F{i}\nSave State/Save State Slot {i} = @(Shift+F{i})\n");
        }
        if cfg!(windows) {
            for (x11, dinput) in [("Escape", "ESCAPE"), ("Return", "RETURN"), ("= Tab", "= TAB"), ("KP_Subtract", "SUBTRACT"), ("KP_Add", "ADD"), ("KP_", "NUMPAD")] {
                text = text.replace(x11, dinput);
            }
        }
        text
    }

    /// Entrée d'un périphérique précis : marche quel que soit le `Device` de Hotkeys.ini.
    fn input(device: &str, expression: &str) -> String {
        format!("`{device}:{}`", expression.trim_matches('`'))
    }

    /// Hotkeys.ini avec les raccourcis du joueur 1. `pad` : sa manette (`None` : clavier et souris).
    /// `game` : GCPadNew.ini. Un raccourci changé dans Dolphin est gardé, sauf si le joueur a réglé ses
    /// boutons dans le launcher. `gamecube` faux (Wii) : ceux du launcher sont seulement retirés.
    pub(super) fn hotkeys(before: &str, game: &str, pad: Option<&str>, mine: Option<&PlayerBinds>, gamecube: bool) -> String {
        use crate::controls::{dolphin_keyboard_device, dolphin_keys, dolphin_pad, gc_buttons, gc_hotkeys};
        let kb = dolphin_keyboard_device();
        let defaults = default_hotkeys();
        let missing = !before.contains("[Hotkeys]");
        let mut text = if missing { defaults.clone() } else { before.to_string() };
        let mut changed = false;
        for b in gc_hotkeys() {
            let expression = |source: &str| if pad.is_some() { dolphin_pad(source).map(str::to_string) } else { dolphin_keys(source) };
            // Par défaut, jamais une touche qui sert déjà au jeu.
            let taken = |source: &str| {
                let e = expression(source);
                gc_buttons().iter().flat_map(|g| g.config).filter_map(|k| ini_value(game, "GCPad1", k)).any(|v| v.split('|').any(|x| Some(x.trim()) == e.as_deref()))
            };
            let chosen = mine.and_then(|p| if pad.is_some() { p.pad.get(b.id) } else { p.keys.get(b.id) }).map(String::as_str);
            let default = if pad.is_some() { b.pad } else { b.keys };
            let source = if !gamecube { "" } else { chosen.unwrap_or(if taken(default) { "" } else { default }) };
            // États : bouton maintenu 1 seconde, contre les appuis par accident.
            let press = |device: &str, e: &str| if b.id == "fast" { input(device, e) } else { format!("hold({}, 1)", input(device, e)) };
            for k in b.config {
                let plain = ini_value(&defaults, "Hotkeys", k).unwrap_or_default();
                // La touche de Dolphin au clavier reste, à côté de celle de la manette.
                let own = match plain.strip_prefix("@(").and_then(|p| p.strip_suffix(')')) {
                    Some(keys) => format!("@({})", keys.split('+').map(|x| input(kb, x)).collect::<Vec<_>>().join("+")),
                    None => input(kb, plain),
                };
                let value = match (pad, expression(source)) {
                    (Some(device), Some(e)) => format!("{own} | {}", press(device, &e)),
                    (None, Some(e)) => press(kb, &e),
                    (None, None) if gamecube && chosen.is_some() => String::new(),
                    _ => own.clone(),
                };
                let current = ini_value(&text, "Hotkeys", k);
                let ours = current.is_some_and(|c| c.contains(&format!("`{kb}:")));
                let untouched = current.is_none_or(|c| c.is_empty() || c == plain) || ours;
                let keep = current == Some(value.as_str())
                    || (!gamecube && !ours)
                    || (value == own && !ours && (mine.is_none() || current == Some(plain)))
                    || (!untouched && mine.is_none());
                if !keep {
                    text = set_ini(&text, &format!("Hotkeys.{k}"), &value);
                    changed = true;
                }
            }
        }
        if changed { text } else { before.to_string() }
    }

    pub fn apply_hotkeys(pad: Option<&PadInfo>, mine: Option<&PlayerBinds>, all: &[PadInfo], exe_dir: &Path, gamecube: bool) -> Result<(), String> {
        let dir = config_dir(exe_dir)?;
        let path = dir.join("Hotkeys.ini");
        let before = read(&path);
        let device = pad.map(|p| device(p, all));
        write(&path, &before, &hotkeys(&before, &read(&dir.join("GCPadNew.ini")), device.as_deref(), mine, gamecube))
    }

    pub fn apply(ports: &[Option<PadInfo>], keyboard: &[bool], mine: Mine, all: &[PadInfo], exe_dir: &Path) -> Result<(), String> {
        let dir = config_dir(exe_dir)?;
        let (gc_path, wii_path, main_path) = (dir.join("GCPadNew.ini"), dir.join("WiimoteNew.ini"), dir.join("Dolphin.ini"));
        let (gc_before, wii_before, main_before) = (read(&gc_path), read(&wii_path), read(&main_path));
        let mut gc_text = mine.posed.undo("GCPadNew.ini", &gc_before);
        let mut wii_text = mine.posed.undo("WiimoteNew.ini", &wii_before);
        let mut main_text = main_before.clone();
        for i in 0..4 {
            let (gc_section, wii_section) = (format!("GCPad{}", i + 1), format!("Wiimote{}", i + 1));
            if keyboard.get(i) == Some(&true) {
                let dev = crate::controls::dolphin_keyboard_device();
                if ini_value(&gc_text, &gc_section, "Device") != Some(dev) {
                    gc_text = replace_section(&gc_text, &gc_section, &gc_keyboard());
                }
                // Toujours les touches du launcher (préréglage, ou celles choisies).
                let keys = if mine.layout == "gc" { mine.player(i) } else { None };
                gc_text = set_binds(&gc_text, &gc_section, keys, true);
                main_text = set_ini(&main_text, &format!("Core.SIDevice{i}"), "6");
                if i > 0 && wii_text.contains(&format!("[{wii_section}]")) {
                    wii_text = set_ini(&wii_text, &format!("{wii_section}.Source"), "0");
                }
                continue;
            }
            match ports.get(i).cloned().flatten() {
                Some(pad) => {
                    let dev = device(&pad, all);
                    // Même manette qu'avant : les réglages faits dans Dolphin sont gardés.
                    if ini_value(&gc_text, &gc_section, "Device") != Some(dev.as_str()) {
                        gc_text = replace_section(&gc_text, &gc_section, &gc(&dev));
                    }
                    // Avant le carnet, les boutons réglés pour un jeu restaient pour tous les autres.
                    if mine.posed.first && mine.layout == "gc" && mine.player(i).is_some() {
                        gc_text = set_binds(&gc_text, &gc_section, None, false);
                    }
                    if ini_value(&wii_text, &wii_section, "Device") != Some(dev.as_str()) {
                        wii_text = replace_section(&wii_text, &wii_section, &wiimote(&dev));
                    } else {
                        wii_text = set_ini(&wii_text, &format!("{wii_section}.Source"), "1");
                    }
                    main_text = set_ini(&main_text, &format!("Core.SIDevice{i}"), "6");
                }
                // Joueur 1 sans manette : le clavier par défaut de Dolphin reste.
                None if i == 0 => {}
                None => {
                    main_text = set_ini(&main_text, &format!("Core.SIDevice{i}"), "0");
                    if wii_text.contains(&format!("[{wii_section}]")) {
                        wii_text = set_ini(&wii_text, &format!("{wii_section}.Source"), "0");
                    }
                }
            }
        }
        // Boutons réglés dans le launcher, pour la console de ce jeu.
        let (file, text) = if mine.layout == "wii" { ("WiimoteNew.ini", &mut wii_text) } else { ("GCPadNew.ini", &mut gc_text) };
        let base = text.clone();
        for (i, _, binds) in mine.players(ports) {
            if mine.layout == "wii" {
                for (key, value) in wanted("wii", binds, |s| crate::controls::dolphin_pad(s).map(str::to_string)) {
                    *text = set_ini(text, &format!("Wiimote{}.{key}", i + 1), &value);
                }
            } else {
                *text = set_binds(text, &format!("GCPad{}", i + 1), Some(binds), false);
            }
        }
        mine.posed.record(file, &base, text);
        // Steam Deck (moteur sans interface) : sous gamescope, Dolphin ne voit pas toujours sa
        // fenêtre comme active et ignore alors la manette ; le jeu est seul à l'écran.
        #[cfg(not(feature = "gui"))]
        {
            main_text = set_ini(&main_text, "Input.BackgroundInput", "True");
        }
        write(&gc_path, &gc_before, &gc_text)?;
        write(&wii_path, &wii_before, &wii_text)?;
        write(&main_path, &main_before, &main_text)
    }
}

/// Eden et ses dérivés (Eglantine) : `user/config/qt-config.ini` en mode portable,
/// section [Controls], une entrée par bouton comme les écrit Eden quand on choisit
/// la manette dans ses réglages (SDL 3, comme le launcher).
mod eden {
    use super::*;

    /// Bouton Switch → élément de la manette SDL (disposition par position :
    /// A à droite, B en bas), comme `GetDefaultButtonBinding` d'Eden.
    const BUTTONS: [(&str, &str); 22] = [
        ("a", "east"),
        ("b", "south"),
        ("x", "north"),
        ("y", "west"),
        ("lstick", "leftstick"),
        ("rstick", "rightstick"),
        ("l", "leftshoulder"),
        ("r", "rightshoulder"),
        ("zl", "lefttrigger"),
        ("zr", "righttrigger"),
        ("plus", "start"),
        ("minus", "back"),
        ("dleft", "dpleft"),
        ("dup", "dpup"),
        ("dright", "dpright"),
        ("ddown", "dpdown"),
        ("slleft", "leftshoulder"),
        ("srleft", "rightshoulder"),
        ("home", "guide"),
        ("screenshot", "misc1"),
        ("slright", "leftshoulder"),
        ("srright", "rightshoulder"),
    ];

    /// GUID tel qu'Eden l'écrit : celui de SDL sans la somme du nom (octets 2 et 3).
    pub fn guid(pad: &PadInfo) -> String {
        let g = pad.guid.to_ascii_lowercase();
        if g.len() == 32 {
            format!("{}0000{}", &g[..4], &g[8..])
        } else {
            g
        }
    }

    fn source(pad: &PadInfo, all: &[PadInfo]) -> String {
        let g = guid(pad);
        format!("port:{},guid:{g}", rank(pad, all, |p| guid(p) == g))
    }

    fn input<'a>(pad: &'a PadInfo, element: &str) -> Option<&'a str> {
        pad.bindings.iter().find(|(k, _)| *k == element).map(|(_, v)| v.as_str())
    }

    fn axis(pad: &PadInfo, element: &str) -> Option<String> {
        input(pad, element)?.strip_prefix("axis:").map(str::to_string)
    }

    /// Adaptateur GameCube (Nintendo WUP-028, ou manette qui l'imite comme la GC Ultimate
    /// en mode GC) : Citron et Eden le lisent eux-mêmes (`engine:gcpad`), pas par SDL.
    pub fn is_gc_adapter(pad: &PadInfo) -> bool {
        let g = pad.guid.to_ascii_lowercase();
        g.len() == 32 && &g[8..12] == "7e05" && &g[16..20] == "3703"
    }

    /// Association de l'émulateur pour une manette GameCube (type 5), sur le port de
    /// l'adaptateur : celle que Citron écrit quand on la règle à la main.
    pub fn gc_entries(port: usize, player: usize) -> Vec<(String, String)> {
        let b = |n: u32| format!("\"engine:gcpad,port:{port},button:{n}\"");
        let trigger = |n: u32, axis: u32| format!("\"engine:gcpad,port:{port},button:{n},direction:+,axis:{axis},threshold:0.500000,range:1.900000\"");
        let stick = |x: u32, y: u32| format!("\"engine:gcpad,port:{port},axis_x:{x},axis_y:{y},deadzone:0.100000,range:0.700000\"");
        let empty = || "[empty]".to_string();
        [
            ("button_a", b(256)),
            ("button_b", b(512)),
            ("button_x", b(1024)),
            ("button_y", b(2048)),
            ("button_lstick", empty()),
            ("button_rstick", empty()),
            ("button_l", empty()),
            ("button_r", b(16)),
            ("button_zl", trigger(64, 4)),
            ("button_zr", trigger(32, 5)),
            ("button_plus", b(4096)),
            ("button_minus", empty()),
            ("button_dleft", b(1)),
            ("button_dup", b(8)),
            ("button_dright", b(2)),
            ("button_ddown", b(4)),
            ("button_slleft", b(64)),
            ("button_srleft", b(32)),
            ("button_home", empty()),
            ("button_screenshot", empty()),
            ("button_slright", b(64)),
            ("button_srright", b(32)),
            ("lstick", stick(0, 1)),
            ("rstick", stick(2, 3)),
        ]
        .into_iter()
        .map(|(k, v)| (format!("player_{player}_{k}"), v))
        .collect()
    }

    pub fn entries(pad: &PadInfo, all: &[PadInfo], player: usize) -> Vec<(String, String)> {
        if is_gc_adapter(pad) {
            return gc_entries(rank(pad, all, is_gc_adapter), player);
        }
        let src = source(pad, all);
        let mut out = Vec::new();
        for (switch, element) in BUTTONS {
            let value = match input(pad, element) {
                // Gâchette analogique : appuyée à mi-course.
                Some(i) if i.starts_with("axis:") => format!("\"engine:sdl,{src},{i},threshold:0.500000,invert:+\""),
                Some(i) => format!("\"engine:sdl,{src},{i}\""),
                None => "\"\"".to_string(),
            };
            out.push((format!("player_{player}_button_{switch}"), value));
        }
        for (stick, x, y) in [("lstick", "leftx", "lefty"), ("rstick", "rightx", "righty")] {
            let value = match (axis(pad, x), axis(pad, y)) {
                (Some(ax), Some(ay)) => format!(
                    "\"engine:sdl,{src},axis_x:{ax},axis_y:{ay},offset_x:0.000000,offset_y:0.000000,invert_x:+,invert_y:+,deadzone:0.150000\""
                ),
                _ => "\"\"".to_string(),
            };
            out.push((format!("player_{player}_{stick}"), value));
        }
        out
    }

    /// Bouton de la Switch lu sur cette source : bouton, croix, gâchette ou sens d'un stick.
    fn button(pad: &PadInfo, src: &str, source: &str) -> Option<String> {
        Some(match raw(pad, source)? {
            Raw::Button(n) => format!("\"engine:sdl,{src},button:{n}\""),
            Raw::Hat(h, d) => format!("\"engine:sdl,{src},hat:{h},direction:{d}\""),
            Raw::Axis { axis, positive, .. } => format!("\"engine:sdl,{src},axis:{axis},threshold:0.500000,invert:{}\"", if positive { '+' } else { '-' }),
        })
    }

    pub fn apply(ports: &[Option<PadInfo>], mine: Mine, all: &[PadInfo], exe_dir: &Path) -> Result<(), String> {
        let path = path_for("{exedir}/user/config/qt-config.ini", "{exedir}/user/config/qt-config.ini", exe_dir)?;
        let before = read(&path);
        let mut text = mine.posed.undo("qt-config.ini", &before);
        for i in 0..8 {
            let connected = format!("Controls.player_{i}_connected");
            match ports.get(i).cloned().flatten() {
                Some(pad) => {
                    let gc = is_gc_adapter(&pad);
                    // Même manette au même port qu'avant : les réglages faits dans Eden restent.
                    let wanted = if gc { format!("engine:gcpad,port:{}", rank(&pad, all, is_gc_adapter)) } else { source(&pad, all) };
                    let same = ini_value(&text, "Controls", &format!("player_{i}_button_a"))
                        .is_some_and(|v| wanted.split(',').all(|part| v.split([',', '"']).any(|p| p == part)));
                    if !same {
                        for (key, value) in entries(&pad, all, i) {
                            text = set_ini(&text, &format!("Controls.{key}\\default"), "false");
                            text = set_ini(&text, &format!("Controls.{key}"), &value);
                        }
                        tracing::info!("manettes : joueur {} sur « {} » ({wanted})", i + 1, pad.name);
                    }
                    // Type de manette : GameCube (5) pour l'adaptateur, Pro Controller (0) sinon.
                    let kind = format!("Controls.player_{i}_type");
                    let current = ini_value(&text, "Controls", &format!("player_{i}_type"));
                    let new_kind = match (gc, current) {
                        (true, c) if c != Some("5") => Some("5"),
                        (false, Some("5")) => Some("0"),
                        _ => None,
                    };
                    if let Some(k) = new_kind {
                        text = set_ini(&text, &format!("{kind}\\default"), "false");
                        text = set_ini(&text, &kind, k);
                    }
                    text = set_ini(&text, &format!("{connected}\\default"), "false");
                    text = set_ini(&text, &connected, "true");
                }
                // Joueur 1 sans manette : le clavier d'Eden reste.
                None if i == 0 => {}
                None => {
                    if ini_value(&text, "Controls", &format!("player_{i}_connected")).is_some_and(|v| v == "true") {
                        text = set_ini(&text, &format!("{connected}\\default"), "false");
                        text = set_ini(&text, &connected, "false");
                    }
                }
            }
        }
        let base = text.clone();
        for (i, pad, binds) in mine.players(ports) {
            // Lue par l'émulateur, sans SDL : elle garde ses boutons d'origine.
            if is_gc_adapter(pad) {
                continue;
            }
            let src = source(pad, all);
            for (key, value) in wanted(mine.layout, binds, |s| button(pad, &src, s)) {
                text = set_ini(&text, &format!("Controls.player_{i}_{key}\\default"), "false");
                text = set_ini(&text, &format!("Controls.player_{i}_{key}"), &value);
            }
        }
        mine.posed.record("qt-config.ini", &base, &text);
        write(&path, &before, &text)
    }
}

/// DuckStation (PS1) : `settings.ini` à côté de l'exécutable (mode portable),
/// sections [Pad1] et [Pad2], comme les écrit son association automatique.
mod duckstation {
    use super::*;

    /// Appareil tel que DuckStation le nomme : GUID et numéro de série quand la
    /// manette en a un (PlayStation, Bluetooth), sinon son numéro de joueur SDL
    /// (l'emplacement XInput, puis les numéros libres dans l'ordre d'arrivée).
    pub fn device(pad: &PadInfo, all: &[PadInfo]) -> String {
        if let Some(serial) = pad.serial.as_deref().filter(|s| !s.is_empty()) {
            return if serial.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                format!("SDL-{}-{serial}", pad.guid)
            } else {
                let hex: String = serial.bytes().map(|b| format!("{b:02x}")).collect();
                format!("SDL-SB-{}-{hex}", pad.guid)
            };
        }
        format!("SDL-{}", sdl_player(pad, all))
    }

    /// Numéro de joueur SDL : l'emplacement XInput, sinon les numéros libres dans
    /// l'ordre d'arrivée (comme SDL l'attribue, et DuckStation et PCSX2 après lui).
    pub fn sdl_player(pad: &PadInfo, all: &[PadInfo]) -> usize {
        if let Some(slot) = pad.xinput {
            return usize::from(slot);
        }
        let taken: Vec<usize> = all.iter().filter_map(|p| p.xinput.map(usize::from)).collect();
        let n = rank(pad, all, |p| p.xinput.is_none());
        (0..).filter(|i| !taken.contains(i)).nth(n).unwrap_or(n)
    }

    /// Nom d'une source dans DuckStation et PCSX2, qui ne nomment pas pareil les quatre boutons
    /// de façade (`face` : bas, droite, gauche, haut).
    pub fn input(source: &str, face: [&str; 4]) -> Option<String> {
        let name = match source {
            "south" => face[0],
            "east" => face[1],
            "west" => face[2],
            "north" => face[3],
            "lb" => "LeftShoulder",
            "rb" => "RightShoulder",
            "lt" => "+LeftTrigger",
            "rt" => "+RightTrigger",
            "select" => "Back",
            "start" => "Start",
            "mode" => "Guide",
            "ls" => "LeftStick",
            "rs" => "RightStick",
            "up" => "DPadUp",
            "down" => "DPadDown",
            "left" => "DPadLeft",
            "right" => "DPadRight",
            "lx-" => "-LeftX",
            "lx+" => "+LeftX",
            "ly-" => "-LeftY",
            "ly+" => "+LeftY",
            "rx-" => "-RightX",
            "rx+" => "+RightX",
            "ry-" => "-RightY",
            "ry+" => "+RightY",
            _ => return None,
        };
        Some(name.to_string())
    }

    pub fn section(device: &str) -> Vec<String> {
        let mut out = vec!["Type = AnalogController".to_string()];
        for (key, input) in [
            ("Up", "DPadUp"),
            ("Right", "DPadRight"),
            ("Down", "DPadDown"),
            ("Left", "DPadLeft"),
            ("Triangle", "Y"),
            ("Circle", "B"),
            ("Cross", "A"),
            ("Square", "X"),
            ("Select", "Back"),
            ("Start", "Start"),
            ("L1", "LeftShoulder"),
            ("R1", "RightShoulder"),
            ("L2", "+LeftTrigger"),
            ("R2", "+RightTrigger"),
            ("L3", "LeftStick"),
            ("R3", "RightStick"),
            ("LLeft", "-LeftX"),
            ("LRight", "+LeftX"),
            ("LDown", "+LeftY"),
            ("LUp", "-LeftY"),
            ("RLeft", "-RightX"),
            ("RRight", "+RightX"),
            ("RDown", "+RightY"),
            ("RUp", "-RightY"),
            ("Analog", "Guide"),
            ("SmallMotor", "SmallMotor"),
            ("LargeMotor", "LargeMotor"),
        ] {
            out.push(format!("{key} = {device}/{input}"));
        }
        out
    }

    pub fn apply(ports: &[Option<PadInfo>], mine: Mine, all: &[PadInfo], exe_dir: &Path) -> Result<(), String> {
        let path = path_for("{exedir}/settings.ini", "{exedir}/settings.ini", exe_dir)?;
        let before = read(&path);
        let mut text = mine.posed.undo("settings.ini", &before);
        for i in 0..2 {
            let section_name = format!("Pad{}", i + 1);
            match ports.get(i).cloned().flatten() {
                Some(pad) => {
                    let dev = device(&pad, all);
                    // Même manette qu'avant : les réglages faits dans DuckStation restent.
                    let same = ini_value(&text, &section_name, "Cross").is_some_and(|v| v.split(" & ").any(|b| b == format!("{dev}/A")));
                    if !same {
                        text = replace_section(&text, &section_name, &section(&dev));
                    }
                }
                // Joueur 1 sans manette : le clavier par défaut de DuckStation reste.
                None if i == 0 => {}
                None => {
                    if ini_value(&text, &section_name, "Type").is_some_and(|t| t != "None") {
                        text = set_ini(&text, &format!("{section_name}.Type"), "None");
                    }
                }
            }
        }
        let base = text.clone();
        for (i, pad, binds) in mine.players(ports) {
            let dev = device(pad, all);
            for (key, value) in wanted(mine.layout, binds, |s| input(s, ["A", "B", "X", "Y"])) {
                text = set_ini(&text, &format!("Pad{}.{key}", i + 1), &format!("{dev}/{value}"));
            }
        }
        mine.posed.record("settings.ini", &base, &text);
        write(&path, &before, &text)
    }
}

/// PCSX2 (PS2) : `PCSX2/inis/PCSX2.ini` à côté de l'exécutable (mode portable),
/// sections [Pad1] et [Pad2] en manette DualShock 2, comme son association automatique.
mod pcsx2 {
    use super::*;

    pub fn section(device: &str) -> Vec<String> {
        let mut out = vec!["Type = DualShock2".to_string()];
        for (key, input) in [
            ("Up", "DPadUp"),
            ("Right", "DPadRight"),
            ("Down", "DPadDown"),
            ("Left", "DPadLeft"),
            ("Triangle", "FaceNorth"),
            ("Circle", "FaceEast"),
            ("Cross", "FaceSouth"),
            ("Square", "FaceWest"),
            ("Select", "Back"),
            ("Start", "Start"),
            ("L1", "LeftShoulder"),
            ("L2", "+LeftTrigger"),
            ("R1", "RightShoulder"),
            ("R2", "+RightTrigger"),
            ("L3", "LeftStick"),
            ("R3", "RightStick"),
            ("Analog", "Guide"),
            ("LUp", "-LeftY"),
            ("LRight", "+LeftX"),
            ("LDown", "+LeftY"),
            ("LLeft", "-LeftX"),
            ("RUp", "-RightY"),
            ("RRight", "+RightX"),
            ("RDown", "+RightY"),
            ("RLeft", "-RightX"),
            ("LargeMotor", "LargeMotor"),
            ("SmallMotor", "SmallMotor"),
        ] {
            out.push(format!("{key} = {device}/{input}"));
        }
        out
    }

    pub fn apply(ports: &[Option<PadInfo>], mine: Mine, all: &[PadInfo], exe_dir: &Path) -> Result<(), String> {
        let path = path_for("{exedir}/PCSX2/inis/PCSX2.ini", "{exedir}/PCSX2/inis/PCSX2.ini", exe_dir)?;
        let before = read(&path);
        let mut text = mine.posed.undo("PCSX2.ini", &before);
        for i in 0..2 {
            let section_name = format!("Pad{}", i + 1);
            match ports.get(i).cloned().flatten() {
                Some(pad) => {
                    let dev = format!("SDL-{}", super::duckstation::sdl_player(&pad, all));
                    // Même manette qu'avant : les réglages faits dans PCSX2 restent.
                    let same = ini_value(&text, &section_name, "Cross").is_some_and(|v| v.split(" & ").any(|b| b == format!("{dev}/FaceSouth")));
                    if !same {
                        text = replace_section(&text, &section_name, &section(&dev));
                    }
                }
                // Joueur 1 sans manette : le clavier par défaut de PCSX2 reste.
                None if i == 0 => {}
                None => {
                    if ini_value(&text, &section_name, "Type").is_some_and(|t| t != "None") {
                        text = set_ini(&text, &format!("{section_name}.Type"), "None");
                    }
                }
            }
        }
        let base = text.clone();
        for (i, pad, binds) in mine.players(ports) {
            let dev = format!("SDL-{}", super::duckstation::sdl_player(pad, all));
            for (key, value) in wanted(mine.layout, binds, |s| super::duckstation::input(s, ["FaceSouth", "FaceEast", "FaceWest", "FaceNorth"])) {
                text = set_ini(&text, &format!("Pad{}.{key}", i + 1), &format!("{dev}/{value}"));
            }
        }
        mine.posed.record("PCSX2.ini", &base, &text);
        write(&path, &before, &text)
    }
}

/// Azahar (3DS) : `user/config/qt-config.ini` à côté de l'exécutable (mode portable), profil
/// de manettes en cours (`[Controls] profiles\N\…`), comme son association automatique.
///
/// Azahar lit les manettes avec l'API « GameController » de SDL2 : les boutons y portent le
/// même numéro sur toutes les manettes. La 3DS n'a qu'un joueur : le profil écoute toutes les
/// manettes (`maptype:all`), ce qui évite de dépendre du GUID, que SDL2 (Azahar) et SDL3
/// (le launcher) n'écrivent pas toujours pareil. A et B à leur place sur la manette (A à
/// droite), comme sur la console.
mod azahar {
    use super::*;

    const ALL: &str = "engine:sdl,api:controller,maptype:all";

    pub fn entries() -> Vec<(&'static str, String)> {
        let button = |n: u8| format!("\"{ALL},button:{n}\"");
        let trigger = |n: u8| format!("\"{ALL},axis:{n},direction:+,threshold:0.500000\"");
        let stick = |x: u8, y: u8| format!("\"{ALL},axis_x:{x},axis_y:{y},deadzone:0.100000\"");
        // Numéros SDL2 : A 0, B 1, X 2, Y 3, Back 4, Guide 5, Start 6, LB 9, RB 10, croix 11 à 14.
        vec![
            ("button_a", button(1)),
            ("button_b", button(0)),
            ("button_x", button(3)),
            ("button_y", button(2)),
            ("button_up", button(11)),
            ("button_down", button(12)),
            ("button_left", button(13)),
            ("button_right", button(14)),
            ("button_l", button(9)),
            ("button_r", button(10)),
            ("button_start", button(6)),
            ("button_select", button(4)),
            ("button_zl", trigger(4)),
            ("button_zr", trigger(5)),
            ("button_home", button(5)),
            ("circle_pad", stick(0, 1)),
            ("c_stick", stick(2, 3)),
        ]
    }

    /// Source de la manette : mêmes numéros que ci-dessus.
    fn input(source: &str) -> Option<String> {
        let button = match source {
            "south" => 0,
            "east" => 1,
            "west" => 2,
            "north" => 3,
            "select" => 4,
            "mode" => 5,
            "start" => 6,
            "ls" => 7,
            "rs" => 8,
            "lb" => 9,
            "rb" => 10,
            "up" => 11,
            "down" => 12,
            "left" => 13,
            "right" => 14,
            _ => {
                let (axis, sign) = match source {
                    "lt" => (4, '+'),
                    "rt" => (5, '+'),
                    _ => (["lx", "ly", "rx", "ry"].iter().position(|a| source.strip_prefix(a).is_some_and(|s| s == "-" || s == "+"))?, source.chars().last()?),
                };
                return Some(format!("\"{ALL},axis:{axis},direction:{sign},threshold:{}0.500000\"", if sign == '-' { "-" } else { "" }));
            }
        };
        Some(format!("\"{ALL},button:{button}\""))
    }

    pub fn apply(ports: &[Option<PadInfo>], mine: Mine, exe_dir: &Path) -> Result<(), String> {
        if ports.first().cloned().flatten().is_none() {
            return Ok(()); // joueur 1 sans manette : le clavier d'Azahar reste
        }
        let path = path_for("{exedir}/user/config/qt-config.ini", "{exedir}/user/config/qt-config.ini", exe_dir)?;
        let before = read(&path);
        let mut text = mine.posed.undo("qt-config.ini", &before);
        let index = ini_value(&text, "Controls", "profile").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0) + 1;
        let prefix = format!("profiles\\{index}\\");
        // Déjà sur une manette (posée par le launcher ou réglée dans Azahar) : rien ne change.
        if !ini_value(&text, "Controls", &format!("{prefix}button_a")).is_some_and(|v| v.contains("engine:sdl")) {
            for (key, value) in entries() {
                text = set_ini(&text, &format!("Controls.{prefix}{key}\\default"), "false");
                text = set_ini(&text, &format!("Controls.{prefix}{key}"), &value);
            }
            text = set_ini(&text, &format!("Controls.{prefix}input_maptype\\default"), "false");
            text = set_ini(&text, &format!("Controls.{prefix}input_maptype"), "0");
            if ini_value(&text, "Controls", "profiles\\size").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0) < index {
                text = set_ini(&text, "Controls.profiles\\size", &index.to_string());
            }
            tracing::info!("manettes : Azahar sur toutes les manettes (profil {index})");
        }
        let base = text.clone();
        for (key, value) in mine.player(0).map(|b| wanted(mine.layout, b, input)).unwrap_or_default() {
            text = set_ini(&text, &format!("Controls.{prefix}{key}\\default"), "false");
            text = set_ini(&text, &format!("Controls.{prefix}{key}"), &value);
        }
        mine.posed.record("qt-config.ini", &base, &text);
        write(&path, &before, &text)
    }
}

mod punes {
    use super::*;

    /// Identifiant puNES d'une manette sous Linux : bus, fabricant, produit et
    /// version tirés du GUID SDL, mêlés au numéro unique (js_guid_create de puNES).
    #[cfg_attr(windows, allow(dead_code))]
    pub fn linux_guid(pad: &PadInfo) -> Option<String> {
        let g: Vec<u8> = (0..16).map(|i| u8::from_str_radix(pad.guid.get(i * 2..i * 2 + 2)?, 16).ok()).collect::<Option<_>>()?;
        let word = |i: usize| u16::from_le_bytes([g[i], g[i + 1]]);
        let (bus, vendor, product, version) = (word(0), word(4), word(8), word(12));
        if vendor == 0 || product == 0 {
            return None;
        }
        let words = [
            bus.wrapping_sub(500),
            0u16.wrapping_sub(100),
            vendor,
            vendor.wrapping_sub(200),
            product,
            product.wrapping_sub(300),
            version,
            version.wrapping_sub(400),
        ];
        let mut bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        if let Some(uniq) = pad.key.split_once('/').map(|(_, u)| u).filter(|u| !u.starts_with('/') && !u.is_empty()) {
            let mut idx = 0;
            for c in uniq.bytes() {
                bytes[4 + idx] ^= c;
                idx = if idx >= 11 { 0 } else { idx + 1 };
            }
        }
        let w: Vec<u16> = bytes.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some(format!("{{{:04X}{:04X}-{:04X}-{:04X}-{:04X}-{:04X}{:04X}{:04X}}}", w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7]))
    }

    /// Identifiant puNES sous Windows : l'instance DirectInput de la manette.
    #[cfg(windows)]
    fn windows_guid(pad: &PadInfo, all: &[PadInfo]) -> Option<String> {
        let devices = super::dinput::devices();
        let xinput_ids: Vec<(u16, u16)> = all.iter().filter(|p| p.xinput.is_some()).map(|p| (p.vendor, p.product)).collect();
        let is_xinput = |d: &super::dinput::Device| xinput_ids.contains(&(d.vendor, d.product)) || d.name.to_ascii_lowercase().contains("xbox");
        let found = match pad.xinput {
            // puNES donne les emplacements XInput occupés, dans l'ordre, à ses manettes XInput.
            Some(slot) => devices.iter().filter(|d| is_xinput(d)).nth(xinput_rank(slot, all)),
            None => {
                let n = rank(pad, all, |p| p.xinput.is_none() && p.vendor == pad.vendor && p.product == pad.product);
                devices.iter().filter(|d| !is_xinput(d) && d.vendor == pad.vendor && d.product == pad.product).nth(n)
            }
        };
        found.map(|d| d.guid.clone())
    }

    fn guid(pad: &PadInfo, all: &[PadInfo]) -> Option<String> {
        #[cfg(windows)]
        return windows_guid(pad, all);
        #[cfg(not(windows))]
        {
            let _ = all;
            linux_guid(pad)
        }
    }

    /// Nom d'une source dans puNES : codes evdev du noyau sous Linux, qui ne range pas pareil les
    /// boutons gauche et haut des manettes Xbox et des autres ; XInput ou DirectInput sous Windows.
    fn input(pad: &PadInfo, source: &str) -> Option<String> {
        // Axes des sticks et de la croix : communs à tous.
        let direct = cfg!(windows) && pad.xinput.is_none();
        let axis = |name: &str, positive: bool| Some(format!("{name} {}", if positive { "PLS" } else { "MIN" }));
        match source {
            "lx-" | "lx+" => return axis("AXS X", source.ends_with('+')),
            "ly-" | "ly+" => return axis("AXS Y", source.ends_with('+')),
            "rx-" | "rx+" => return axis(if direct { "AXS Z" } else { "AXS RX" }, source.ends_with('+')),
            "ry-" | "ry+" => return axis(if direct { "AXS RZ" } else { "AXS RY" }, source.ends_with('+')),
            "left" | "right" if !cfg!(windows) || direct => return axis("HAT0X", source == "right"),
            "up" | "down" if !cfg!(windows) || direct => return axis("HAT0Y", source == "down"),
            "lt" if !direct && pad.layout != "nintendo" => return axis("AXS Z", true),
            "rt" if !direct && pad.layout != "nintendo" => return axis("AXS RZ", true),
            _ => {}
        }
        if direct {
            return super::snes9x::winmm_button(pad.layout, match source {
                "lb" => "leftshoulder",
                "rb" => "rightshoulder",
                "select" => "back",
                "ls" => "leftstick",
                "rs" => "rightstick",
                s => s,
            }).map(|n| format!("BTN{:02}", n + 1));
        }
        let xbox = cfg!(windows) || matches!(pad.layout, "xbox" | "generic");
        let n = match source {
            "south" => 1,
            "east" => 2,
            "west" => if xbox { 4 } else { 5 },
            "north" => if xbox { 5 } else { 4 },
            "lb" => 7,
            "rb" => 8,
            "lt" => 9,
            "rt" => 10,
            "select" => 11,
            "start" => 12,
            "mode" => 13,
            "ls" => 14,
            "rs" => 15,
            "up" => 16,
            "down" => 17,
            "left" => 18,
            "right" => 19,
            _ => return None,
        };
        Some(format!("BTN{n:02}"))
    }

    pub fn apply(ports: &[Option<PadInfo>], mine: Mine, all: &[PadInfo], exe_dir: &Path) -> Result<(), String> {
        let path = path_for("{exedir}/input.cfg", "{config}/puNES/input.cfg", exe_dir)?;
        let before = read(&path);
        let mut text = before.clone();
        let mut players = 0;
        for i in 0..4 {
            let n = i + 1;
            let pad = ports.get(i).cloned().flatten();
            let id = pad.as_ref().and_then(|p| guid(p, all));
            if pad.is_some() && id.is_none() {
                tracing::warn!("puNES : manette du joueur {n} introuvable dans DirectInput");
            }
            if pad.is_some() {
                players = n;
            }
            text = set_ini(&text, &format!("port {n}.P{n}J GUID"), id.as_deref().unwrap_or("NULL"));
            // Les boutons sont dans un fichier par modèle de manette, pas par joueur.
            if let (Some(pad), Some(id)) = (&pad, &id) {
                let file = format!("jsc/{}.jsc", id.replace(['{', '}', '-'], ""));
                let path = path.with_file_name(&file);
                let before = read(&path);
                let base = mine.posed.undo(&file, &before);
                let mut jsc = base.clone();
                for (key, value) in mine.player(i).map(|b| wanted(mine.layout, b, |s| input(pad, s))).unwrap_or_default() {
                    jsc = set_ini(&jsc, &format!("standard controller.{key}"), &value);
                }
                mine.posed.record(&file, &base, &jsc);
                write(&path, &before, &jsc)?;
            }
            // Joueur 1 : toujours branché (clavier sinon).
            let on = pad.is_some() || i == 0;
            text = set_ini(&text, &format!("port {n}.controller {n}"), if on { "standard" } else { "disable" });
        }
        text = set_ini(&text, "system.controller mode", if players > 2 { "fourscore" } else { "nes" });
        write(&path, &before, &text)
    }
}

/// PPSSPP : ses touches de manette visent un emplacement XInput (appareils
/// 20 à 23 de `controls.ini`). On les place sur celui de la manette choisie.
mod ppsspp {
    use super::*;

    /// Remplace l'appareil XInput (`20-96` → `21-96`) dans chaque association.
    pub fn retarget(text: &str, slot: u8) -> String {
        let device = 20 + u32::from(slot);
        let lines: Vec<String> = text
            .lines()
            .map(|line| {
                let Some((key, values)) = line.split_once('=') else { return line.to_string() };
                let mapped: Vec<String> = values
                    .trim()
                    .split(',')
                    .map(|entry| {
                        // Une touche, ou une combinaison « a:b » : chaque partie a son appareil.
                        entry
                            .split(':')
                            .map(|part| match part.split_once('-') {
                                Some(("20" | "21" | "22" | "23", code)) => format!("{device}-{code}"),
                                _ => part.to_string(),
                            })
                            .collect::<Vec<_>>()
                            .join(":")
                    })
                    .collect();
                if values.trim().is_empty() {
                    line.to_string()
                } else {
                    format!("{} = {}", key.trim_end(), mapped.join(","))
                }
            })
            .collect();
        join_lines_like(lines, text)
    }

    /// Touches de PPSSPP au clavier (celles de sa première ouverture), pour un `controls.ini` pas
    /// encore écrit : dès que le fichier existe, une fonction qui n'y est pas n'a plus de touche.
    const KEYBOARD: &str = "\
[ControlMapping]
Up = 1-19
Down = 1-20
Left = 1-21
Right = 1-22
Circle = 1-52
Cross = 1-54
Square = 1-29
Triangle = 1-47
Start = 1-62
Select = 1-66
L = 1-45
R = 1-51
An.Up = 1-37
An.Down = 1-39
An.Left = 1-38
An.Right = 1-40
Analog limiter = 1-60
RapidFire = 1-59
Fast-forward = 1-61
Pause = 1-111,10-4
Rewind = 1-67
";

    /// Appareil et codes d'une source (`KeyCodes.h` ; axe : 4000 + 2 × axe, + 1 vers le négatif).
    /// Deux codes sous Linux : les versions récentes ont renuméroté stick droit et gâchettes.
    pub fn codes(pad: &PadInfo, source: &str) -> Vec<String> {
        let dpad = match source {
            "up" => Some(19),
            "down" => Some(20),
            "left" => Some(21),
            "right" => Some(22),
            _ => None,
        };
        let sdl = !cfg!(windows);
        let (device, codes): (u32, Vec<u32>) = match (pad.xinput, dpad) {
            (slot, Some(code)) => (slot.map_or(10, |s| 20 + u32::from(s)), vec![code]),
            // XInput : le haut des sticks est positif.
            (Some(slot), None) => (20 + u32::from(slot), match source {
                "south" => vec![96],
                "east" => vec![97],
                "west" => vec![99],
                "north" => vec![100],
                "lb" => vec![102],
                "rb" => vec![103],
                "ls" => vec![106],
                "rs" => vec![107],
                "start" => vec![108],
                "select" => vec![109],
                "lt" => vec![4034],
                "rt" => vec![4036],
                "lx+" => vec![4000],
                "lx-" => vec![4001],
                "ly-" => vec![4002],
                "ly+" => vec![4003],
                "rx+" => vec![4022],
                "rx-" => vec![4023],
                "ry-" => vec![4028],
                "ry+" => vec![4029],
                _ => vec![],
            }),
            (None, None) => (10, match source {
                "lx+" => vec![4000],
                "lx-" => vec![4001],
                "ly+" => vec![4002],
                "ly-" => vec![4003],
                "rx+" => if sdl { vec![4004, 4022] } else { vec![4022] },
                "rx-" => if sdl { vec![4005, 4023] } else { vec![4023] },
                "ry+" => if sdl { vec![4006, 4028] } else { vec![4028] },
                "ry-" => if sdl { vec![4007, 4029] } else { vec![4029] },
                "lt" if sdl => vec![4008, 4034],
                "rt" if sdl => vec![4010, 4036],
                "ls" if sdl => vec![106],
                "rs" if sdl => vec![107],
                // DirectInput : boutons dans l'ordre de la manette.
                _ if !sdl => super::snes9x::winmm_button(pad.layout, match source {
                    "lb" => "leftshoulder",
                    "rb" => "rightshoulder",
                    "select" => "back",
                    "ls" => "leftstick",
                    "rs" => "rightstick",
                    s => s,
                }).map(|n| 188 + u32::from(n)).into_iter().collect(),
                "north" => vec![188],
                "south" => vec![189],
                "east" => vec![190],
                "west" => vec![191],
                "rb" => vec![192],
                "lb" => vec![193],
                "select" => vec![196],
                "start" => vec![197],
                _ => vec![],
            }),
        };
        codes.into_iter().map(|c| format!("{device}-{c}")).collect()
    }

    /// Pose les boutons du joueur. Les touches du clavier restent ; un bouton choisi ici perd les
    /// autres fonctions que PPSSPP lui donnait (vitesse, pause…).
    pub fn pose(text: &str, pad: &PadInfo, layout: &str, mine: &PlayerBinds) -> String {
        const SECTION: &str = "ControlMapping";
        let on_pad = |entry: &str| entry.split_once('-').and_then(|(d, _)| d.parse::<u32>().ok()).is_some_and(|d| (10..=23).contains(&d));
        let list = |value: &str| value.split(',').map(str::trim).filter(|e| !e.is_empty()).map(str::to_string).collect::<Vec<_>>();
        let ours = wanted(layout, mine, |s| Some(codes(pad, s).join(",")).filter(|c| !c.is_empty()));
        let chosen: Vec<String> = mine.pad.values().flat_map(|s| codes(pad, s)).collect();
        let mut out = text.to_string();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=').map(|(k, v)| (k.trim(), v)) else { continue };
            let old = list(value);
            let kept: Vec<String> = old.iter().filter(|e| ours.iter().any(|(k, _)| *k == key) || !chosen.contains(e)).cloned().collect();
            if kept != old {
                out = set_ini_key(&out, Some(SECTION), key, &kept.join(","));
            }
        }
        for (key, value) in ours {
            let mut all = list(ini_value(&out, SECTION, key).unwrap_or_default());
            all.retain(|e| !on_pad(e));
            all.push(value);
            out = set_ini_key(&out, Some(SECTION), key, &all.join(","));
        }
        out
    }

    pub fn apply(ports: &[Option<PadInfo>], mine: Mine, exe_dir: &Path) -> Result<(), String> {
        let Some(Some(pad)) = ports.first() else { return Ok(()) };
        let path = path_for("{exedir}/memstick/PSP/SYSTEM/controls.ini", "{config}/ppsspp/PSP/SYSTEM/controls.ini", exe_dir)?;
        let file = read(&path);
        // Le fichier de PPSSPP commence par une marque d'ordre des octets, qui cacherait sa section.
        let (mark, before) = file.strip_prefix('\u{feff}').map_or(("", file.as_str()), |rest| ("\u{feff}", rest));
        let mut text = mine.posed.undo("controls.ini", before);
        if text.is_empty() {
            // Pas encore de fichier : PPSSPP l'écrit à sa première fermeture.
            if mine.player(0).is_none() {
                return Ok(());
            }
            text = pose(KEYBOARD, pad, "psp", &PlayerBinds::default());
        }
        // Manette hors XInput (PlayStation, Switch) : PPSSPP la lit déjà par ses autres voies.
        if let Some(slot) = pad.xinput {
            text = retarget(&text, slot);
        }
        if let Some(binds) = mine.player(0) {
            let base = text.clone();
            text = pose(&base, pad, mine.layout, binds);
            mine.posed.record("controls.ini", &base, &text);
        }
        write(&path, &file, &format!("{mark}{text}"))
    }
}

/// Steam Deck : PPSSPP n'a pas de touche pour ses états. F2 (sauver) et F4 (charger) s'ajoutent à
/// ce que le joueur y a mis. Pas encore de fichier : PPSSPP écrit d'abord le sien.
#[cfg_attr(any(feature = "gui", not(target_os = "linux")), allow(dead_code))]
pub(crate) fn ppsspp_state_keys(exe_dir: &Path) -> Result<(), String> {
    let path = path_for("{exedir}/memstick/PSP/SYSTEM/controls.ini", "{config}/ppsspp/PSP/SYSTEM/controls.ini", exe_dir)?;
    let file = read(&path);
    if file.is_empty() {
        return Ok(());
    }
    write(&path, &file, &with_state_keys(&file))
}

fn with_state_keys(file: &str) -> String {
    let (mark, text) = file.strip_prefix('\u{feff}').map_or(("", file), |rest| ("\u{feff}", rest));
    let mut out = text.to_string();
    for (name, code) in [("Save State", "1-132"), ("Load State", "1-134")] {
        let now = ini_value(&out, "ControlMapping", name).unwrap_or_default();
        if !now.split(',').any(|e| e.trim() == code) {
            let all = if now.is_empty() { code.to_string() } else { format!("{now},{code}") };
            out = set_ini_key(&out, Some("ControlMapping"), name, &all);
        }
    }
    format!("{mark}{out}")
}

fn join_lines_like(lines: Vec<String>, original: &str) -> String {
    let nl = if original.contains("\r\n") { "\r\n" } else { "\n" };
    let mut s = lines.join(nl);
    if original.ends_with('\n') {
        s.push_str(nl);
    }
    s
}

/// mGBA : ses réglages par défaut n'associent à une manette que le stick et la croix (0.10), ou
/// rien du tout (0.11). On y ajoute les boutons, aussi dans le profil de la manette (par nom).
mod mgba {
    use super::*;

    /// Numéros de boutons SDL 2 (API joystick, celle de mGBA 0.10) : manettes Xbox
    /// (XInput) d'un côté, manettes lues par HIDAPI (PlayStation, Switch) de l'autre.
    fn buttons(layout: &str) -> [(&'static str, &'static str); 6] {
        if layout == "xbox" || layout == "generic" {
            [("keyA", "1"), ("keyB", "0"), ("keyL", "4"), ("keyR", "5"), ("keySelect", "6"), ("keyStart", "7")]
        } else {
            [("keyA", "1"), ("keyB", "0"), ("keyL", "9"), ("keyR", "10"), ("keySelect", "4"), ("keyStart", "6")]
        }
    }

    const KEYS: [&str; 10] = ["A", "B", "Select", "Start", "Right", "Left", "Up", "Down", "R", "L"];

    /// mGBA 0.10 et avant : boutons bruts de la manette (section `SDLB`). Version inconnue : récent.
    fn is_old(exe_dir: &Path) -> bool {
        let version = exe_dir.ancestors().take(3).find_map(crate::install::state::read_state).and_then(|s| s.version);
        let number = version.as_deref().unwrap_or("").trim_start_matches('v').split('.').map(str::parse::<u32>).collect::<Vec<_>>();
        matches!(number[..], [Ok(0), Ok(minor), ..] if minor < 11)
    }

    /// mGBA 0.11 : numéros de l'API manette de SDL (`SDL_GamepadButton`, `SDL_GamepadAxis`), les
    /// mêmes pour toutes les manettes.
    fn gamepad(source: &str) -> Option<Raw<'static>> {
        let button = ["south", "east", "west", "north", "select", "mode", "start", "ls", "rs", "lb", "rb", "up", "down", "left", "right"];
        if let Some(n) = button.iter().position(|b| *b == source) {
            return Some(Raw::Button(n as i64));
        }
        let axis = |axis, positive, trigger| Some(Raw::Axis { axis, positive, trigger });
        match source {
            "lt" => return axis(4, true, true),
            "rt" => return axis(5, true, true),
            _ => {}
        }
        let (name, sign) = source.split_at_checked(2)?;
        let n = ["lx", "ly", "rx", "ry"].iter().position(|a| *a == name)? as i64;
        axis(n, sign == "+", false)
    }

    /// Entrée brute d'une source pour mGBA 0.10.
    fn joystick<'p>(pad: &'p PadInfo, source: &str) -> Option<Raw<'p>> {
        // SDL 2 : la croix des manettes lues par HIDAPI est faite de boutons.
        let hidapi = !matches!(pad.layout, "xbox" | "generic");
        match source {
            "up" if hidapi => Some(Raw::Button(11)),
            "down" if hidapi => Some(Raw::Button(12)),
            "left" if hidapi => Some(Raw::Button(13)),
            "right" if hidapi => Some(Raw::Button(14)),
            _ => raw(pad, source),
        }
    }

    /// Boutons du joueur dans une section. Une touche de la GBA a un bouton (`keyA`), mais la croix
    /// et les axes se lisent à l'envers : chaque sens dit quelle touche il fait (`hat0Up`).
    fn pose<'p>(text: &str, section: &str, layout: &str, mine: &PlayerBinds, input: impl Fn(&str) -> Option<Raw<'p>>) -> String {
        let mut out = text.to_string();
        let mut set = |key: &str, value: &str| out = set_ini_key(&out, Some(section), key, value);
        for dir in ["Up", "Down", "Left", "Right"] {
            set(&format!("hat0{dir}"), "-1");
        }
        for b in crate::buttons::buttons_of(layout) {
            let source = mine.pad.get(b.id).map_or(b.pad, String::as_str);
            let Some(name) = b.config.first() else { continue };
            let Some(number) = KEYS.iter().position(|k| k == name) else { continue };
            match input(source) {
                Some(Raw::Button(n)) => set(&format!("key{name}"), &n.to_string()),
                Some(Raw::Hat(h, d)) => {
                    set(&format!("key{name}"), "-1");
                    let dir = match d {
                        "up" => "Up",
                        "down" => "Down",
                        "left" => "Left",
                        _ => "Right",
                    };
                    set(&format!("hat{h}{dir}"), &number.to_string());
                }
                Some(Raw::Axis { axis, positive, .. }) => {
                    let sign = if positive { '+' } else { '-' };
                    set(&format!("key{name}"), "-1");
                    // Le stick gauche double la croix : ce sens-là ne sert plus qu'à ce bouton.
                    for other in KEYS {
                        if ini_value(text, section, &format!("axis{other}Axis")) == Some(format!("{sign}{axis}").as_str()) {
                            set(&format!("axis{other}Axis"), "");
                        }
                    }
                    set(&format!("axis{name}Axis"), &format!("{sign}{axis}"));
                    set(&format!("axis{name}Value"), if positive { "12288" } else { "-12288" });
                }
                None => {}
            }
        }
        out
    }

    pub fn apply(ports: &[Option<PadInfo>], mine: Mine, exe_dir: &Path) -> Result<(), String> {
        let Some(Some(pad)) = ports.first() else { return Ok(()) };
        // Version portable (portable.ini) : config.ini à côté de l'exécutable.
        let path = if exe_dir.join("portable.ini").is_file() {
            exe_dir.join("config.ini")
        } else {
            path_for("{appdata}/mGBA/config.ini", "{config}/mgba/config.ini", exe_dir)?
        };
        let before = read(&path);
        let mut text = mine.posed.undo("config.ini", &before);
        // mGBA (Qt) lit les sections `gba` même pour un jeu Game Boy ; le profil porte le nom brut
        // de la manette.
        let old = is_old(exe_dir);
        let sections = [if old { "gba.input.SDLB" } else { "gba.input.SDLC" }.to_string(), format!("gba.input-profile.{}", pad.joystick)];
        // Boutons déjà choisis dans mGBA : on n'y touche pas.
        let chosen = |text: &str, section: &str| ini_value(text, section, "keyA").is_some_and(|v| v != "-1");
        if old {
            for section in &sections {
                if !chosen(&text, section) {
                    for (key, value) in buttons(pad.layout) {
                        text = set_ini(&text, &format!("{section}.{key}"), value);
                    }
                }
            }
        } else {
            let [main, profile] = &sections;
            if !chosen(&text, main) {
                // Sans cette section, mGBA 0.11 ne lit aucune manette : tout y est, croix et stick compris.
                text = pose(&text, main, "gba", &PlayerBinds::default(), gamepad);
                for (key, axis, value) in [("Up", "-1", "-12288"), ("Down", "+1", "12288"), ("Left", "-0", "-12288"), ("Right", "+0", "12288")] {
                    text = set_ini_key(&text, Some(main), &format!("axis{key}Axis"), axis);
                    text = set_ini_key(&text, Some(main), &format!("axis{key}Value"), value);
                }
            }
            // Le profil, relu quand la manette se rebranche, peut garder les numéros de la 0.10.
            for name in KEYS.iter().flat_map(|k| [format!("key{k}"), format!("axis{k}Axis"), format!("axis{k}Value")]) {
                let value = ini_value(&text, main, &name).map(str::to_string);
                if value.is_some() || ini_value(&text, profile, &name).is_some() {
                    text = set_ini_key(&text, Some(profile), &name, value.as_deref().unwrap_or(if name.starts_with("key") { "-1" } else { "" }));
                }
            }
        }
        let base = text.clone();
        if let Some(binds) = mine.player(0) {
            for section in &sections {
                text = if old { pose(&text, section, mine.layout, binds, |s| joystick(pad, s)) } else { pose(&text, section, mine.layout, binds, gamepad) };
            }
        }
        mine.posed.record("config.ini", &base, &text);
        write(&path, &before, &text)
    }
}

/// Croix lue comme un « hat » SDL : (numéro, direction).
fn hat(input: &str) -> Option<(i64, &str)> {
    let (h, d) = input.strip_prefix("hat:")?.split_once(",direction:")?;
    Some((h.parse().ok()?, d))
}

/// melonDS : `JoystickID` et `[Instance0.Joystick]` de melonDS.toml, en numéros SDL bruts
/// (bouton N ; croix 0x100 | hat << 4 | sens ; axe 0x10000 | axe << 24 | sens << 20).
mod melonds {
    use super::*;

    pub fn code(input: &str) -> Option<i64> {
        if let Some(b) = input.strip_prefix("button:") {
            return b.parse().ok();
        }
        if let Some((h, d)) = hat(input) {
            let dir = match d {
                "up" => 1,
                "right" => 2,
                "down" => 4,
                "left" => 8,
                _ => return None,
            };
            return Some(0x100 | (h << 4) | dir);
        }
        let axis: i64 = input.strip_prefix("axis:")?.split(',').next()?.parse().ok()?;
        // Gâchette : sens 2, « appuyée » dès qu'elle quitte le repos. 0xFFFF dans les 16 bits du
        // bas : aucun bouton (sinon melonDS lit aussi le bouton 0, A d'une manette Xbox).
        Some(0xFFFF | 0x10000 | (axis << 24) | (2 << 20))
    }

    /// Comme [`code`], pour une source : les sticks ont un sens (0 : positif, 1 : négatif).
    fn input(pad: &PadInfo, source: &str) -> Option<String> {
        let n = match raw(pad, source)? {
            Raw::Button(n) => n,
            Raw::Hat(h, d) => code(&format!("hat:{h},direction:{d}"))?,
            Raw::Axis { axis, trigger: true, .. } => code(&format!("axis:{axis}"))?,
            Raw::Axis { axis, positive, .. } => 0xFFFF | 0x10000 | (axis << 24) | (i64::from(!positive) << 20),
        };
        Some(n.to_string())
    }

    pub fn apply(ports: &[Option<PadInfo>], mine: Mine, all: &[PadInfo], exe_dir: &Path) -> Result<(), String> {
        let Some(Some(pad)) = ports.first() else { return Ok(()) };
        // Dossier « portable » à côté de l'exécutable : la configuration y est.
        let path = if exe_dir.join("portable").is_dir() {
            exe_dir.join("portable").join("melonDS.toml")
        } else {
            path_for("{config}/melonDS/melonDS.toml", "{config}/melonDS/melonDS.toml", exe_dir)?
        };
        let before = read(&path);
        let text = mine.posed.undo("melonDS.toml", &before);
        // Même manette et boutons déjà posés : ceux changés dans melonDS restent.
        let keep = mine.posed.same_pad(1, &pad.guid) && ini_value(&text, "Instance0.Joystick", "A").is_some_and(|v| v != "-1");
        let mut text = set_ini(&text, "Instance0.JoystickID", &rank(pad, all, |_| true).to_string());
        // Gâchette droite : les deux écrans échangent leur place et leur taille (le grand
        // reste à gauche). Deux raccourcis de melonDS sur la même gâchette.
        if !keep {
            for (key, value) in wanted("nds", &PlayerBinds::default(), |s| input(pad, s)) {
                text = set_ini(&text, &format!("Instance0.Joystick.{key}"), &value);
            }
        }
        let base = text.clone();
        for (key, value) in mine.player(0).map(|b| wanted(mine.layout, b, |s| input(pad, s))).unwrap_or_default() {
            text = set_ini(&text, &format!("Instance0.Joystick.{key}"), &value);
        }
        mine.posed.record("melonDS.toml", &base, &text);
        write(&path, &before, &text)
    }
}

/// Numéros que donne l'interface manettes de Windows (winmm) : ils peuvent sauter des cases
/// (une manette Xbox seule peut être la n° 1). La manette y est reconnue à son fabricant et
/// son produit ; à défaut, son rang parmi les manettes branchées.
fn winmm_index(pad: &PadInfo, all: &[PadInfo]) -> usize {
    #[cfg(windows)]
    {
        let same: Vec<usize> = winmm::devices().into_iter().filter(|d| d.1 == pad.vendor && d.2 == pad.product).map(|d| d.0).collect();
        let n = rank(pad, all, |p| p.vendor == pad.vendor && p.product == pad.product);
        if let Some(id) = same.get(n) {
            return *id;
        }
    }
    rank(pad, all, |_| true)
}

#[cfg(windows)]
mod winmm {
    /// JOYCAPSW : seuls le fabricant et le produit servent ici.
    #[repr(C)]
    struct JoyCaps {
        mid: u16,
        pid: u16,
        name: [u16; 32],
        fields: [u32; 19],
        reg_key: [u16; 32],
        oem: [u16; 260],
    }

    #[link(name = "winmm")]
    extern "system" {
        fn joyGetDevCapsW(id: usize, caps: *mut JoyCaps, size: u32) -> u32;
    }

    /// (numéro, fabricant, produit) des manettes que voit Windows.
    pub fn devices() -> Vec<(usize, u16, u16)> {
        let mut out = Vec::new();
        for id in 0..16 {
            let mut caps = JoyCaps { mid: 0, pid: 0, name: [0; 32], fields: [0; 19], reg_key: [0; 32], oem: [0; 260] };
            // SAFETY : structure de la taille annoncée, remplie par winmm.
            let r = unsafe { joyGetDevCapsW(id, &mut caps, std::mem::size_of::<JoyCaps>() as u32) };
            if r == 0 {
                out.push((id, caps.mid, caps.pid));
            }
        }
        out
    }
}

/// Snes9x : manettes 1 et 2. Sous Windows, `[Controls\Win]` de snes9x.conf avec l'interface
/// manettes de Windows (`(J0)Button 1`, `(J0)POV Up`) ; sous Linux, `[Joypad N]` du
/// snes9x.conf de la version GTK avec les numéros SDL (`Joystick 1 Button 1`).
mod snes9x {
    use super::*;

    const SECTION: &str = "Controls\\Win";

    /// Numéro de bouton de l'interface manettes de Windows, selon la famille de la manette.
    pub fn winmm_button(layout: &str, element: &str) -> Option<u8> {
        let order: [&str; 10] = match layout {
            "playstation" => ["west", "south", "east", "north", "leftshoulder", "rightshoulder", "lt", "rt", "back", "start"],
            "nintendo" => ["south", "east", "west", "north", "leftshoulder", "rightshoulder", "lt", "rt", "back", "start"],
            _ => ["south", "east", "west", "north", "leftshoulder", "rightshoulder", "back", "start", "leftstick", "rightstick"],
        };
        order.iter().position(|e| *e == element).map(|i| i as u8)
    }

    /// Entrée SDL écrite comme la lit Snes9x GTK. La croix (hat) y est un axe virtuel
    /// placé après les vrais axes : haut/bas sur le premier, gauche/droite sur le second.
    pub fn gtk_input(pad: &PadInfo, device: usize, input: &str) -> Option<String> {
        if let Some(b) = input.strip_prefix("button:") {
            return Some(format!("Joystick {device} Button {b}"));
        }
        if let Some((h, d)) = hat(input) {
            let base = i64::from(pad.axes) + h * 2;
            let (axis, sign) = match d {
                "up" => (base, '+'),
                "down" => (base, '-'),
                "right" => (base + 1, '+'),
                "left" => (base + 1, '-'),
                _ => return None,
            };
            return Some(format!("Joystick {device} Axis {axis} {sign} 50%"));
        }
        let axis = input.strip_prefix("axis:")?.split(',').next()?;
        Some(format!("Joystick {device} Axis {axis} + 50%"))
    }

    /// Source écrite comme la lit cette version de Snes9x ; `device` : numéro de la manette chez lui.
    fn source(pad: &PadInfo, device: usize, source: &str) -> Option<String> {
        if !cfg!(windows) {
            return match raw(pad, source)? {
                Raw::Axis { axis, positive, .. } => Some(format!("Joystick {device} Axis {axis} {} 50%", if positive { '+' } else { '-' })),
                Raw::Button(n) => gtk_input(pad, device, &format!("button:{n}")),
                Raw::Hat(h, d) => gtk_input(pad, device, &format!("hat:{h},direction:{d}")),
            };
        }
        // Manette Xbox : les deux gâchettes sont sur le même axe, le stick droit sur U et R.
        // Les autres : stick droit sur Z et R, gâchettes en boutons.
        let xbox = !matches!(pad.layout, "playstation" | "nintendo");
        let name = match source {
            "up" => "POV Up",
            "down" => "POV Down",
            "left" => "POV Left",
            "right" => "POV Right",
            "lx-" => "Left",
            "lx+" => "Right",
            "ly-" => "Up",
            "ly+" => "Down",
            "lt" if xbox => "Z Down",
            "rt" if xbox => "Z Up",
            "rx-" => if xbox { "U Up" } else { "Z Up" },
            "rx+" => if xbox { "U Down" } else { "Z Down" },
            "ry-" => "R Up",
            "ry+" => "R Down",
            _ => {
                let element = match source {
                    "lb" => "leftshoulder",
                    "rb" => "rightshoulder",
                    "select" => "back",
                    "ls" => "leftstick",
                    "rs" => "rightstick",
                    s => s,
                };
                return winmm_button(pad.layout, element).map(|b| format!("(J{device:x})Button {b}"));
            }
        };
        Some(format!("(J{device:x}){name}"))
    }

    pub fn apply(ports: &[Option<PadInfo>], mine: Mine, all: &[PadInfo], exe_dir: &Path) -> Result<(), String> {
        let path = if cfg!(windows) { exe_dir.join("snes9x.conf") } else { path_for("{config}/snes9x/snes9x.conf", "{config}/snes9x/snes9x.conf", exe_dir)? };
        let before = read(&path);
        let mut text = mine.posed.undo("snes9x.conf", &before);
        let slot = |i: usize, key: &str| if cfg!(windows) { format!("{SECTION}.Joypad{}:{key}", i + 1) } else { format!("Joypad {i}.{key}") };
        // Snes9x GTK numérote les manettes à partir de 1, dans l'ordre de SDL.
        let device = |pad: &PadInfo| if cfg!(windows) { winmm_index(pad, all) } else { rank(pad, all, |_| true) + 1 };
        let buttons = |i: usize, pad: &PadInfo, binds: &PlayerBinds| {
            let n = device(pad);
            wanted("snes", binds, |s| source(pad, n, s)).into_iter().map(move |(key, value)| (slot(i, key), value))
        };
        for i in 0..2 {
            let Some(Some(pad)) = ports.get(i) else {
                // Joueur 2 sans manette : son port reste fermé. Le joueur 1 garde le clavier.
                if cfg!(windows) && i > 0 {
                    text = set_ini(&text, &slot(i, "Enabled"), "FALSE");
                }
                continue;
            };
            if cfg!(windows) {
                text = set_ini(&text, &slot(i, "Enabled"), "TRUE");
            }
            // Même manette au même numéro et boutons déjà posés : ceux changés dans Snes9x restent.
            let (section, key) = slot(i, "A").rsplit_once('.').map(|(s, k)| (s.to_string(), k.to_string())).unwrap_or_default();
            let on_pad = ini_value(&text, &section, &key).is_some_and(|v| v.starts_with("(J") || v.starts_with("Joystick"));
            if !mine.posed.same_pad(i + 1, &format!("{} {}", device(pad), pad.guid)) || !on_pad {
                for (key, value) in buttons(i, pad, &PlayerBinds::default()) {
                    text = set_ini(&text, &key, &value);
                }
            }
        }
        let base = text.clone();
        for (i, pad, binds) in mine.players(ports) {
            for (key, value) in buttons(i, pad, binds) {
                text = set_ini(&text, &key, &value);
            }
        }
        mine.posed.record("snes9x.conf", &base, &text);
        write(&path, &before, &text)
    }
}

/// Recharged (Mario Strikers Charged) : `[controls] player1..4` de
/// `recharged.ini`, `gamepadN` étant la N-ième manette que liste SDL.
mod recharged {
    use super::*;

    pub fn apply(ports: &[Option<PadInfo>], all: &[PadInfo], exe_dir: &Path) -> Result<(), String> {
        let path = exe_dir.join("recharged.ini");
        // Pas encore de recharged.ini : le programme le crée à son premier lancement,
        // un fichier partiel le priverait de ses réglages par défaut.
        if !path.is_file() {
            return Ok(());
        }
        let before = read(&path);
        let mut text = before.clone();
        for i in 0..4 {
            let value = match ports.get(i).cloned().flatten() {
                Some(pad) => format!("gamepad{}", rank(&pad, all, |_| true) + 1),
                None if i == 0 => "keyboard".to_string(),
                None => "off".to_string(),
            };
            text = set_ini(&text, &format!("controls.player{}", i + 1), &value);
        }
        write(&path, &before, &text)
    }
}

/// Recomps bâties sur aurora (Melee, NSMBW…) : `controller_ports.dat` dans
/// le dossier utilisateur, une manette (GUID SDL et numéro de série) par port.
mod aurora {
    use super::*;

    const MAGIC: &[u8; 4] = b"CPRT";
    const UNSET: u8 = 0;
    const NONE: u8 = 1;
    const CONTROLLER: u8 = 2;

    /// Numéro de série tel qu'aurora le compare : minuscules, sans deux-points ni tirets.
    fn normalize(serial: &str) -> String {
        serial.chars().filter(|c| *c != ':' && *c != '-').map(|c| c.to_ascii_lowercase()).collect()
    }

    fn string(out: &mut Vec<u8>, s: &str) {
        let bytes = &s.as_bytes()[..s.len().min(256)];
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(bytes);
    }

    /// Version et fin de fichier (réglages de vibration, version 3) d'un fichier existant.
    fn existing(data: &[u8]) -> Option<(u32, Vec<u8>)> {
        if data.len() < 8 || &data[..4] != MAGIC {
            return None;
        }
        let version = u32::from_le_bytes(data[4..8].try_into().ok()?);
        if version != 2 && version != 3 {
            return None;
        }
        let mut at = 8;
        for _ in 0..4 {
            at += 1;
            for _ in 0..2 {
                let len = u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize;
                at += 4 + len;
            }
        }
        Some((version, data.get(at..)?.to_vec()))
    }

    pub fn encode(ports: &[Option<PadInfo>], before: &[u8]) -> Vec<u8> {
        // Version 2 : lue par toutes les versions d'aurora vues jusqu'ici.
        let (version, tail) = existing(before).unwrap_or((2, Vec::new()));
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&version.to_le_bytes());
        for i in 0..4 {
            let (state, guid, serial) = match ports.get(i) {
                Some(Some(pad)) => (CONTROLLER, pad.guid.clone(), normalize(pad.serial.as_deref().unwrap_or(""))),
                // Joueur sans manette : port fermé, pour qu'une autre ne le prenne pas.
                Some(None) => (NONE, String::new(), String::new()),
                None => (UNSET, String::new(), String::new()),
            };
            out.push(state);
            string(&mut out, &guid);
            string(&mut out, &serial);
        }
        out.extend_from_slice(&tail);
        out
    }

    pub fn apply(ports: &[Option<PadInfo>], params: &[(String, String)], exe_dir: &Path) -> Result<(), String> {
        // Version portable (portable.txt à côté de l'exécutable) : tout reste à côté.
        let dir = if exe_dir.join("portable.txt").is_file() {
            exe_dir.to_path_buf()
        } else {
            let rel = param_here(params, "dir").ok_or("aurora : dossier utilisateur non indiqué")?;
            expand(rel, exe_dir).ok_or_else(|| format!("dossier introuvable : {rel}"))?
        };
        let path = dir.join("controller_ports.dat");
        let before = std::fs::read(&path).unwrap_or_default();
        let after = encode(ports, &before);
        if before == after {
            return Ok(());
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::write(&path, after).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// Manettes vues par DirectInput (puNES sous Windows), dans son ordre d'énumération.
#[cfg(windows)]
mod dinput {
    use windows::core::{Interface, BOOL};
    use windows::Win32::Devices::HumanInterfaceDevice::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;

    pub struct Device {
        /// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`, comme l'écrit puNES.
        pub guid: String,
        pub vendor: u16,
        pub product: u16,
        pub name: String,
    }

    unsafe extern "system" fn found(dev: *mut DIDEVICEINSTANCEW, list: *mut core::ffi::c_void) -> BOOL {
        // SAFETY : pointeurs fournis par EnumDevices ; `list` est le Vec passé plus bas.
        let (dev, list) = unsafe { (&*dev, &mut *(list as *mut Vec<Device>)) };
        let g = dev.guidInstance;
        let d = g.data4;
        let name_len = dev.tszProductName.iter().position(|&c| c == 0).unwrap_or(dev.tszProductName.len());
        list.push(Device {
            guid: format!(
                "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
                g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
            ),
            // guidProduct.Data1 = MAKELONG(fabricant, produit).
            vendor: (dev.guidProduct.data1 & 0xffff) as u16,
            product: (dev.guidProduct.data1 >> 16) as u16,
            name: String::from_utf16_lossy(&dev.tszProductName[..name_len]),
        });
        BOOL(1) // DIENUM_CONTINUE
    }

    pub fn devices() -> Vec<Device> {
        let mut list: Vec<Device> = Vec::new();
        // SAFETY : appels COM documentés ; l'interface est libérée à la fin du bloc.
        unsafe {
            let Ok(module) = GetModuleHandleW(None) else { return list };
            let mut raw = std::ptr::null_mut();
            if DirectInput8Create(module.into(), DIRECTINPUT_VERSION, &IDirectInput8W::IID, &mut raw, None).is_err() || raw.is_null() {
                return list;
            }
            let di = IDirectInput8W::from_raw(raw);
            let _ = di.EnumDevices(DI8DEVCLASS_GAMECTRL, Some(found), &mut list as *mut Vec<Device> as *mut _, DIEDFL_ALLDEVICES);
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(pad: usize, name: &str, guid: &str, place: &str, xinput: Option<u8>) -> PadInfo {
        PadInfo {
            pad,
            name: name.into(),
            joystick: name.into(),
            layout: "xbox",
            key: format!("{guid}/{place}"),
            guid: guid.into(),
            vendor: 0x045e,
            product: 0x028e,
            xinput,
            serial: None,
            order: pad as u64,
            bindings: Vec::new(),
            axes: 6,
            path: None,
        }
    }

    #[test]
    fn ppsspp_slot() {
        let t = "\u{feff}[ControlMapping]\r\nUp = 1-19,20-19,10-19\r\nCross = 1-54,20-96,10-189\r\nPause = 1-111,20-4034,20-3:20-4046\r\n";
        let got = ppsspp::retarget(t, 2);
        assert_eq!(got, "\u{feff}[ControlMapping]\r\nUp = 1-19,22-19,10-19\r\nCross = 1-54,22-96,10-189\r\nPause = 1-111,22-4034,22-3:22-4046\r\n");
        assert_eq!(ppsspp::retarget(&got, 0), t);
    }

    fn xbox_bindings() -> Vec<(&'static str, String)> {
        vec![
            ("south", "button:0".into()),
            ("east", "button:1".into()),
            ("west", "button:2".into()),
            ("north", "button:3".into()),
            ("leftshoulder", "button:4".into()),
            ("rightshoulder", "button:5".into()),
            ("back", "button:6".into()),
            ("start", "button:7".into()),
            ("dpup", "hat:0,direction:up".into()),
            ("dpdown", "hat:0,direction:down".into()),
            ("dpleft", "hat:0,direction:left".into()),
            ("dpright", "hat:0,direction:right".into()),
            ("lefttrigger", "axis:2".into()),
            ("righttrigger", "axis:5".into()),
        ]
    }

    #[test]
    fn melonds_codes() {
        assert_eq!(melonds::code("button:1"), Some(1));
        assert_eq!(melonds::code("hat:0,direction:up"), Some(0x101));
        assert_eq!(melonds::code("hat:0,direction:left"), Some(0x108));
        assert_eq!(melonds::code("axis:2"), Some(0xFFFF | 0x10000 | (2 << 24) | (2 << 20)));
        let dir = std::env::temp_dir().join(format!("farfa-melonds-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("portable")).unwrap();
        std::fs::write(dir.join("portable").join("melonDS.toml"), "[Instance0.Firmware]\nLanguage = 2\n").unwrap();
        let other = pad(1, "Autre", "o", "o0", Some(0));
        let mut x = pad(2, "Xbox", "g", "x1", Some(1));
        x.bindings = xbox_bindings();
        apply("melonds", &[Some(PlayerPad { key: x.key.clone(), name: x.name.clone() })], &[other, x], &dir, "nds", &[]).unwrap();
        let toml = read(&dir.join("portable").join("melonDS.toml"));
        assert_eq!(ini_value(&toml, "Instance0", "JoystickID"), Some("1"));
        assert_eq!(ini_value(&toml, "Instance0.Joystick", "A"), Some("1"));
        assert_eq!(ini_value(&toml, "Instance0.Joystick", "B"), Some("0"));
        assert_eq!(ini_value(&toml, "Instance0.Joystick", "Up"), Some("257"));
        assert_eq!(ini_value(&toml, "Instance0.Firmware", "Language"), Some("2"));
        let rt = (0xFFFF | 0x10000 | (5 << 24) | (2 << 20)).to_string();
        assert_eq!(ini_value(&toml, "Instance0.Joystick", "HK_SwapScreens"), Some(rt.as_str()));
        assert_eq!(ini_value(&toml, "Instance0.Joystick", "HK_SwapScreenEmphasis"), Some(rt.as_str()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Écart E11 : `joueurs=N` réduit le nombre de joueurs ; sans lui, rien ne change.
    #[test]
    fn players_count_from_the_card() {
        assert_eq!(ports("dolphin"), 4);
        assert_eq!(ports("dolphin | joueurs=2"), 2);
        assert_eq!(ports("aurora | windows={documents}/X | joueurs=1"), 1);
        assert_eq!(ports("snes9x | joueurs=4"), 2); // jamais plus que le format
        assert_eq!(ports("eden | joueurs=beaucoup"), 4); // illisible : défaut
        assert_eq!(ports("inconnu | joueurs=2"), 0);
        let a = pad(0, "Xbox", "g", "a", Some(0));
        let b = pad(1, "Xbox", "g", "b", Some(1));
        assert_eq!(resolve(&[], &[a.clone(), b], ports("dolphin | joueurs=1")), vec![Some(a)]);
    }

    #[test]
    fn azahar_profile() {
        assert_eq!(ports("azahar"), 1);
        let dir = std::env::temp_dir().join(format!("farfa-azahar-{}", std::process::id()));
        let cfg = dir.join("user").join("config");
        std::fs::create_dir_all(&cfg).unwrap();
        // Fichier tel qu'Azahar l'écrit au premier lancement : profil clavier.
        std::fs::write(
            cfg.join("qt-config.ini"),
            "[Controls]\r\nprofile=0\r\nprofiles\\1\\button_a\\default=true\r\nprofiles\\1\\button_a=\"code:65,engine:keyboard\"\r\nprofiles\\size=1\r\n\r\n[UI]\r\nPaths\\language=fr\r\n",
        )
        .unwrap();
        let x = pad(0, "Xbox", "g", "x0", Some(0));
        apply("azahar", &[None], &[x.clone()], &dir, "3ds", &[]).unwrap();
        let ini = read(&cfg.join("qt-config.ini"));
        assert_eq!(ini_value(&ini, "Controls", "profiles\\1\\button_a"), Some("\"engine:sdl,api:controller,maptype:all,button:1\""));
        assert_eq!(ini_value(&ini, "Controls", "profiles\\1\\button_a\\default"), Some("false"));
        assert_eq!(ini_value(&ini, "Controls", "profiles\\1\\button_zr"), Some("\"engine:sdl,api:controller,maptype:all,axis:5,direction:+,threshold:0.500000\""));
        assert_eq!(ini_value(&ini, "Controls", "profiles\\1\\input_maptype"), Some("0"));
        assert_eq!(ini_value(&ini, "Controls", "profiles\\size"), Some("1"));
        assert_eq!(ini_value(&ini, "UI", "Paths\\language"), Some("fr"));
        assert!(ini.contains("\r\n"), "fins de ligne gardées");
        // Réglé ensuite dans Azahar : laissé tel quel.
        let tweaked = set_ini(&ini, "Controls.profiles\\1\\button_a", "\"engine:sdl,api:controller,maptype:all,button:0\"");
        std::fs::write(cfg.join("qt-config.ini"), &tweaked).unwrap();
        apply("azahar", &[None], &[x], &dir, "3ds", &[]).unwrap();
        assert_eq!(read(&cfg.join("qt-config.ini")), tweaked);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn snes9x_formats() {
        // Windows : Xbox A en bas (Button 0) = B de la Super Nintendo.
        assert_eq!(snes9x::winmm_button("xbox", "south"), Some(0));
        assert_eq!(snes9x::winmm_button("xbox", "start"), Some(7));
        assert_eq!(snes9x::winmm_button("playstation", "south"), Some(1));
        assert_eq!(snes9x::winmm_button("playstation", "start"), Some(9));
        // Linux : la croix suit les 6 axes d'une manette Xbox.
        let mut x = pad(1, "Xbox", "g", "x0", Some(0));
        x.bindings = xbox_bindings();
        assert_eq!(snes9x::gtk_input(&x, 1, "hat:0,direction:up").as_deref(), Some("Joystick 1 Axis 6 + 50%"));
        assert_eq!(snes9x::gtk_input(&x, 1, "hat:0,direction:left").as_deref(), Some("Joystick 1 Axis 7 - 50%"));
        assert_eq!(snes9x::gtk_input(&x, 2, "button:1").as_deref(), Some("Joystick 2 Button 1"));
        if cfg!(windows) {
            let dir = std::env::temp_dir().join(format!("farfa-snes9x-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("snes9x.conf"), "[Controls\\Win]\n     Joypad1:Enabled              = TRUE\n     Joypad1:A                    = V\n").unwrap();
            apply("snes9x", &[], &[x], &dir, "snes", &[]).unwrap();
            let conf = read(&dir.join("snes9x.conf"));
            assert_eq!(ini_value(&conf, "Controls\\Win", "Joypad1:A"), Some("(J0)Button 1"));
            assert_eq!(ini_value(&conf, "Controls\\Win", "Joypad1:Up"), Some("(J0)POV Up"));
            assert_eq!(ini_value(&conf, "Controls\\Win", "Joypad2:Enabled"), Some("FALSE"));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn ppsspp_states() {
        let once = with_state_keys("\u{feff}[ControlMapping]\nPause = 1-111\nSave State = 10-106\n");
        assert!(once.starts_with("\u{feff}[ControlMapping]\n") && once.contains("Pause = 1-111\n"), "{once}");
        assert_eq!(ini_value(once.trim_start_matches('\u{feff}'), "ControlMapping", "Save State"), Some("10-106,1-132"));
        assert_eq!(ini_value(once.trim_start_matches('\u{feff}'), "ControlMapping", "Load State"), Some("1-134"));
        assert_eq!(with_state_keys(&once), once);
    }

    #[test]
    fn mgba_buttons() {
        let dir = std::env::temp_dir().join(format!("farfa-mgba-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("portable.ini"), "").unwrap();
        std::fs::write(dir.join("config.ini"), "[gba.input.SDLB]\nkeyA=-1\nhat0Up=6\n\n[gba.input-profile.Xbox One Controller]\nkeyA=-1\nkeyB=-1\n\n[ports.qt]\nfullscreen=0\n").unwrap();
        let version = |v: &str| std::fs::write(dir.join("farfalauncher.json"), format!(r#"{{"romId":-1,"name":"mGBA","version":"{v}","target":"Linux","archiveName":"m.zip","installedAt":1,"updatedAt":1}}"#)).unwrap();
        version("0.10.5");
        // Sur le Deck, Steam peut renommer la manette ; mGBA garde le nom brut.
        let x = PadInfo { name: "Autre nom".into(), ..pad(1, "Xbox One Controller", "g", "x0", Some(0)) };
        apply("mgba", &[], &[x], &dir, "gba", &[]).unwrap();
        let ini = read(&dir.join("config.ini"));
        assert_eq!(ini_value(&ini, "gba.input-profile.Xbox One Controller", "keyA"), Some("1"));
        assert_eq!(ini_value(&ini, "gba.input-profile.Xbox One Controller", "keyStart"), Some("7"));
        assert_eq!(ini_value(&ini, "gba.input.SDLB", "keyB"), Some("0"));
        assert_eq!(ini_value(&ini, "gba.input.SDLB", "hat0Up"), Some("6"));
        // Choix fait dans mGBA : gardé.
        let tuned = ini.replace("[gba.input.SDLB]\nkeyA=1", "[gba.input.SDLB]\nkeyA=3");
        std::fs::write(dir.join("config.ini"), &tuned).unwrap();
        let x = pad(1, "Xbox One Controller", "g", "x0", Some(0));
        apply("mgba", &[], &[x], &dir, "gba", &[]).unwrap();
        assert_eq!(ini_value(&read(&dir.join("config.ini")), "gba.input.SDLB", "keyA"), Some("3"));

        // Passage à la 0.11 : autre section, autres numéros, et l'ancien profil est remplacé.
        version("0.11.0");
        let x = pad(1, "Xbox One Controller", "g", "x0", Some(0));
        let play = |binds: &[Option<PlayerBinds>]| {
            apply("mgba", &[], &[x.clone()], &dir, "gba", binds).unwrap();
            read(&dir.join("config.ini"))
        };
        let normal = play(&[]);
        for section in ["gba.input.SDLC", "gba.input-profile.Xbox One Controller"] {
            for (key, value) in [("keyA", "1"), ("keyB", "0"), ("keyL", "9"), ("keyR", "10"), ("keySelect", "4"), ("keyStart", "6"), ("keyUp", "11"), ("keyRight", "14"), ("axisUpAxis", "-1"), ("axisDownValue", "12288")] {
                assert_eq!(ini_value(&normal, section, key), Some(value), "{section} {key}");
            }
        }
        // Boutons du joueur, gâchette comprise, puis retirés.
        let mut mine = PlayerBinds::default();
        for (id, source) in [("a", "west"), ("l", "lt"), ("start", "ry-")] {
            mine.pad.insert(id.into(), source.into());
        }
        let ini = play(&[Some(mine)]);
        for (key, value) in [("keyA", "2"), ("keyB", "0"), ("keyL", "-1"), ("axisLAxis", "+4"), ("keyStart", "-1"), ("axisStartAxis", "-3"), ("axisStartValue", "-12288"), ("axisUpAxis", "-1")] {
            assert_eq!(ini_value(&ini, "gba.input.SDLC", key), Some(value), "{key}");
        }
        assert_eq!(play(&[]), normal);
        // Choix fait dans mGBA 0.11 : gardé, et repris dans le profil.
        // Une touche sans bouton y reste sans bouton (vide, mGBA lirait le bouton 0).
        let (start, main) = normal.split_once("[gba.input.SDLC]").unwrap();
        let main = main.replacen("keyA=1\n", "keyA=3\n", 1).replacen("keyL=9\n", "", 1);
        std::fs::write(dir.join("config.ini"), format!("{start}[gba.input.SDLC]{main}")).unwrap();
        let ini = play(&[]);
        assert_eq!(ini_value(&ini, "gba.input.SDLC", "keyA"), Some("3"));
        assert_eq!(ini_value(&ini, "gba.input-profile.Xbox One Controller", "keyA"), Some("3"));
        assert_eq!(ini_value(&ini, "gba.input-profile.Xbox One Controller", "keyL"), Some("-1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recharged_players() {
        let dir = std::env::temp_dir().join(format!("farfa-recharged-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("recharged.ini"), "[game]\r\ndisc = game/R4QE01.rvz\r\n[controls]\r\nplayer1 = keyboard\r\nplayer2 = off\r\nplayer3 = off\r\nplayer4 = off\r\nrumble = true\r\n").unwrap();
        let a = pad(4, "Xbox", "g1", "x0", Some(0));
        let b = pad(9, "PS5", "g2", "s", None);
        let players = vec![Some(PlayerPad { key: b.key.clone(), name: String::new() }), Some(PlayerPad { key: a.key.clone(), name: String::new() })];
        apply("recharged", &players, &[a, b], &dir, "", &[]).unwrap();
        let ini = read(&dir.join("recharged.ini"));
        assert_eq!(ini_value(&ini, "controls", "player1"), Some("gamepad2"));
        assert_eq!(ini_value(&ini, "controls", "player2"), Some("gamepad1"));
        assert_eq!(ini_value(&ini, "controls", "player3"), Some("off"));
        assert_eq!(ini_value(&ini, "game", "disc"), Some("game/R4QE01.rvz"));
        assert_eq!(ini_value(&ini, "controls", "rumble"), Some("true"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn aurora_file() {
        let mut ps5 = pad(2, "PS5 Controller", "0300aa", "AA:BB", None);
        ps5.serial = Some("AA:BB-CC".into());
        let xbox = pad(1, "Xbox", "0300bb", "xinput0", Some(0));
        let data = aurora::encode(&[Some(ps5), None, Some(xbox)], &[]);
        let mut want = b"CPRT".to_vec();
        want.extend_from_slice(&2u32.to_le_bytes());
        want.push(2);
        want.extend_from_slice(&6u32.to_le_bytes());
        want.extend_from_slice(b"0300aa");
        want.extend_from_slice(&6u32.to_le_bytes());
        want.extend_from_slice(b"aabbcc");
        want.push(1);
        want.extend_from_slice(&[0; 8]);
        want.push(2);
        want.extend_from_slice(&6u32.to_le_bytes());
        want.extend_from_slice(b"0300bb");
        want.extend_from_slice(&0u32.to_le_bytes());
        want.push(0);
        want.extend_from_slice(&[0; 8]);
        assert_eq!(data, want);
        // Fichier de Melee (version 3, vibration à la fin) : version et vibration gardées.
        let mut v3 = want.clone();
        v3[4] = 3;
        v3.extend_from_slice(&[1, 2, 3, 4]);
        let again = aurora::encode(&[None], &v3);
        assert_eq!(&again[4..8], &3u32.to_le_bytes());
        assert!(again.ends_with(&[1, 2, 3, 4]));
        assert_eq!(
            params("aurora | windows={documents}/M | dir={appdata}/x"),
            vec![("windows".to_string(), "{documents}/M".to_string()), ("dir".to_string(), "{appdata}/x".to_string())]
        );
    }

    #[test]
    fn resolve_by_key_then_model() {
        let a = pad(1, "Xbox 360 Controller", "g1", "xinput0", Some(0));
        let b = pad(2, "PS5 Controller", "g2", "SERIAL", None);
        let c = pad(3, "Xbox 360 Controller", "g1", "xinput1", Some(1));
        let pads = vec![a.clone(), b.clone(), c.clone()];
        // Sans attribution : ordre de branchement.
        assert_eq!(resolve(&[], &pads, 2), vec![Some(a.clone()), Some(b.clone())]);
        let want = |k: &str| Some(PlayerPad { key: k.into(), name: String::new() });
        // Joueur 1 = PS5, joueur 2 = absent, joueur 3 = Xbox branchée ailleurs.
        let got = resolve(&[want("g2/SERIAL"), want("g9/x"), want("g1/xinput3")], &pads, 4);
        assert_eq!(got, vec![Some(b), None, Some(a)]);
    }

    #[test]
    fn dolphin_devices() {
        let a = pad(5, "Xbox 360 Controller", "g1", "xinput2", Some(2));
        let b = pad(7, "PS5 Controller", "g2", "s1", None);
        let c = pad(9, "PS5 Controller", "g2", "s2", None);
        let all = vec![a.clone(), b.clone(), c.clone()];
        if cfg!(windows) {
            assert_eq!(dolphin::device(&a, &all), "XInput/0/Gamepad");
        }
        assert_eq!(dolphin::device(&b, &all), "SDL/0/PS5 Controller");
        assert_eq!(dolphin::device(&c, &all), "SDL/1/PS5 Controller");
    }

    #[test]
    fn dolphin_hotkeys() {
        const FAST: &str = "Emulation Speed/Disable Emulation Speed Limit";
        const LOAD: &str = "Load State/Load State Slot 1";
        const SAVE: &str = "Save State/Save State Slot 1";
        let kb = crate::controls::dolphin_keyboard_device();
        let pad = Some("SDL/0/Pro Controller");
        let tab = format!("`{kb}:{}`", if cfg!(windows) { "TAB" } else { "Tab" });
        let fast = format!("{tab} | `SDL/0/Pro Controller:Shoulder L`");
        let binds = |side: &str, list: &[(&str, &str)]| {
            let map = list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            let mut b = crate::controls::PlayerBinds::default();
            *(if side == "pad" { &mut b.pad } else { &mut b.keys }) = map;
            b
        };
        // Pas de fichier : L1 posé, et tous les autres raccourcis de Dolphin gardés.
        let new = dolphin::hotkeys("", "", pad, None, true);
        assert_eq!(ini_value(&new, "Hotkeys", FAST), Some(fast.as_str()));
        assert_eq!(ini_value(&new, "Hotkeys", LOAD), Some("F1"));
        assert_eq!(ini_value(&new, "Hotkeys", "Device"), Some(kb));
        assert!(ini_value(&new, "Hotkeys", "General/Stop").is_some());
        assert_eq!(dolphin::hotkeys(&new, "", pad, None, true), new, "stable d'un lancement à l'autre");
        // Autre manette : suivie.
        assert!(ini_value(&dolphin::hotkeys(&new, "", Some("SDL/0/PS5"), None, true), "Hotkeys", FAST).unwrap().ends_with("`SDL/0/PS5:Shoulder L`"));
        // Jeu Wii ensuite : L1 retiré, Tab reste. Sans fichier, rien n'est créé.
        assert_eq!(ini_value(&dolphin::hotkeys(&new, "", pad, None, false), "Hotkeys", FAST), Some(tab.as_str()));
        assert_eq!(dolphin::hotkeys("", "", pad, None, false), "");
        // L1 sert déjà au jeu (réglé dans Dolphin) : pas d'accéléré par défaut.
        assert_eq!(dolphin::hotkeys("", "[GCPad1]\nButtons/Z = `Shoulder L`\n", pad, None, true), "");
        // Raccourci changé dans Dolphin : gardé, sauf si le joueur a réglé ses boutons ici.
        let custom = "[Hotkeys]\nDevice = SDL/0/Pro Controller\nEmulation Speed/Disable Emulation Speed Limit = `Thumb R`\n";
        assert_eq!(dolphin::hotkeys(custom, "", pad, None, true), custom);
        assert_eq!(dolphin::hotkeys(custom, "", pad, Some(&binds("pad", &[])), false), custom);
        let mine = binds("pad", &[("fast", ""), ("save-state", "select"), ("load-state", "start")]);
        let set = dolphin::hotkeys(custom, "", pad, Some(&mine), true);
        assert_eq!(ini_value(&set, "Hotkeys", FAST), Some(tab.as_str()));
        assert_eq!(ini_value(&set, "Hotkeys", SAVE), Some(format!("@(`{kb}:Shift`+`{kb}:F1`) | hold(`SDL/0/Pro Controller:Back`, 1)").as_str()));
        assert_eq!(ini_value(&set, "Hotkeys", LOAD), Some(format!("`{kb}:F1` | hold(`SDL/0/Pro Controller:Start`, 1)").as_str()));
        // Le jeu suivant n'a pas ces réglages : ils ne le suivent pas.
        let next = dolphin::hotkeys(&set, "", pad, None, true);
        assert_eq!(ini_value(&next, "Hotkeys", LOAD), Some(format!("`{kb}:F1`").as_str()));
        assert_eq!(ini_value(&next, "Hotkeys", FAST), Some(fast.as_str()));
        // Au clavier : rien à écrire par défaut, la touche choisie remplace celle de Dolphin.
        assert_eq!(dolphin::hotkeys("", "", None, None, true), "");
        let keys = dolphin::hotkeys("", "", None, Some(&binds("keys", &[("load-state", "key:F5"), ("fast", "")])), true);
        assert_eq!(ini_value(&keys, "Hotkeys", LOAD), Some(format!("hold(`{kb}:F5`, 1)").as_str()));
        assert_eq!(ini_value(&keys, "Hotkeys", FAST), Some(""));
        assert_eq!(ini_value(&keys, "Hotkeys", SAVE), Some("@(Shift+F1)"));
    }

    #[test]
    fn dolphin_files() {
        let dir = std::env::temp_dir().join(format!("farfa-pads-{}", std::process::id()));
        let cfg = if cfg!(windows) { dir.join("User/Config") } else { return };
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::write(cfg.join("GCPadNew.ini"), "[GCPad1]\r\nDevice = DInput/0/Keyboard Mouse\r\nButtons/A = `X`\r\n[GCPad2]\r\nDevice = DInput/0/Keyboard Mouse\r\n").unwrap();
        std::fs::write(cfg.join("Dolphin.ini"), "[Interface]\r\nLanguageCode = fr\r\n").unwrap();
        let a = pad(1, "Xbox 360 Controller", "g1", "xinput0", Some(0));
        let b = pad(2, "PS5 Controller", "g2", "s", None);
        let players = vec![Some(PlayerPad { key: b.key.clone(), name: String::new() }), None, Some(PlayerPad { key: a.key.clone(), name: String::new() })];
        apply("dolphin", &players, &[a, b], &dir, "gc", &[]).unwrap();
        let gc = read(&cfg.join("GCPadNew.ini"));
        assert_eq!(ini_value(&gc, "GCPad1", "Device"), Some("SDL/0/PS5 Controller"));
        assert_eq!(ini_value(&gc, "GCPad1", "Buttons/A"), Some("`Button A`"));
        assert_eq!(ini_value(&gc, "GCPad2", "Device"), Some("DInput/0/Keyboard Mouse"));
        assert_eq!(ini_value(&gc, "GCPad3", "Device"), Some("XInput/0/Gamepad"));
        assert!(gc.contains("\r\n") && !gc.contains("`X`"));
        let main = read(&cfg.join("Dolphin.ini"));
        assert_eq!(ini_value(&main, "Interface", "LanguageCode"), Some("fr"));
        assert_eq!(
            ["SIDevice0", "SIDevice1", "SIDevice2", "SIDevice3"].map(|k| ini_value(&main, "Core", k)),
            [Some("6"), Some("0"), Some("6"), Some("0")]
        );
        let wii = read(&cfg.join("WiimoteNew.ini"));
        assert_eq!(ini_value(&wii, "Wiimote3", "Device"), Some("XInput/0/Gamepad"));
        assert_eq!(ini_value(&wii, "Wiimote1", "Source"), Some("1"));
        // Réglage fait dans Dolphin, même manette : gardé.
        let tuned = gc.replace("Buttons/Z = `Shoulder R`", "Buttons/Z = `Shoulder L`");
        std::fs::write(cfg.join("GCPadNew.ini"), &tuned).unwrap();
        let a = pad(1, "Xbox 360 Controller", "g1", "xinput0", Some(0));
        let b = pad(2, "PS5 Controller", "g2", "s", None);
        apply("dolphin", &players, &[a, b], &dir, "gc", &[]).unwrap();
        assert_eq!(read(&cfg.join("GCPadNew.ini")), tuned);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dolphin_keyboard_and_binds() {
        let dir = std::env::temp_dir().join(format!("farfa-pads-kb-{}", std::process::id()));
        let cfg = if cfg!(windows) { dir.join("User/Config") } else { return };
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::write(cfg.join("GCPadNew.ini"), "[GCPad2]\r\nDevice = XInput/0/Gamepad\r\nButtons/Z = `Shoulder L`\r\nMain Stick/Dead Zone = 12.0\r\n").unwrap();
        let a = pad(1, "Xbox 360 Controller", "g1", "xinput0", Some(0));
        let kb = Some(PlayerPad { key: crate::controls::KEYBOARD.into(), name: String::new() });
        let players = vec![kb, Some(PlayerPad { key: a.key.clone(), name: String::new() })];
        let mut keys = crate::controls::PlayerBinds::default();
        keys.keys.insert("a".into(), "key:KeyJ".into());
        let mut pad_binds = crate::controls::PlayerBinds::default();
        pad_binds.pad.insert("a".into(), "east".into());
        apply("dolphin", &players, &[a], &dir, "gc", &[Some(keys), Some(pad_binds)]).unwrap();
        let gc = read(&cfg.join("GCPadNew.ini"));
        assert_eq!(ini_value(&gc, "GCPad1", "Device"), Some("DInput/0/Keyboard Mouse"));
        assert_eq!(ini_value(&gc, "GCPad1", "Buttons/A"), Some("J"));
        assert_eq!(ini_value(&gc, "GCPad1", "Buttons/B"), Some("LSHIFT"));
        assert_eq!(ini_value(&gc, "GCPad1", "C-Stick/Up"), Some("`Cursor Y-`"));
        // Même manette : bouton réglé dans le launcher posé, les autres réglages de Dolphin gardés…
        assert_eq!(ini_value(&gc, "GCPad2", "Buttons/A"), Some("`Button B`"));
        assert_eq!(ini_value(&gc, "GCPad2", "Main Stick/Dead Zone"), Some("12.0"));
        // …mais un joueur réglé dans le launcher a tous ses boutons (Z remis à sa place).
        assert_eq!(ini_value(&gc, "GCPad2", "Buttons/Z"), Some("`Shoulder R`"));
        let main = read(&cfg.join("Dolphin.ini"));
        assert_eq!(ini_value(&main, "Core", "SIDevice0"), Some("6"));
        // Aucun choix et aucune manette : joueur 1 au clavier, avec le préréglage.
        std::fs::remove_file(cfg.join("GCPadNew.ini")).unwrap();
        apply("dolphin", &[], &[], &dir, "gc", &[]).unwrap();
        let gc = read(&cfg.join("GCPadNew.ini"));
        assert_eq!(ini_value(&gc, "GCPad1", "Buttons/A"), Some("SPACE"));
        assert_eq!(ini_value(&gc, "GCPad1", "Triggers/R"), Some("`Click 0`"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Manette Xbox (XInput), comparée à ce qu'écrit Suyu pour la même manette.
    #[test]
    fn duckstation_devices_and_file() {
        let x1 = pad(1, "Xbox Controller", "0300", "xinput1", Some(1));
        let mut ps = pad(2, "PS5 Controller", "050000004c050000e60c000000810000", "", None);
        ps.serial = Some("a0-ab-51-11-22-33".into());
        let generic = pad(3, "Manette", "0301", "/dev/x", None);
        let all = [x1.clone(), ps.clone(), generic.clone()];
        assert_eq!(duckstation::device(&x1, &all), "SDL-1");
        assert_eq!(duckstation::device(&ps, &all), "SDL-050000004c050000e60c000000810000-a0-ab-51-11-22-33");
        // Numéros libres hors XInput : 0 (pris par aucune), puis 2…
        assert_eq!(duckstation::device(&generic, &all), "SDL-2");

        let dir = std::env::temp_dir().join(format!("farfa-duck-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.ini"), "[Main]\nLanguage = fr\n\n[Pad1]\nType = AnalogController\nUp = Keyboard/Up\n").unwrap();
        apply("duckstation", &[], &[x1.clone(), generic.clone()], &dir, "ps1", &[]).unwrap();
        let text = std::fs::read_to_string(dir.join("settings.ini")).unwrap();
        assert!(text.contains("Language = fr") && !text.contains("Keyboard/Up"));
        assert!(text.contains("[Pad1]\nType = AnalogController\nUp = SDL-1/DPadUp") && text.contains("Cross = SDL-1/A"));
        assert!(text.contains("[Pad2]\nType = AnalogController") && text.contains("L2 = SDL-0/+LeftTrigger"));
        // Changement fait dans DuckStation, même manette : gardé. Joueur 2 parti : port vide.
        std::fs::write(dir.join("settings.ini"), text.replace("Square = SDL-1/X", "Square = SDL-1/Y")).unwrap();
        apply("duckstation", &[], &[x1], &dir, "ps1", &[]).unwrap();
        let text = std::fs::read_to_string(dir.join("settings.ini")).unwrap();
        assert!(text.contains("Square = SDL-1/Y") && text.contains("[Pad2]\nType=None"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pcsx2_file() {
        let x0 = pad(1, "Xbox Controller", "0300", "xinput0", Some(0));
        let dir = std::env::temp_dir().join(format!("farfa-pcsx2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        apply("pcsx2", &[], &[x0], &dir, "ps2", &[]).unwrap();
        let text = std::fs::read_to_string(dir.join("PCSX2/inis/PCSX2.ini")).unwrap();
        assert!(text.contains("[Pad1]
Type = DualShock2
Up = SDL-0/DPadUp") && text.contains("Cross = SDL-0/FaceSouth") && text.contains("R2 = SDL-0/+RightTrigger"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn eden_xbox() {
        let mut x = pad(3, "Xbox Series X Controller", "030003f05e040000ff02000000007801", "xinput0", Some(0));
        let mut b: Vec<(&'static str, String)> = ["south", "east", "west", "north", "leftshoulder", "rightshoulder", "back", "start", "leftstick", "rightstick", "guide"]
            .iter()
            .zip([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10])
            .map(|(k, n)| (*k, format!("button:{n}")))
            .collect();
        b.extend([("dpup", "hat:0,direction:up".to_string()), ("leftx", "axis:0".into()), ("lefty", "axis:1".into()), ("lefttrigger", "axis:2".into()), ("rightx", "axis:3".into()), ("righty", "axis:4".into()), ("righttrigger", "axis:5".into())]);
        x.bindings = b;
        let e: std::collections::HashMap<String, String> = eden::entries(&x, &[x.clone()], 0).into_iter().collect();
        let g = "port:0,guid:030000005e040000ff02000000007801";
        assert_eq!(e["player_0_button_a"], format!("\"engine:sdl,{g},button:1\""));
        assert_eq!(e["player_0_button_plus"], format!("\"engine:sdl,{g},button:7\""));
        assert_eq!(e["player_0_button_dup"], format!("\"engine:sdl,{g},hat:0,direction:up\""));
        assert_eq!(e["player_0_button_zl"], format!("\"engine:sdl,{g},axis:2,threshold:0.500000,invert:+\""));
        assert!(e["player_0_lstick"].contains("axis_x:0,axis_y:1"));
        assert_eq!(e["player_0_button_screenshot"], "\"\"");

        let dir = std::env::temp_dir().join(format!("farfa-eden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        apply("eden", &[], &[x.clone()], &dir, "switch", &[]).unwrap();
        let text = std::fs::read_to_string(dir.join("user/config/qt-config.ini")).unwrap();
        assert!(text.contains("[Controls]\n") && text.contains("player_0_connected=true") && text.contains(r"player_0_button_b\default=false"));
        // Réglage changé dans Eden avec la même manette : gardé.
        std::fs::write(dir.join("user/config/qt-config.ini"), text.replace(&format!("{g},button:1"), &format!("{g},button:0"))).unwrap();
        apply("eden", &[], &[x], &dir, "switch", &[]).unwrap();
        assert!(std::fs::read_to_string(dir.join("user/config/qt-config.ini")).unwrap().contains(&format!("player_0_button_a=\"engine:sdl,{g},button:0\"")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn eden_gamecube_adapter() {
        // GC Ultimate en mode GC sous Linux : vue comme l'adaptateur GameCube de Nintendo.
        let gc = pad(5, "HHL GCU 1", "0300b0be7e0500003703000010010000", "usb", None);
        let mut pro = pad(6, "Nintendo Switch Pro Controller", "0300b0be7e0500000920000010026803", "usb", None);
        pro.bindings = vec![("east", "button:1".to_string()), ("south", "button:0".to_string())];
        assert!(eden::is_gc_adapter(&gc) && !eden::is_gc_adapter(&pro));
        let dir = std::env::temp_dir().join(format!("farfa-eden-gc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        apply("eden", &[], &[gc.clone()], &dir, "switch", &[]).unwrap();
        let ini = dir.join("user/config/qt-config.ini");
        let text = std::fs::read_to_string(&ini).unwrap();
        assert!(text.contains("player_0_type=5") && text.contains("player_0_connected=true"));
        assert!(text.contains("player_0_button_a=\"engine:gcpad,port:0,button:256\""));
        assert!(text.contains("player_0_lstick=\"engine:gcpad,port:0,axis_x:0,axis_y:1,deadzone:0.100000,range:0.700000\""));
        assert!(text.contains("player_0_button_minus=[empty]"));
        // Réglage retouché dans Citron, même adaptateur : gardé.
        std::fs::write(&ini, text.replace("port:0,button:16\"", "port:0,button:128\"")).unwrap();
        apply("eden", &[], &[gc], &dir, "switch", &[]).unwrap();
        assert!(std::fs::read_to_string(&ini).unwrap().contains("player_0_button_r=\"engine:gcpad,port:0,button:128\""));
        // Passée en Pro Controller : SDL et type Pro.
        apply("eden", &[], &[pro], &dir, "switch", &[]).unwrap();
        let text = std::fs::read_to_string(&ini).unwrap();
        assert!(text.contains("player_0_type=0") && text.contains("player_0_button_a=\"engine:sdl,port:0,guid:030000007e0500000920000010026803"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn punes_linux_guid() {
        // Manette Xbox 360 en USB : bus 3, 045e:028e, version 0x0114.
        let mut p = pad(1, "Xbox 360 Controller", "030000005e0400008e02000014010000", "/dev/input/event5", None);
        p.key = format!("{}//dev/input/event5", p.guid);
        let g = punes::linux_guid(&p).unwrap();
        // Mots : 3-500, -100, 045e, 045e-200, 028e, 028e-300, 0114, 0114-400.
        assert_eq!(g, "{FE0FFF9C-045E-0396-028E-01620114FF84}");
    }

    #[test]
    fn replace_keeps_others() {
        let t = "[A]\nx = 1\n[B]\ny = 2\n";
        assert_eq!(replace_section(t, "A", &["z = 3".into()]), "[A]\nz = 3\n[B]\ny = 2\n");
        assert_eq!(replace_section(t, "C", &["w = 4".into()]), "[A]\nx = 1\n[B]\ny = 2\n[C]\nw = 4\n");
    }

    /// Boutons du joueur dans chaque émulateur : posés pour un jeu, puis retirés pour le suivant.
    #[test]
    fn player_buttons_everywhere() {
        // Émulateurs rangés dans `{config}` sous Linux : seulement si l'essai a son propre dossier
        // (`XDG_CONFIG_HOME` sous /tmp), pour ne jamais écrire dans la configuration du joueur.
        let own = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|d| d.starts_with(std::env::temp_dir()));
        let mut x = pad(1, "Xbox Controller", "030003f05e040000ff02000000007801", "x0", cfg!(windows).then_some(0));
        x.bindings = xbox_bindings();
        x.bindings.extend([("leftx", "axis:0".to_string()), ("lefty", "axis:1".into())]);
        // (format, famille, fichier, section, [(clé, valeur attendue)]) : A et B échangés, et le
        // stick gauche vers le haut sur Start (celui de la console, ou son équivalent).
        type Case = (&'static str, &'static str, &'static str, &'static str, [(&'static str, &'static str); 2]);
        let eden = "engine:sdl,port:0,guid:030000005e040000ff02000000007801";
        let cases: Vec<Case> = vec![
            ("eden", "switch", "user/config/qt-config.ini", "Controls", [("player_0_button_a", "button:0\""), ("player_0_button_plus", "axis:1,threshold:0.500000,invert:-\"")]),
            ("azahar", "3ds", "user/config/qt-config.ini", "Controls", [("profiles\\1\\button_a", "maptype:all,button:0\""), ("profiles\\1\\button_start", "axis:1,direction:-,threshold:-0.500000\"")]),
            ("duckstation", "ps1", "settings.ini", "Pad1", [("Cross", "SDL-0/B"), ("Start", "SDL-0/-LeftY")]),
            ("pcsx2", "ps2", "PCSX2/inis/PCSX2.ini", "Pad1", [("Cross", "SDL-0/FaceEast"), ("Start", "SDL-0/-LeftY")]),
            ("melonds", "nds", "portable/melonDS.toml", "Instance0.Joystick", [("A", "0"), ("Start", "17956863")]),
            ("mgba", "gba", "config.ini", "gba.input.SDLC", [("keyA", "0"), ("axisStartAxis", "-1")]),
            ("mgba", "gb", "config.ini", "gba.input.SDLC", [("keyA", "0"), ("axisStartAxis", "-1")]),
            ("dolphin", "gc", "dolphin-emu/GCPadNew.ini", "GCPad1", [("Buttons/A", "`Button B`"), ("Buttons/Start", "`Left Y+`")]),
            ("dolphin", "wii", "dolphin-emu/WiimoteNew.ini", "Wiimote1", [("Buttons/2", "`Button B`"), ("Buttons/+", "`Left Y+`")]),
            ("ppsspp", "psp", "ppsspp/PSP/SYSTEM/controls.ini", "ControlMapping", [("Cross", "1-54,10-190"), ("Start", "1-62,10-4003")]),
            ("snes9x", "snes", "snes9x/snes9x.conf", "Joypad 0", [("A", "Joystick 1 Button 0"), ("Start", "Joystick 1 Axis 1 - 50%")]),
            ("punes", "nes", "puNES/jsc/FE0FFF9C3426039602FF01D30000FE70.jsc", "standard controller", [("A", "BTN01"), ("Start", "AXS Y MIN")]),
        ];
        for (format, layout, file, section, want) in cases {
            let in_config = matches!(format, "dolphin" | "ppsspp" | "snes9x" | "punes");
            if in_config && (cfg!(windows) || own.is_none()) {
                continue;
            }
            let dir = std::env::temp_dir().join(format!("farfa-all-{format}-{layout}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("portable")).unwrap();
            std::fs::write(dir.join("portable.ini"), "").unwrap();
            let path = if in_config { own.clone().unwrap().join(file) } else { dir.join(file) };
            if format == "ppsspp" {
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, "\u{feff}[ControlMapping]\nCircle = 1-52,10-190\nCross = 1-54,10-189\nStart = 1-62,10-197\nPause = 1-111,10-4003\n").unwrap();
            }
            let play = |binds: &[Option<PlayerBinds>]| {
                apply(format, &[], &[x.clone()], &dir, layout, binds).unwrap();
                // `clé=` (vide ou −1) et une clé absente se valent pour tous ces émulateurs.
                read(&path)
            };
            let normal = play(&[]);
            let mut mine = PlayerBinds::default();
            let list = crate::buttons::buttons_of(layout);
            let of = |source: &str| list.iter().find(|b| b.pad == source).unwrap().id.to_string();
            mine.pad.insert(of("east"), "south".into());
            mine.pad.insert(of("south"), "east".into());
            mine.pad.insert(of("start"), "ly-".into());
            for _ in 0..2 {
                let text = play(&[Some(mine.clone())]);
                for (key, value) in want {
                    let got = ini_value(text.trim_start_matches('\u{feff}'), section, key).unwrap_or_default();
                    assert!(got == value || (got.contains("engine:sdl") && got.ends_with(value)), "{format} {layout} {key} : {got}");
                    assert!(format != "eden" || got.contains(eden), "{got}");
                }
                if format == "ppsspp" {
                    assert!(text.starts_with('\u{feff}') && text.contains("Pause=1-111\n"), "{text}");
                }
            }
            let lines = |t: &str| {
                let mut l: Vec<String> = t.lines().map(|l| l.replace(" = ", "=")).filter(|l| !l.is_empty()).collect();
                l.sort();
                l
            };
            let next = play(&[]);
            let (a, b) = (lines(&normal), lines(&next));
            let left: Vec<_> = b.iter().filter(|l| !a.contains(l) && !l.starts_with('[')).collect();
            assert!(left.is_empty() && a.iter().all(|l| b.contains(l)), "{format} {layout} : il reste {left:?}");
            // Réglages remis « Par défaut » : les boutons du launcher, sans erreur.
            play(&[Some(PlayerBinds::default())]);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Bouton changé dans l'émulateur : gardé d'une partie à l'autre, même manette.
    #[test]
    fn emulator_choices_kept() {
        let dir = std::env::temp_dir().join(format!("farfa-melonds-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("portable")).unwrap();
        let path = dir.join("portable/melonDS.toml");
        let mut x = pad(1, "Xbox", "g1", "x0", None);
        x.bindings = xbox_bindings();
        apply("melonds", &[], &[x.clone()], &dir, "nds", &[]).unwrap();
        std::fs::write(&path, read(&path).replace("\nA=1\n", "\nA = 3\n")).unwrap();
        apply("melonds", &[], &[x.clone()], &dir, "nds", &[]).unwrap();
        assert_eq!(ini_value(&read(&path), "Instance0.Joystick", "A"), Some("3"));
        // Autre manette : ses numéros ne valent plus.
        x.guid = "g2".into();
        apply("melonds", &[], &[x], &dir, "nds", &[]).unwrap();
        assert_eq!(ini_value(&read(&path), "Instance0.Joystick", "A"), Some("1"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
