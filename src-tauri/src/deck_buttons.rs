//! Steam Deck, pendant un jeu d'émulateur : L4 ouvre le menu de l'émulateur (ou le sort du
//! plein écran, pour atteindre sa barre de menus), L5 accélère le jeu. Steam ne transmet pas
//! les boutons arrière aux jeux : la manette du Deck est lue directement (hidraw, lisible par
//! l'utilisateur sous SteamOS) et les touches sont tapées par `xdotool` dans la fenêtre du jeu.
//! Ce sont les touches par défaut des émulateurs, ou celles que `write_hotkeys` leur pose. Une touche que la disposition Steam du
//! jeu donne aussi à L4 ou L5 part en plus : ces dispositions doivent laisser L4 et L5 libres.

use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Avance rapide : maintenue tant que L5 l'est, ou basculée à chaque appui.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fast {
    Hold(&'static str),
    Toggle(&'static str),
}

/// Touches (syntaxe xdotool) d'un émulateur : menu (L4) et avance rapide (L5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keys {
    pub menu: Option<&'static str>,
    pub fast: Option<Fast>,
}

const YUZU: &[&str] = &["citron", "lichii", "eden", "eden-ssbu", "fritchii", "eglantine"];

pub fn keys_for(emulator_id: &str) -> Option<Keys> {
    let (menu, fast) = match emulator_id {
        // Menu de pause en plein écran.
        "duckstation" | "ppsspp" => (Some("Escape"), Some(Fast::Hold("Tab"))),
        "pcsx2" => (Some("Escape"), Some(Fast::Hold("period"))),
        // Bascule du plein écran : la fenêtre et sa barre de menus reviennent.
        // yuzu et ses dérivés : pas d'avance rapide maintenue, Ctrl+U coupe la limite d'images.
        id if YUZU.contains(&id) => (Some("F11"), Some(Fast::Toggle("ctrl+u"))),
        "mgba" => (Some("ctrl+f"), Some(Fast::Hold("Tab"))),
        // Avec `deck_args` : le jeu est dans la fenêtre principale, qui a les menus.
        "dolphin" => (Some("alt+Return"), Some(Fast::Hold("Tab"))),
        // Touches posées par `write_hotkeys` (aucune par défaut chez eux).
        "azahar" | "melonds" | "snes9x" => (Some("F11"), Some(Fast::Hold("Tab"))),
        // puNES : Échap montre la barre de menus en plein écran.
        "punes" => (Some("Escape"), Some(Fast::Hold("Tab"))),
        _ => return None,
    };
    Some(Keys { menu, fast })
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
        ]),
        "snes9x" => ("{config}/snes9x/snes9x.conf", &[("Shortcuts.EmuTurbo", "Keyboard Tab"), ("Shortcuts.GTK_fullscreen", "Keyboard F11")]),
        // Avance rapide maintenue plutôt que basculée (Tab bascule par défaut) ; F11 y est la
        // remise à zéro, d'où Échap.
        "punes" => ("{exedir}/input.cfg", &[("shortcuts.fast forward", "NULL,NULL"), ("shortcuts.hold fast forward", "Tab,NULL"), ("shortcuts.toggle menubar in fullscreen", "Esc,NULL")]),
        _ => return None,
    })
}

