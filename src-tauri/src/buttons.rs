//! Boutons de chaque console émulée, réglables dans la page « Contrôles » (controls.rs), et ce
//! qu'il faut pour les poser dans la configuration d'un émulateur (controllers.rs).
//!
//! La configuration d'un émulateur vaut pour tous ses jeux, alors que les réglages du joueur
//! peuvent ne valoir que pour un seul : [`Posed`] garde ce qui était écrit avant, et le remet au
//! lancement suivant.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::controls::PlayerBinds;
use crate::gamepad::PadInfo;
use crate::language::set_ini_key;

/// Bouton de la console émulée, avec ses réglages par défaut.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleButton {
    pub id: &'static str,
    pub label: &'static str,
    /// Source par défaut à la manette.
    pub pad: &'static str,
    /// Source par défaut au clavier et à la souris.
    pub keys: &'static str,
    /// Clés de l'émulateur qui reçoivent ce bouton.
    #[serde(skip)]
    pub config: &'static [&'static str],
    /// Raccourci de l'émulateur : peut n'avoir aucune touche (source vide), joueur 1 seulement.
    pub hotkey: bool,
}

/// Famille de boutons d'un format de manettes, selon la console du jeu (nom court RomM). `None` :
/// le jeu règle lui-même ses boutons.
pub fn layout_of(format: &str, console: Option<&str>) -> Option<&'static str> {
    Some(match (format.split('|').next().unwrap_or("").trim(), console) {
        ("dolphin", Some("wii")) => "wii",
        ("dolphin", _) => "gc",
        ("eden", _) => "switch",
        ("azahar", _) => "3ds",
        ("melonds", _) => "nds",
        ("mgba", Some("gb" | "gbc")) => "gb",
        ("mgba", _) => "gba",
        ("snes9x", _) => "snes",
        ("punes", _) => "nes",
        ("duckstation", _) => "ps1",
        ("pcsx2", _) => "ps2",
        ("ppsspp", _) => "psp",
        _ => return None,
    })
}

/// Nom affiché de la console d'une famille.
pub fn console_name(layout: &str) -> &'static str {
    match layout {
        "gc" => "GameCube",
        "wii" => "Wii",
        "switch" => "Switch",
        "3ds" => "3DS",
        "nds" => "DS",
        "gb" => "Game Boy",
        "gba" => "GBA",
        "snes" => "Super NES",
        "nes" => "NES",
        "ps1" => "PS1",
        "ps2" => "PS2",
        "psp" => "PSP",
        "pc" => "PC",
        _ => "",
    }
}

