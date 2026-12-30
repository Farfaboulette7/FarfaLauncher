//! Steam Deck, pendant un jeu d'émulateur : raccourcis de l'émulateur sur les boutons du Deck.
//! Par défaut, L4 ouvre le menu (ou sort du plein écran, pour atteindre la barre de menus) et L5
//! accélère le jeu ; sauver et charger l'état (1 seconde maintenu) n'en ont pas par défaut. Le joueur
//! les change dans la page « Contrôles » de NieRDeck (controls.rs). Steam ne transmet pas les
//! boutons arrière aux jeux : la manette du Deck est lue directement (hidraw, lisible par
//! l'utilisateur sous SteamOS) et les touches sont tapées par `xdotool` dans la fenêtre du jeu.
//! Ce sont les touches par défaut des émulateurs, ou celles que `write_hotkeys` leur pose. Une touche
//! que la disposition Steam du jeu donne aussi à ces boutons part en plus.

use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Touche (syntaxe xdotool) : tapée à chaque appui, tenue tant que le bouton l'est, ou tapée une fois
/// le bouton maintenu `LONG` (un appui par accident ne fait rien).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Tap(&'static str),
    Hold(&'static str),
    Long(&'static str),
}
use Press::{Hold, Long, Tap};

const LONG: Duration = Duration::from_secs(1);

/// Raccourci d'un émulateur. `pad` : bouton du Deck par défaut (vide : aucun).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shortcut {
    pub id: &'static str,
    pub label: &'static str,
    pub pad: &'static str,
    press: Press,
}

const YUZU: &[&str] = &["citron", "lichii", "eden", "eden-ssbu", "fritchii", "eglantine"];

/// Raccourcis d'un émulateur (vide : aucun).
pub fn shortcuts(emulator_id: &str) -> Vec<Shortcut> {
    // États : touches de l'emplacement 1, ou de l'emplacement en cours.
    let (menu, fast, states) = match emulator_id {
        // Menu de pause en plein écran.
        "duckstation" => ("Escape", Hold("Tab"), Some(("F2", "F1"))),
        "ppsspp" => ("Escape", Hold("Tab"), Some(("F2", "F4"))),
        "pcsx2" => ("Escape", Hold("period"), Some(("F1", "F3"))),
        // Bascule du plein écran : la fenêtre et sa barre de menus reviennent.
        // yuzu et ses dérivés : pas d'avance rapide maintenue, Ctrl+U coupe la limite d'images.
        // Ils ne savent pas sauver l'état.
        id if YUZU.contains(&id) => ("F11", Tap("ctrl+u"), None),
        "mgba" => ("ctrl+f", Hold("Tab"), Some(("shift+F1", "F1"))),
        // Avec `deck_args` : le jeu est dans la fenêtre principale, qui a les menus.
        "dolphin" => ("alt+Return", Hold("Tab"), Some(("shift+F1", "F1"))),
        // Touches posées par `write_hotkeys` (aucune par défaut chez eux, sauf les états de melonDS).
        "azahar" | "melonds" | "snes9x" => ("F11", Hold("Tab"), Some(("shift+F1", "F1"))),
        // puNES : Échap montre la barre de menus en plein écran.
        "punes" => ("Escape", Hold("Tab"), Some(("F1", "F4"))),
        _ => return Vec::new(),
    };
    let s = |id, label, pad, press| Shortcut { id, label, pad, press };
    let mut out = vec![s("menu", "Menu de l'émulateur", "l4", Tap(menu)), s("fast", "Accéléré", "l5", fast)];
    if let Some((save, load)) = states {
        out.extend([s("save-state", "Sauver l'état", "", Long(save)), s("load-state", "Charger l'état", "", Long(load))]);
    }
    out
}

/// Raccourcis qui ont un bouton : celui du joueur (`mine`), sinon celui par défaut.
pub fn bound(emulator_id: &str, mine: Option<&crate::controls::PlayerBinds>) -> Vec<(u64, Press)> {
    let source = |s: &Shortcut| mine.and_then(|m| m.pad.get(s.id)).map_or(s.pad, String::as_str).to_string();
    shortcuts(emulator_id).iter().filter_map(|s| Some((mask(&source(s))?, s.press))).collect()
}