/// Pose les raccourcis de `hotkeys` dans la configuration de l'émulateur (`exe_dir` : son dossier).
#[cfg_attr(feature = "gui", allow(dead_code))] // seulement le moteur du Deck
pub fn write_hotkeys(emulator_id: &str, exe_dir: &std::path::Path) {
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

/// État L4 / L5 d'un rapport de la manette (`ID_CONTROLLER_DECK_STATE`, bits comme dans SDL :
/// L5 = 0x8000 des boutons bas, octets 8-11 ; L4 = 0x200 des boutons hauts, octets 12-15).
fn back_buttons(report: &[u8]) -> Option<(bool, bool)> {
    (report.len() >= 16 && report[0] == 0x01 && report[2] == 0x09).then(|| (report[13] & 0x02 != 0, report[9] & 0x80 != 0))
}

/// Nœud hidraw de la manette intégrée du Deck (28DE:1205, interface 2).
fn deck_hidraw() -> Option<PathBuf> {
    std::fs::read_dir("/sys/class/hidraw").ok()?.flatten().find_map(|e| {
        let uevent = std::fs::read_to_string(e.path().join("device/uevent")).ok()?;
        let deck = uevent.contains("HID_ID=0003:000028DE:00001205") && uevent.lines().any(|l| l.starts_with("HID_PHYS=") && l.ends_with("/input2"));
        deck.then(|| PathBuf::from("/dev").join(e.file_name()))
    })
}

fn xdotool(action: &str, key: &str) {
    if let Err(e) = Command::new("xdotool").args([action, key]).status() {
        tracing::warn!("boutons arrière : xdotool introuvable ({e})");
    }
}

/// Surveille L4 et L5 jusqu'à ce que `done` soit levé (fil à part, la manette envoie ~250
/// rapports/s même au repos).
pub fn watch(keys: Keys, done: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let Some(path) = deck_hidraw() else { return };
        let mut dev = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) => return tracing::warn!("boutons arrière : {} illisible ({e})", path.display()),
        };
        tracing::info!("L4 → {:?}, L5 → {:?}", keys.menu, keys.fast);
        let (mut buf, mut was) = ([0u8; 64], (false, false));
        while !done.load(Ordering::Relaxed) {
            let Ok(n) = dev.read(&mut buf) else { break };
            let Some(now) = back_buttons(&buf[..n]) else { continue };
            if let (Some(key), true, false) = (keys.menu, now.0, was.0) {
                xdotool("key", key);
            }
            match keys.fast {
                Some(Fast::Hold(key)) if now.1 != was.1 => xdotool(if now.1 { "keydown" } else { "keyup" }, key),
                Some(Fast::Toggle(key)) if now.1 && !was.1 => xdotool("key", key),
                _ => {}
            }
            was = now;
        }
        // Partie finie L5 enfoncé : la touche ne doit pas rester appuyée.
        if let (Some(Fast::Hold(key)), true) = (keys.fast, was.1) {
            xdotool("keyup", key);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_button_bits() {
        let mut r = [0u8; 64];
        r[..4].copy_from_slice(&[0x01, 0x00, 0x09, 0x40]);
        assert_eq!(back_buttons(&r), Some((false, false)));
        r[13] = 0x02;
        assert_eq!(back_buttons(&r), Some((true, false)));
        r[9] = 0x80;
        assert_eq!(back_buttons(&r), Some((true, true)));
        r[2] = 0x04; // autre type de rapport
        assert_eq!(back_buttons(&r), None);
    }

    #[test]
    fn hotkeys_written() {
        let dir = std::env::temp_dir().join(format!("farfa-hotkeys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("input.cfg"), "[shortcuts]\nfast forward = Tab,NULL\nhard reset = F11,NULL\n").unwrap();
        write_hotkeys("punes", &dir);
        let cfg = std::fs::read_to_string(dir.join("input.cfg")).unwrap();
        assert!(cfg.contains("fast forward=NULL,NULL") && cfg.contains("hold fast forward=Tab,NULL") && cfg.contains("hard reset = F11,NULL"), "{cfg}");
        write_hotkeys("azahar", &dir);
        let ini = std::fs::read_to_string(dir.join("user/config/qt-config.ini")).unwrap();
        assert!(ini.starts_with("[UI]") && ini.contains("Shortcuts\\Main%20Window\\Turbo%20Mode%20%28Hold%29\\KeySeq=Tab"), "{ini}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn emulator_keys() {
        assert_eq!(keys_for("dolphin"), Some(Keys { menu: Some("alt+Return"), fast: Some(Fast::Hold("Tab")) }));
        assert_eq!(keys_for("eden-ssbu").unwrap().fast, Some(Fast::Toggle("ctrl+u")));
        assert_eq!(keys_for("citra"), None);
        let args: Vec<String> = ["-C", "Dolphin.Display.Fullscreen=True", "-b", "-e", "/r.iso"].map(String::from).into();
        assert_eq!(deck_args("dolphin", &args).unwrap(), ["-C", "Dolphin.Display.RenderToMain=True", "-C", "Dolphin.Display.Fullscreen=True", "-e", "/r.iso"]);
        assert_eq!(deck_args("pcsx2", &args), None);
    }
}