type Row = (&'static str, &'static str, &'static str, &'static [&'static str]);

/// Croix lue sur la croix de la manette. Identifiants communs à toutes les familles.
macro_rules! dpad {
    ($label:literal, $up:literal, $down:literal, $left:literal, $right:literal) => {
        [
            ("d-up", concat!($label, " ↑"), "up", &[$up] as &[&str]),
            ("d-down", concat!($label, " ↓"), "down", &[$down]),
            ("d-left", concat!($label, " ←"), "left", &[$left]),
            ("d-right", concat!($label, " →"), "right", &[$right]),
        ]
    };
}

/// Boutons d'une famille, dans l'ordre d'affichage (vide : famille inconnue).
///
/// Les sticks des émulateurs Switch et 3DS n'y sont pas : ils se règlent d'un bloc (deux axes),
/// pas direction par direction.
pub fn buttons_of(layout: &str) -> Vec<ConsoleButton> {
    let rows: Vec<Row> = match layout {
        "gc" => return crate::controls::gc_buttons(),
        "wii" => [
            &[
                ("a", "A", "east", &["Buttons/A"] as &[&str]),
                ("b", "B", "rb", &["Buttons/B"]),
                ("1", "1", "west", &["Buttons/1"]),
                ("2", "2", "south", &["Buttons/2"]),
                ("minus", "−", "select", &["Buttons/-"]),
                ("plus", "+", "start", &["Buttons/+"]),
                ("home", "Home", "mode", &["Buttons/Home"]),
                ("shake", "Secouer", "lb", &["Shake/X", "Shake/Y", "Shake/Z"]),
            ] as &[Row],
            &dpad!("Croix", "D-Pad/Up", "D-Pad/Down", "D-Pad/Left", "D-Pad/Right"),
            &[
                ("ir-up", "Pointeur ↑", "ry-", &["IR/Up"]),
                ("ir-down", "Pointeur ↓", "ry+", &["IR/Down"]),
                ("ir-left", "Pointeur ←", "rx-", &["IR/Left"]),
                ("ir-right", "Pointeur →", "rx+", &["IR/Right"]),
            ],
        ]
        .concat(),
        "switch" => [
            &[
                ("a", "A", "east", &["button_a"] as &[&str]),
                ("b", "B", "south", &["button_b"]),
                ("x", "X", "north", &["button_x"]),
                ("y", "Y", "west", &["button_y"]),
                ("l", "L", "lb", &["button_l"]),
                ("r", "R", "rb", &["button_r"]),
                ("zl", "ZL", "lt", &["button_zl"]),
                ("zr", "ZR", "rt", &["button_zr"]),
                ("minus", "−", "select", &["button_minus"]),
                ("plus", "+", "start", &["button_plus"]),
                ("home", "Home", "mode", &["button_home"]),
                ("ls", "Clic stick gauche", "ls", &["button_lstick"]),
                ("rs", "Clic stick droit", "rs", &["button_rstick"]),
            ] as &[Row],
            &dpad!("Croix", "button_dup", "button_ddown", "button_dleft", "button_dright"),
        ]
        .concat(),
        "3ds" => [
            &[
                ("a", "A", "east", &["button_a"] as &[&str]),
                ("b", "B", "south", &["button_b"]),
                ("x", "X", "north", &["button_x"]),
                ("y", "Y", "west", &["button_y"]),
                ("l", "L", "lb", &["button_l"]),
                ("r", "R", "rb", &["button_r"]),
                ("zl", "ZL", "lt", &["button_zl"]),
                ("zr", "ZR", "rt", &["button_zr"]),
                ("select", "Select", "select", &["button_select"]),
                ("start", "Start", "start", &["button_start"]),
                ("home", "Home", "mode", &["button_home"]),
            ] as &[Row],
            &dpad!("Croix", "button_up", "button_down", "button_left", "button_right"),
        ]
        .concat(),
        "nds" | "snes" | "gba" | "gb" => {
            let mut rows: Vec<Row> = vec![("a", "A", "east", &["A"]), ("b", "B", "south", &["B"])];
            if matches!(layout, "nds" | "snes") {
                rows.extend([("x", "X", "north", &["X"] as &[&str]), ("y", "Y", "west", &["Y"])]);
            }
            if layout != "gb" {
                rows.extend([("l", "L", "lb", &["L"] as &[&str]), ("r", "R", "rb", &["R"])]);
            }
            rows.extend([("select", "Select", "select", &["Select"] as &[&str]), ("start", "Start", "start", &["Start"])]);
            rows.extend(dpad!("Croix", "Up", "Down", "Left", "Right"));
            if layout == "nds" {
                rows.push(("screens", "Échanger les écrans", "rt", &["HK_SwapScreens", "HK_SwapScreenEmphasis"]));
            }
            rows
        }
        // Par défaut, puNES dirige avec le stick gauche.
        "nes" => vec![
            ("a", "A", "east", &["A"]),
            ("b", "B", "south", &["B"]),
            ("turbo-a", "A turbo", "north", &["TurboA"]),
            ("turbo-b", "B turbo", "west", &["TurboB"]),
            ("select", "Select", "select", &["Select"]),
            ("start", "Start", "start", &["Start"]),
            ("d-up", "Croix ↑", "ly-", &["Up"]),
            ("d-down", "Croix ↓", "ly+", &["Down"]),
            ("d-left", "Croix ←", "lx-", &["Left"]),
            ("d-right", "Croix →", "lx+", &["Right"]),
        ],
        "ps1" | "ps2" | "psp" => {
            let mut rows: Vec<Row> = vec![
                ("cross", "Croix", "south", &["Cross"]),
                ("circle", "Rond", "east", &["Circle"]),
                ("square", "Carré", "west", &["Square"]),
                ("triangle", "Triangle", "north", &["Triangle"]),
            ];
            rows.extend([("select", "Select", "select", &["Select"] as &[&str]), ("start", "Start", "start", &["Start"])]);
            rows.extend(dpad!("Flèche", "Up", "Down", "Left", "Right"));
            if layout == "psp" {
                rows.extend([
                    ("l", "L", "lb", &["L"] as &[&str]),
                    ("r", "R", "rb", &["R"]),
                    ("up", "Stick ↑", "ly-", &["An.Up"]),
                    ("down", "Stick ↓", "ly+", &["An.Down"]),
                    ("left", "Stick ←", "lx-", &["An.Left"]),
                    ("right", "Stick →", "lx+", &["An.Right"]),
                ]);
            } else {
                rows.extend([
                    ("l1", "L1", "lb", &["L1"] as &[&str]),
                    ("r1", "R1", "rb", &["R1"]),
                    ("l2", "L2", "lt", &["L2"]),
                    ("r2", "R2", "rt", &["R2"]),
                    ("l3", "L3", "ls", &["L3"]),
                    ("r3", "R3", "rs", &["R3"]),
                    ("up", "Stick G ↑", "ly-", &["LUp"]),
                    ("down", "Stick G ↓", "ly+", &["LDown"]),
                    ("left", "Stick G ←", "lx-", &["LLeft"]),
                    ("right", "Stick G →", "lx+", &["LRight"]),
                    ("r-up", "Stick D ↑", "ry-", &["RUp"]),
                    ("r-down", "Stick D ↓", "ry+", &["RDown"]),
                    ("r-left", "Stick D ←", "rx-", &["RLeft"]),
                    ("r-right", "Stick D →", "rx+", &["RRight"]),
                ]);
            }
            rows
        }
        // Manette Xbox virtuelle des jeux PC (virtual_pad.rs), sans fichier à écrire.
        crate::virtual_pad::LAYOUT => [
            &[
                ("a", "A", "south", &[] as &[&str]),
                ("b", "B", "east", &[]),
                ("x", "X", "west", &[]),
                ("y", "Y", "north", &[]),
                ("back", "Back", "select", &[]),
                ("start", "Start", "start", &[]),
                ("guide", "Xbox", "mode", &[]),
                ("d-up", "Croix ↑", "up", &[]),
                ("d-down", "Croix ↓", "down", &[]),
                ("d-left", "Croix ←", "left", &[]),
                ("d-right", "Croix →", "right", &[]),
                ("lb", "LB", "lb", &[]),
                ("rb", "RB", "rb", &[]),
                ("lt", "LT", "lt", &[]),
                ("rt", "RT", "rt", &[]),
                ("ls", "Clic stick G", "ls", &[]),
                ("rs", "Clic stick D", "rs", &[]),
            ] as &[Row],
            &[
                ("up", "Stick G ↑", "ly-", &[]),
                ("down", "Stick G ↓", "ly+", &[]),
                ("left", "Stick G ←", "lx-", &[]),
                ("right", "Stick G →", "lx+", &[]),
                ("r-up", "Stick D ↑", "ry-", &[]),
                ("r-down", "Stick D ↓", "ry+", &[]),
                ("r-left", "Stick D ←", "rx-", &[]),
                ("r-right", "Stick D →", "rx+", &[]),
            ],
        ]
        .concat(),
        _ => Vec::new(),
    };
    rows.into_iter().map(|(id, label, pad, config)| ConsoleButton { id, label, pad, keys: "", config, hotkey: false }).collect()
}

/// Ce que l'émulateur doit recevoir : chaque clé avec la traduction (`expr`) de la source choisie,
/// ou de celle par défaut. Une source que l'émulateur ne sait pas lire est laissée de côté.
pub fn wanted(layout: &str, mine: &PlayerBinds, expr: impl Fn(&str) -> Option<String>) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    for b in buttons_of(layout) {
        let source = mine.pad.get(b.id).map_or(b.pad, String::as_str);
        if let Some(value) = expr(source) {
            out.extend(b.config.iter().map(|k| (*k, value.clone())));
        }
    }
    out
}

/// Entrée brute de la manette (numéros SDL du joystick).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Raw<'a> {
    Button(i64),
    Hat(i64, &'a str),
    /// `positive` : sens du stick. Une gâchette (`trigger`) va du repos (−) à l'appui (+).
    Axis { axis: i64, positive: bool, trigger: bool },
}

/// Où cette manette lit une source (`south`, `lx-`…).
pub fn raw<'a>(pad: &'a PadInfo, source: &str) -> Option<Raw<'a>> {
    let (element, positive) = match source {
        "lb" => ("leftshoulder", true),
        "rb" => ("rightshoulder", true),
        "lt" => ("lefttrigger", true),
        "rt" => ("righttrigger", true),
        "select" => ("back", true),
        "mode" => ("guide", true),
        "ls" => ("leftstick", true),
        "rs" => ("rightstick", true),
        "up" => ("dpup", true),
        "down" => ("dpdown", true),
        "left" => ("dpleft", true),
        "right" => ("dpright", true),
        "lx-" => ("leftx", false),
        "lx+" => ("leftx", true),
        "ly-" => ("lefty", false),
        "ly+" => ("lefty", true),
        "rx-" => ("rightx", false),
        "rx+" => ("rightx", true),
        "ry-" => ("righty", false),
        "ry+" => ("righty", true),
        "south" | "east" | "west" | "north" | "start" => (source, true),
        _ => return None,
    };
    let input = pad.bindings.iter().find(|(k, _)| *k == element)?.1.as_str();
    if let Some(b) = input.strip_prefix("button:") {
        return b.parse().ok().map(Raw::Button);
    }
    if let Some((h, d)) = input.strip_prefix("hat:").and_then(|h| h.split_once(",direction:")) {
        return Some(Raw::Hat(h.parse().ok()?, d));
    }
    let axis = input.strip_prefix("axis:")?.split(',').next()?.parse().ok()?;
    Some(Raw::Axis { axis, positive, trigger: element.ends_with("trigger") })
}