/// Arguments du Deck : Dolphin sans `-b` (qui cache la fenêtre principale et ses menus) et
/// rendu dans cette fenêtre. Arrêter la partie ramène à la liste des jeux de Dolphin ; on
/// quitte alors par Steam.
#[cfg_attr(feature = "gui", allow(dead_code))] // seulement le moteur du Deck
pub fn deck_args(emulator_id: &str, args: &[String]) -> Option<Vec<String>> {
    (emulator_id == "dolphin").then(|| {
        let mut out = vec!["-C".to_string(), "Dolphin.Display.RenderToMain=True".to_string()];
        out.extend(args.iter().filter(|a| *a != "-b").cloned());
        out
    })
}

/// Raccourcis posés avant le lancement, pour les émulateurs qui n'en ont pas par défaut :
/// `(fichier sous Linux, [(section.clé, valeur)])`.
#[cfg_attr(feature = "gui", allow(dead_code))] // seulement le moteur du Deck
fn hotkeys(emulator_id: &str) -> Option<(&'static str, &'static [(&'static str, &'static str)])> {
    Some(match emulator_id {
        // Codes de touche Qt : Tab 0x01000001, F11 0x0100003A. Le dossier `portable` gagne.
        "melonds" => ("{config}/melonDS/melonDS.toml", &[("Instance0.Keyboard.HK_FastForward", "16777217"), ("Instance0.Keyboard.HK_FullscreenToggle", "16777274")]),
        // Sans `\default=false`, Azahar reprend sa valeur par défaut (aucune touche).
        "azahar" => ("{exedir}/user/config/qt-config.ini", &[
            ("UI.Shortcuts\\Main%20Window\\Turbo%20Mode%20%28Hold%29\\KeySeq\\default", "false"),
            ("UI.Shortcuts\\Main%20Window\\Turbo%20Mode%20%28Hold%29\\KeySeq", "Tab"),
            ("UI.Shortcuts\\Main%20Window\\Quick%20Save\\KeySeq\\default", "false"),
            ("UI.Shortcuts\\Main%20Window\\Quick%20Save\\KeySeq", "Shift+F1"),
            ("UI.Shortcuts\\Main%20Window\\Quick%20Load\\KeySeq\\default", "false"),
            ("UI.Shortcuts\\Main%20Window\\Quick%20Load\\KeySeq", "F1"),
        ]),
        "snes9x" => ("{config}/snes9x/snes9x.conf", &[
            ("Shortcuts.EmuTurbo", "Keyboard Tab"),
            ("Shortcuts.GTK_fullscreen", "Keyboard F11"),
            ("Shortcuts.QuickSave000", "Keyboard Shift+F1"),
            ("Shortcuts.QuickLoad000", "Keyboard F1"),
        ]),
        // Avance rapide maintenue plutôt que basculée (Tab bascule par défaut) ; F11 y est la
        // remise à zéro, d'où Échap.
        "punes" => ("{config}/puNES/input.cfg", &[("shortcuts.fast forward", "NULL,NULL"), ("shortcuts.hold fast forward", "Tab,NULL"), ("shortcuts.toggle menubar in fullscreen", "Esc,NULL")]),
        _ => return None,
    })
}

/// Pose les raccourcis de `hotkeys` dans la configuration de l'émulateur (`exe_dir` : son dossier).
#[cfg_attr(feature = "gui", allow(dead_code))] // seulement le moteur du Deck
pub fn write_hotkeys(emulator_id: &str, exe_dir: &std::path::Path) {
    if emulator_id == "ppsspp" {
        if let Err(e) = crate::controllers::ppsspp_state_keys(exe_dir) {
            tracing::warn!("touches d'état non posées pour PPSSPP: {e}");
        }
        return;
    }
    let Some((file, entries)) = hotkeys(emulator_id) else { return };
    let path = match emulator_id {
        "melonds" if exe_dir.join("portable").is_dir() => Ok(exe_dir.join("portable/melonDS.toml")),
        _ => crate::controllers::path_for(file, file, exe_dir),
    };
    let result = path.and_then(|path| {
        let before = crate::controllers::read(&path);
        let after = entries.iter().fold(before.clone(), |text, (key, value)| crate::language::set_ini(&text, key, value));
        crate::controllers::write(&path, &before, &after)
    });
    if let Err(e) = result {
        tracing::warn!("raccourcis L4/L5 non posés pour {emulator_id}: {e}");
    }
}