/// Valeurs d'avant, par section puis par clé (`None` : la clé n'existait pas).
type Before = BTreeMap<String, BTreeMap<String, Option<String>>>;

#[derive(Default, Serialize, Deserialize)]
struct Data {
    /// Dernière manette posée pour chaque joueur.
    #[serde(default)]
    pads: BTreeMap<String, String>,
    #[serde(default)]
    files: BTreeMap<String, Before>,
}

/// Ce que le launcher a changé pour un jeu dans la configuration d'un émulateur, gardé dans le
/// dossier de l'émulateur. Les fichiers y ont un nom court, jamais un chemin : ce carnet ne peut
/// pas faire écrire ailleurs.
pub struct Posed {
    path: PathBuf,
    data: Data,
    /// Aucun carnet encore : une version d'avant a pu laisser les réglages d'un jeu en place.
    pub first: bool,
}

impl Posed {
    pub fn open(exe_dir: &Path) -> Self {
        let path = exe_dir.join(crate::install::extract::INTERNAL_DIR).join("commandes.json");
        let text = std::fs::read_to_string(&path);
        let data = text.as_ref().ok().and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
        Self { first: text.is_err(), path, data }
    }

    /// Remet ce que le jeu précédent avait changé dans ce fichier.
    pub fn undo(&mut self, file: &str, text: &str) -> String {
        let mut text = text.to_string();
        for (section, keys) in self.data.files.remove(file).unwrap_or_default() {
            for (key, before) in keys {
                text = match before {
                    Some(v) => set_ini_key(&text, Some(&section), &key, &v),
                    None => remove(&text, &section, &key),
                };
            }
        }
        text
    }

    /// Retient ce qui change entre `base` (sans les réglages du joueur) et `text` (avec).
    pub fn record(&mut self, file: &str, base: &str, text: &str) {
        let old = entries(base);
        let mut changes = Before::new();
        for ((section, key), value) in entries(text) {
            let before = old.get(&(section.clone(), key.clone()));
            if before != Some(&value) {
                changes.entry(section).or_default().insert(key, before.cloned());
            }
        }
        if !changes.is_empty() {
            self.data.files.insert(file.to_string(), changes);
        }
    }

    /// Vrai si ce joueur a la même manette qu'au dernier lancement ; retient la nouvelle.
    pub fn same_pad(&mut self, player: usize, pad: &str) -> bool {
        self.data.pads.insert(player.to_string(), pad.to_string()).as_deref() == Some(pad)
    }

    pub fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string(&self.data).map_err(|e| e.to_string())?;
        if std::fs::read_to_string(&self.path).is_ok_and(|t| t == text) {
            return Ok(());
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        crate::safe_file::write_atomic(&self.path, &text).map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

/// (section, clé) → valeur de tout un fichier INI ou TOML.
fn entries(text: &str) -> BTreeMap<(String, String), String> {
    let mut section = String::new();
    let mut out = BTreeMap::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
        } else if let Some((k, v)) = line.split_once('=') {
            out.entry((section.clone(), k.trim().to_string())).or_insert_with(|| v.trim().to_string());
        }
    }
    out
}