/// Bit d'un bouton dans un rapport de la manette (comme dans SDL : `ulButtonsL`, puis `ulButtonsH`).
fn mask(source: &str) -> Option<u64> {
    let bit = match source {
        "rt" => 0,
        "lt" => 1,
        "rb" => 2,
        "lb" => 3,
        "north" => 4,
        "east" => 5,
        "west" => 6,
        "south" => 7,
        "up" => 8,
        "right" => 9,
        "left" => 10,
        "down" => 11,
        "select" => 12,
        "start" => 14,
        "l5" => 15,
        "r5" => 16,
        "ls" => 22,
        "rs" => 26,
        "l4" => 41,
        "r4" => 42,
        _ => return None,
    };
    Some(1 << bit)
}

/// Boutons tenus d'après un rapport de la manette (`ID_CONTROLLER_DECK_STATE`).
fn held(report: &[u8]) -> Option<u64> {
    let bits = report.get(8..16)?.try_into().ok()?;
    (report[0] == 0x01 && report[2] == 0x09).then(|| u64::from_le_bytes(bits))
}

/// Nœud hidraw de la manette intégrée du Deck (28DE:1205, interface 2).
fn deck_hidraw() -> Option<PathBuf> {
    std::fs::read_dir("/sys/class/hidraw").ok()?.flatten().find_map(|e| {
        let uevent = std::fs::read_to_string(e.path().join("device/uevent")).ok()?;
        let deck = uevent.contains("HID_ID=0003:000028DE:00001205") && uevent.lines().any(|l| l.starts_with("HID_PHYS=") && l.ends_with("/input2"));
        deck.then(|| PathBuf::from("/dev").join(e.file_name()))
    })
}

/// Bouton maintenu depuis `LONG` ? Vrai une seule fois par appui.
fn held_long(since: &mut Option<Instant>, was: bool, now: bool, at: Instant) -> bool {
    match (was, now) {
        (false, true) => *since = Some(at),
        (_, false) => *since = None,
        _ => {}
    }
    since.take_if(|s| at.duration_since(*s) >= LONG).is_some()
}

fn xdotool(action: &str, key: &str) {
    if let Err(e) = Command::new("xdotool").args([action, key]).status() {
        tracing::warn!("boutons arrière : xdotool introuvable ({e})");
    }
}