fn remove(text: &str, section: &str, key: &str) -> String {
    let mut current = "";
    text.split_inclusive('\n')
        .filter(|line| {
            let t = line.trim();
            if t.starts_with('[') && t.ends_with(']') {
                current = t[1..t.len() - 1].trim();
            }
            !(current == section && t.split_once('=').is_some_and(|(k, _)| k.trim() == key))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYOUTS: [&str; 12] = ["gc", "wii", "switch", "3ds", "nds", "gba", "gb", "snes", "nes", "ps1", "ps2", "psp"];

    #[test]
    fn layouts_are_sound() {
        for layout in LAYOUTS {
            let list = buttons_of(layout);
            assert!(!list.is_empty() && !console_name(layout).is_empty(), "{layout}");
            // Un identifiant ou une source par défaut en double casserait l'échange de deux boutons.
            for field in [|b: &ConsoleButton| b.id, |b: &ConsoleButton| b.pad] {
                let mut seen: Vec<_> = list.iter().map(field).collect();
                seen.sort_unstable();
                seen.dedup();
                assert_eq!(seen.len(), list.len(), "{layout}");
            }
        }
        assert_eq!(layout_of("dolphin | joueurs=2", Some("wii")), Some("wii"));
        assert_eq!(layout_of("dolphin", None), Some("gc"));
        assert_eq!(layout_of("aurora | dir=x", None), None);
    }

    #[test]
    fn posed_then_undone() {
        let dir = std::env::temp_dir().join(format!("farfa-posed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let base = "[A]\nx = 1\ny = 2\n[B]\nx = 3\n";
        let text = set_ini_key(&set_ini_key(base, Some("A"), "x", "9"), Some("A"), "An.Up", "7");
        let mut p = Posed::open(&dir);
        assert!(p.first);
        p.record("f", base, &text);
        assert!(!p.same_pad(1, "g"));
        p.save().unwrap();
        let mut p = Posed::open(&dir);
        assert!(!p.first && p.same_pad(1, "g"));
        // L'émulateur a pu réécrire le fichier entre-temps.
        assert_eq!(p.undo("f", &text.replace("x=9", "x = 9")), "[A]\nx=1\ny = 2\n[B]\nx = 3\n");
        assert_eq!(p.undo("f", &text), text, "une seule fois");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