/// Surveille ces boutons jusqu'à ce que `done` soit levé (fil à part, la manette envoie ~250
/// rapports/s même au repos).
pub fn watch(shortcuts: Vec<(u64, Press)>, done: Arc<AtomicBool>) {
    if shortcuts.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let Some(path) = deck_hidraw() else { return };
        let mut dev = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) => return tracing::warn!("raccourcis du Deck : {} illisible ({e})", path.display()),
        };
        tracing::info!("raccourcis du Deck : {shortcuts:x?}");
        let (mut buf, mut was) = ([0u8; 64], 0);
        let mut since = vec![None; shortcuts.len()];
        while !done.load(Ordering::Relaxed) {
            let Ok(n) = dev.read(&mut buf) else { break };
            let Some(now) = held(&buf[..n]) else { continue };
            for ((mask, press), since) in shortcuts.iter().zip(&mut since) {
                match (press, was & mask != 0, now & mask != 0) {
                    (Tap(key), false, true) => xdotool("key", key),
                    (Hold(key), false, true) => xdotool("keydown", key),
                    (Hold(key), true, false) => xdotool("keyup", key),
                    (Long(key), was, now) if held_long(since, was, now, Instant::now()) => xdotool("key", key),
                    _ => {}
                }
            }
            was = now;
        }
        // Partie finie bouton enfoncé : la touche ne doit pas rester appuyée.
        for (mask, press) in &shortcuts {
            if let (Hold(key), true) = (press, was & mask != 0) {
                xdotool("keyup", key);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_bits() {
        let mut r = [0u8; 64];
        r[..4].copy_from_slice(&[0x01, 0x00, 0x09, 0x40]);
        assert_eq!(held(&r), Some(0));
        r[13] = 0x02;
        assert_eq!(held(&r), mask("l4"));
        r[9] = 0x80;
        assert_eq!(held(&r), Some(mask("l4").unwrap() | mask("l5").unwrap()));
        r[2] = 0x04; // autre type de rapport
        assert_eq!(held(&r), None);
        assert_eq!(held(&r[..10]), None);
    }

    #[test]
    fn player_shortcuts() {
        let (l4, l5, r4) = (mask("l4").unwrap(), mask("l5").unwrap(), mask("r4").unwrap());
        assert_eq!(bound("dolphin", None), [(l4, Tap("alt+Return")), (l5, Hold("Tab"))]);
        let mut mine = crate::controls::PlayerBinds::default();
        for (id, source) in [("menu", ""), ("save-state", "r4"), ("load-state", "inconnu")] {
            mine.pad.insert(id.into(), source.into());
        }
        assert_eq!(bound("dolphin", Some(&mine)), [(l5, Hold("Tab")), (r4, Long("shift+F1"))]);
    }

    #[test]
    fn long_press() {
        let (mut since, t) = (None, Instant::now());
        let at = |ms| t + Duration::from_millis(ms);
        assert!(!held_long(&mut since, false, true, at(0)) && !held_long(&mut since, true, true, at(900)));
        assert!(!held_long(&mut since, true, false, at(950)), "relâché trop tôt");
        assert!(!held_long(&mut since, false, true, at(1000)) && !held_long(&mut since, true, true, at(1900)), "repart de zéro");
        assert!(held_long(&mut since, true, true, at(2000)));
        assert!(!held_long(&mut since, true, true, at(5000)), "une seule fois");
    }

    #[test]
    fn hotkeys_written() {
        let dir = std::env::temp_dir().join(format!("farfa-hotkeys-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("portable")).unwrap();
        std::fs::write(dir.join("portable/melonDS.toml"), "[Instance0.Keyboard]\nHK_FastForward = -1\nHK_Reset = -1\n").unwrap();
        write_hotkeys("melonds", &dir);
        let toml = std::fs::read_to_string(dir.join("portable/melonDS.toml")).unwrap();
        assert!(toml.contains("HK_FastForward=16777217") && toml.contains("HK_Reset = -1"), "{toml}");
        write_hotkeys("azahar", &dir);
        let ini = std::fs::read_to_string(dir.join("user/config/qt-config.ini")).unwrap();
        assert!(ini.starts_with("[UI]") && ini.contains("Shortcuts\\Main%20Window\\Turbo%20Mode%20%28Hold%29\\KeySeq=Tab"), "{ini}");
        assert!(ini.contains("Quick%20Save\\KeySeq\\default=false\n") && ini.contains("Quick%20Save\\KeySeq=Shift+F1\n") && ini.contains("Quick%20Load\\KeySeq=F1\n"), "{ini}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn emulator_keys() {
        assert_eq!(bound("eden-ssbu", None)[1].1, Tap("ctrl+u"));
        // Chaque émulateur a ses quatre raccourcis, les états sans bouton ; pas d'état sur Switch.
        for id in ["duckstation", "ppsspp", "pcsx2", "mgba", "dolphin", "azahar", "melonds", "snes9x", "punes"] {
            let list: Vec<_> = shortcuts(id).iter().map(|s| (s.id, s.pad)).collect();
            assert_eq!(list, [("menu", "l4"), ("fast", "l5"), ("save-state", ""), ("load-state", "")], "{id}");
        }
        for id in YUZU {
            assert_eq!(shortcuts(id).len(), 2, "{id}");
        }
        assert!(shortcuts("citra").is_empty());
        let args: Vec<String> = ["-C", "Dolphin.Display.Fullscreen=True", "-b", "-e", "/r.iso"].map(String::from).into();
        assert_eq!(deck_args("dolphin", &args).unwrap(), ["-C", "Dolphin.Display.RenderToMain=True", "-C", "Dolphin.Display.Fullscreen=True", "-e", "/r.iso"]);
        assert_eq!(deck_args("pcsx2", &args), None);
    }
}
