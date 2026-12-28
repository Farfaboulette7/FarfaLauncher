//! Français par défaut. Chaque recomp a sa façon de choisir sa langue : FarfaRomManager
//! décrit la sienne (fichier de réglages, clé, valeur) et le launcher la pose avant le
//! lancement. Une fois par installation : le joueur reste libre d'en changer ensuite.
//!
//! Sous Linux, tout jeu lancé reçoit aussi une locale française : beaucoup de jeux et
//! Proton choisissent leur langue d'après elle.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::install::extract::INTERNAL_DIR;

/// Règles déjà posées pour cette installation (leur signature).
const APPLIED_FILE: &str = "langue";
/// Locale donnée aux jeux sous Linux.
#[cfg(all(unix, not(target_os = "macos")))]
const LINUX_LOCALE: &str = "fr_FR.UTF-8";

/// Une règle de FarfaRomManager.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageRule {
    /// `windows`, `linux` ; absent : tous les systèmes.
    #[serde(default)]
    pub system: Option<String>,
    /// `env`, `ini` (et TOML), `kv` (« clé valeur »), `json`.
    pub format: String,
    /// Fichier de réglages, avec `{exedir}`, `{appdata}`, `{config}`, `{documents}`.
    #[serde(default)]
    pub file: Option<String>,
    /// `section.clé` (ini), `a/b` (json), ou nom de la variable (env).
    pub key: String,
    /// Écrite telle quelle (ini, kv), lue comme du JSON (json).
    pub value: String,
    /// Valeur quand le joueur choisit « English » (OpenSmash : `en-US`). Absente : pas de choix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub english: Option<String>,
}

/// Langue choisie par le joueur pour cette installation (« English » dans les informations du jeu).
const CHOICE_FILE: &str = "langue-choix";

/// `en` si le joueur a choisi l'anglais pour ce jeu, sinon `fr`.
pub fn choice(game_dir: &Path) -> &'static str {
    match std::fs::read_to_string(game_dir.join(INTERNAL_DIR).join(CHOICE_FILE)) {
        Ok(t) if t.trim() == "en" => "en",
        _ => "fr",
    }
}

/// Mémorise la langue choisie ; elle est posée au prochain lancement.
pub fn set_choice(game_dir: &Path, lang: &str) -> std::io::Result<()> {
    let file = game_dir.join(INTERNAL_DIR).join(CHOICE_FILE);
    if lang == "en" {
        std::fs::create_dir_all(game_dir.join(INTERNAL_DIR))?;
        std::fs::write(file, "en")
    } else {
        match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// Le jeu propose-t-il l'anglais sur ce système ?
pub fn offers_english(rules: &[LanguageRule]) -> bool {
    rules.iter().any(|r| r.for_this_system() && r.english.is_some())
}

/// Nom de ce système dans les fichiers du gestionnaire.
pub fn current_system() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

impl LanguageRule {
    fn for_this_system(&self) -> bool {
        self.system.as_deref().is_none_or(|s| s == current_system())
    }
}

/// Variables d'environnement à donner au jeu, et fichiers posés si ce n'est pas déjà fait.
pub fn prepare(game_dir: &Path, exe_dir: &Path, rules: &[LanguageRule]) -> Vec<(String, String)> {
    // Anglais choisi : sa valeur à la place du français. La signature change, le fichier est réécrit.
    let english = choice(game_dir) == "en";
    let rules: Vec<LanguageRule> = rules
        .iter()
        .filter(|r| r.for_this_system())
        .map(|r| {
            let mut r = r.clone();
            if let (true, Some(en)) = (english, &r.english) {
                r.value = en.clone();
            }
            r
        })
        .collect();
    let rules: Vec<&LanguageRule> = rules.iter().collect();
    // `{exedir}` dans une variable : le dossier de l'exécutable (Savage Wind sous Linux y garde ses données).
    let env = rules
        .iter()
        .filter(|r| r.format == "env")
        .map(|r| (r.key.clone(), r.value.replace("{exedir}", &exe_dir.to_string_lossy())))
        .collect();
    let files: Vec<&LanguageRule> = rules.into_iter().filter(|r| r.format != "env").collect();
    if files.is_empty() {
        return env;
    }
    let marker = game_dir.join(INTERNAL_DIR).join(APPLIED_FILE);
    let signature = serde_json::to_string(&files).unwrap_or_default();
    if std::fs::read_to_string(&marker).ok().as_deref() == Some(signature.as_str()) {
        return env;
    }
    let mut all_done = true;
    for rule in files {
        match apply(rule, exe_dir) {
            Ok(path) => tracing::info!("langue : {} = {} dans {}", rule.key, rule.value, path.display()),
            Err(e) => {
                all_done = false;
                tracing::warn!("langue non posée ({} {}) : {e}", rule.format, rule.key);
            }
        }
    }
    if all_done {
        if let Err(e) = std::fs::write(&marker, signature) {
            tracing::warn!("langue posée mais non mémorisée : {e}");
        }
    }
    env
}

/// Sous Linux : locale française, sauf si le système en a déjà une.
pub fn linux_locale(cmd: &mut std::process::Command) {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let current = std::env::var("LC_ALL").ok().filter(|v| !v.is_empty()).or_else(|| std::env::var("LANG").ok());
        if current.as_deref().is_some_and(|l| l.starts_with("fr")) {
            return;
        }
        cmd.env("LANG", LINUX_LOCALE).env("LANGUAGE", "fr").env("LC_MESSAGES", LINUX_LOCALE).env_remove("LC_ALL");
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    let _ = cmd;
}

/// `{exedir}` dans une valeur : le dossier de l'exécutable (le dossier du jeu à donner au launcher
/// d'une recomp). En JSON, le chemin est échappé pour rester dans sa chaîne.
fn expand_value(value: &str, format: &str, exe_dir: &Path) -> String {
    if !value.contains("{exedir}") {
        return value.to_string();
    }
    let dir = exe_dir.to_string_lossy();
    let dir = if format == "json" { serde_json::to_string(dir.as_ref()).unwrap_or_default().trim_matches('"').to_string() } else { dir.into_owned() };
    value.replace("{exedir}", &dir)
}

fn apply(rule: &LanguageRule, exe_dir: &Path) -> Result<PathBuf, String> {
    let file = rule.file.as_deref().ok_or("fichier manquant")?;
    let path = expand(file, exe_dir).ok_or("dossier introuvable")?;
    let old = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let value = expand_value(&rule.value, &rule.format, exe_dir);
    let new = match rule.format.as_str() {
        "ini" => set_ini(&old, &rule.key, &value),
        "kv" => set_kv(&old, &rule.key, &value),
        "json" => set_json(&old, &rule.key, &value)?,
        other => return Err(format!("format inconnu : {other}")),
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, new).map_err(|e| e.to_string())?;
    Ok(path)
}

/// `{exedir}/…`, `{appdata}/…`, `{config}/…` ou `{documents}/…` en chemin de ce système.
pub fn expand(file: &str, exe_dir: &Path) -> Option<PathBuf> {
    let (var, rest) = file.strip_prefix('{').and_then(|f| f.split_once('}'))?;
    let base = match var {
        "exedir" => exe_dir.to_path_buf(),
        "appdata" => appdata()?,
        "localappdata" => local_appdata()?,
        "config" => config_dir()?,
        "documents" => documents()?,
        _ => return None,
    };
    // Jamais en dehors du dossier de départ (faille SL4) : après le joker, seulement `/nom/nom…`.
    let rest = rest.strip_prefix('/')?;
    if !is_simple_relative(rest) {
        return None;
    }
    let path = rest.split('/').fold(base.clone(), |p, part| p.join(part));
    // Seconde barrière, sur le chemin final (les variables comme `{region}` ou `{titleid}` sont
    // remplacées avant l'appel) : chaque morceau ajouté est un nom ordinaire, le résultat reste
    // dans la base, et aucun morceau n'est un dossier protégé (Démarrage, autostart, .ssh…),
    // quelle que soit la clé de la fiche.
    let added = path.strip_prefix(&base).ok()?;
    for part in added.components() {
        let std::path::Component::Normal(name) = part else { return None };
        if is_sensitive_name(&name.to_string_lossy()) {
            return None;
        }
    }
    Some(path)
}

/// Chemin relatif simple : des noms séparés par `/`, rien d'autre (faille SL4).
/// Refusés, sous Windows comme sous Linux (même fiche, même résultat) :
/// - `\` : sous Windows, il sépare aussi les dossiers (`..\..\Desktop` passerait) ;
/// - `:` : lecteur (`C:`) ou flux caché NTFS (`a.txt:flux`) ;
/// - un début `/` (chemin absolu), un `//` (morceau vide) ;
/// - un morceau fait seulement de points et d'espaces (`.`, `..`, `...`, `. .`) : Windows
///   enlève les points et espaces de fin, `.. ` y vaudrait `..`.
pub(crate) fn is_simple_relative(rest: &str) -> bool {
    !rest.is_empty()
        && !rest.contains(['\\', ':', '\0'])
        && rest.split('/').all(|part| !part.trim_end_matches(['.', ' ']).is_empty())
}

/// Dossiers où une fiche n'écrit ni ne relie jamais rien (faille SL4), quelle que soit la clé
/// (`lien:`, `langue:`, `manettes:`, `optimiser:`, `sauvegardes:`, `journaux:`…) : un fichier
/// ou un lien y ferait lancer un programme au démarrage de la session ou du shell, ou y
/// prendrait des clés. Comparés sans tenir compte de la casse, à chaque dossier du chemin
/// après le joker. Une seule liste, pour toutes les clés.
/// C'est une liste de refus, donc forcément incomplète : elle ferme les endroits connus, pas
/// tous les dossiers dangereux possibles.
const SENSITIVE: &[&str] = &[
    // Windows : tout `Microsoft` (menu Démarrer, dossier Démarrage, profils…).
    "microsoft",
    "start menu",
    "startup",
    // Profils PowerShell, lancés à chaque ouverture (`{documents}/WindowsPowerShell`).
    "windowspowershell",
    "powershell",
    // Linux / Steam Deck : programmes lancés à l'ouverture de session.
    "autostart",
    "autostart-scripts",
    "systemd",
    "environment.d",
    // KDE (bureau du Steam Deck) : scripts de session, services D-Bus, raccourcis `.desktop`.
    "plasma-workspace",
    "dbus-1",
    "applications",
    // Clés SSH et GPG.
    ".ssh",
    ".gnupg",
    // Fichiers lus par les shells à leur démarrage. Aucun joker ne donne le dossier personnel
    // ($HOME) : gardés seulement par prudence.
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".profile",
    ".zshrc",
    ".zprofile",
    "fish",
];

/// Le chemin (`{appdata}/…`, ou un chemin relatif) touche-t-il un dossier protégé (`SENSITIVE`) ?
/// Seul le joker du début est retiré ; tout le reste est contrôlé morceau par morceau, même
/// après une autre `}` (`{config}/autostart/x}.desktop` est refusé).
pub(crate) fn is_sensitive(pattern: &str) -> bool {
    let rest = match pattern.strip_prefix('{').and_then(|p| p.split_once('}')) {
        Some((_, rest)) => rest,
        None => pattern,
    };
    rest.split('/').any(is_sensitive_name)
}

/// Un seul morceau de chemin est-il un dossier protégé (`SENSITIVE`) ?
/// Un `~` est refusé aussi : sous Windows, le nom court `MICROS~1` désigne `Microsoft`.
/// Les points et espaces de fin sont ignorés : Windows les enlève (`Startup.` = `Startup`).
fn is_sensitive_name(part: &str) -> bool {
    let name = part.trim().trim_end_matches(['.', ' ']).to_lowercase();
    name.contains('~') || SENSITIVE.contains(&name.as_str())
}

fn env_dir(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// `%APPDATA%`, `~/Library/Application Support` sur Mac, `~/.local/share` sous Linux.
fn appdata() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("APPDATA")
    } else if cfg!(target_os = "macos") {
        // Dossier des préférences SDL et de la plupart des portages sur Mac.
        env_dir("HOME").map(|h| h.join("Library").join("Application Support"))
    } else {
        env_dir("XDG_DATA_HOME").or_else(|| env_dir("HOME").map(|h| h.join(".local/share")))
    }
}

/// `%LOCALAPPDATA%`, sinon comme `{appdata}`.
fn local_appdata() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("LOCALAPPDATA")
    } else {
        appdata()
    }
}

/// `%APPDATA%`, `~/.config` sous Linux.
fn config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("APPDATA")
    } else {
        env_dir("XDG_CONFIG_HOME").or_else(|| env_dir("HOME").map(|h| h.join(".config")))
    }
}

/// Documents, même déplacé (OneDrive…).
fn documents() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Com::CoTaskMemFree;
        use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};
        let mut raw: windows_sys::core::PWSTR = std::ptr::null_mut();
        // SAFETY : chemin rendu par le système, libéré une fois copié.
        unsafe {
            if SHGetKnownFolderPath(&FOLDERID_Documents, 0, std::ptr::null_mut(), &mut raw) == 0 && !raw.is_null() {
                let len = (0..).take_while(|&i| *raw.add(i) != 0).count();
                let path = PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(raw, len)));
                CoTaskMemFree(raw as *const _);
                return Some(path);
            }
        }
        env_dir("USERPROFILE").map(|h| h.join("Documents"))
    }
    #[cfg(not(windows))]
    env_dir("HOME").map(|h| h.join("Documents"))
}

/// INI ou TOML : `section.clé` (ou `clé` avant toute section), remplacée ou ajoutée.
pub(crate) fn set_ini(text: &str, key: &str, value: &str) -> String {
    match key.rsplit_once('.') {
        Some((s, n)) => set_ini_key(text, Some(s), n, value),
        None => set_ini_key(text, None, key, value),
    }
}

/// Comme [`set_ini`], pour une clé qui contient elle-même un point (`An.Up` de PPSSPP).
pub(crate) fn set_ini_key(text: &str, section: Option<&str>, name: &str, value: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut current: Option<String> = None;
    let mut section_end = None;
    for (i, line) in lines.iter_mut().enumerate() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            if section_end.is_none() && current.as_deref() == section {
                section_end = Some(i);
            }
            current = Some(t[1..t.len() - 1].trim().to_string());
            continue;
        }
        if current.as_deref() == section && t.split(['=']).next().map(str::trim) == Some(name) && t.contains('=') {
            *line = format!("{name}={value}");
            return join_lines(lines, text);
        }
    }
    let entry = format!("{name}={value}");
    let seen = section.is_none() || text.lines().any(|l| l.trim() == format!("[{}]", section.unwrap_or_default()));
    match (section, seen) {
        // Section présente : à sa fin (avant la suivante, ou en fin de fichier).
        (Some(_), true) => lines.insert(section_end.unwrap_or(lines.len()), entry),
        (Some(s), false) => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{s}]"));
            lines.push(entry);
        }
        // Sans section : avant la première.
        (None, _) => {
            let first = lines.iter().position(|l| l.trim().starts_with('[')).unwrap_or(lines.len());
            lines.insert(first, entry);
        }
    }
    join_lines(lines, text)
}

/// Une ligne « clé valeur » par réglage (sm64coopdx).
pub(crate) fn set_kv(text: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    match lines.iter_mut().find(|l| l.split_whitespace().next() == Some(key)) {
        Some(line) => *line = format!("{key} {value}"),
        None => lines.push(format!("{key} {value}")),
    }
    join_lines(lines, text)
}

/// `a/b` : objets imbriqués ; une clé à point (`game.language`) reste une seule clé.
pub(crate) fn set_json(text: &str, key: &str, value: &str) -> Result<String, String> {
    let mut doc: serde_json::Value = if text.trim().is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(text).map_err(|e| format!("JSON illisible : {e}"))?
    };
    let value: serde_json::Value = serde_json::from_str(value).map_err(|e| format!("valeur JSON invalide : {e}"))?;
    let mut node = &mut doc;
    let parts: Vec<&str> = key.split('/').collect();
    for (i, part) in parts.iter().enumerate() {
        let obj = node.as_object_mut().ok_or("réglages JSON inattendus")?;
        if i == parts.len() - 1 {
            obj.insert(part.to_string(), value);
            break;
        }
        node = obj.entry(part.to_string()).or_insert_with(|| serde_json::json!({}));
    }
    serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())
}

pub(crate) fn join_lines(lines: Vec<String>, original: &str) -> String {
    let newline = if original.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = lines.join(newline);
    out.push_str(newline);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_and_toml() {
        // Clé déjà là : remplacée, le reste intact.
        assert_eq!(set_ini("[game]\nlang=\"en\"\nx=1\n", "game.lang", "\"fr\""), "[game]\nlang=\"fr\"\nx=1\n");
        // Section présente sans la clé : ajoutée dans la section, pas dans la suivante.
        assert_eq!(set_ini("[game]\nx=1\n[video]\ny=2\n", "game.language", "\"fr\""), "[game]\nx=1\nlanguage=\"fr\"\n[video]\ny=2\n");
        // Section absente : créée.
        assert_eq!(set_ini("[video]\ny=2\n", "game.language", "\"fr\""), "[video]\ny=2\n\n[game]\nlanguage=\"fr\"\n");
        // Sans section (larecomp.ini), espaces autour du = acceptés.
        assert_eq!(set_ini("volume = 1\nlanguage = auto\n", "language", "fr"), "volume = 1\nlanguage=fr\n");
        assert_eq!(set_ini("", "language", "fr"), "language=fr\n");
        assert_eq!(set_ini("a=1\r\n", "language", "fr"), "a=1\r\nlanguage=fr\r\n");
        assert_eq!(set_ini("a=1\n[s]\nb=2\n", "language", "fr"), "a=1\nlanguage=fr\n[s]\nb=2\n");
        // « languageX » n'est pas « language ».
        assert_eq!(set_ini("languageX=1\n", "language", "fr"), "languageX=1\nlanguage=fr\n");
    }

    #[test]
    fn key_value_lines() {
        assert_eq!(set_kv("fullscreen true\nlanguage English\n", "language", "French"), "fullscreen true\nlanguage French\n");
        assert_eq!(set_kv("", "language", "French"), "language French\n");
    }

    #[test]
    fn json_settings() {
        // Clé plate à point (Dusklight) et chemin imbriqué (SMS Launcher).
        assert_eq!(serde_json::from_str::<serde_json::Value>(&set_json(r#"{"game.language":0,"a":1}"#, "game.language", "2").unwrap()).unwrap(), serde_json::json!({"game.language": 2, "a": 1}));
        assert_eq!(serde_json::from_str::<serde_json::Value>(&set_json("", "settings/language", "\"fr\"").unwrap()).unwrap(), serde_json::json!({"settings": {"language": "fr"}}));
        assert!(set_json("pas du json", "a", "1").is_err());
    }

    #[test]
    fn paths_stay_inside_their_folder() {
        let exe = Path::new("jeu");
        assert_eq!(expand("{exedir}/larecomp.ini", exe), Some(exe.join("larecomp.ini")));
        assert_eq!(expand("{exedir}/../x", exe), None);
        let d = Path::new(r"C:\Jeux\Pokopia");
        assert_eq!(expand_value(r#""{exedir}""#, "json", d), r#""C:\\Jeux\\Pokopia""#);
        assert_eq!(expand_value("{exedir}/x", "ini", d), r"C:\Jeux\Pokopia/x");
        assert_eq!(expand_value("fr", "json", d), "fr");
        assert_eq!(expand("{inconnu}/x", exe), None);
        assert_eq!(expand("/etc/x", exe), None);
    }

    // Faille SL4 : chaque contournement connu donne `None`, sous Windows comme sous Linux.
    #[test]
    fn sl4_no_way_out_of_the_folder() {
        let exe = Path::new("jeu");
        let refused = [
            // Les deux exemples de l'audit.
            r"{appdata}/..\..\Desktop\a.txt",
            r"{appdata}/C:\Windows\x.ini",
            // `\`, lecteur, flux NTFS, chemin absolu, `//`.
            r"{exedir}/a\b.ini",
            r"{exedir}/..\x",
            "{exedir}/C:/Windows/x.ini",
            "{exedir}/C:x.ini",
            "{exedir}/a.txt:flux",
            "{exedir}//etc/passwd",
            "{exedir}x",
            "{exedir}",
            "{exedir}/",
            // `..` et `.` sous toutes leurs formes.
            "{exedir}/..",
            "{exedir}/a/../../x",
            "{exedir}/./x",
            "{exedir}/a/.",
            "{exedir}/.../x",
            "{exedir}/.. /x",
            "{exedir}/. ./x",
            "{documents}/../x",
            "{config}/../../.ssh/authorized_keys",
            "{localappdata}/../Roaming/x",
        ];
        for path in refused {
            assert_eq!(expand(path, exe), None, "{path} doit être refusé");
        }
    }

    // Faille SL4 : `langue:` (et toute clé passant par `expand`) n'écrit jamais dans un
    // dossier protégé, quelle que soit la casse.
    #[test]
    fn sl4_language_rule_never_writes_in_startup() {
        let base = std::env::temp_dir().join(format!("farfa-langue-sl4-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        for file in [
            "{appdata}/Microsoft/Windows/Start Menu/Programs/Startup/x.bat",
            "{exedir}/Microsoft/Windows/Start Menu/Programs/Startup/x.bat",
            "{exedir}/startup/x.bat",
            "{exedir}/STARTUP./x.bat",
            "{config}/autostart/x.desktop",
            "{exedir}/autostart/x.desktop",
            "{exedir}/.ssh/authorized_keys",
            "{exedir}/MICROS~1/x.ini",
            // Relecture : une `}` dans le reste du chemin ne cache plus le dossier protégé.
            "{appdata}/Microsoft/Windows/Start Menu/Programs/Startup/x}.bat",
            "{config}/autostart/x}.desktop",
            "{exedir}/autostart/x}.desktop",
            "{exedir}/a}/startup/x.bat",
            // KDE (Steam Deck).
            "{config}/plasma-workspace/env/x.sh",
            "{config}/autostart-scripts/x.sh",
            "{appdata}/dbus-1/services/x.service",
            "{appdata}/applications/x.desktop",
        ] {
            let rule = LanguageRule { system: None, format: "ini".into(), file: Some(file.into()), key: "a".into(), value: "1".into(), english: None };
            assert_eq!(apply(&rule, &base), Err("dossier introuvable".to_string()), "{file} doit être refusé");
            assert_eq!(expand(file, &base), None);
        }
        // Rien n'a été écrit dans le dossier du jeu.
        assert_eq!(std::fs::read_dir(&base).unwrap().count(), 0);
        std::fs::remove_dir_all(&base).unwrap();
    }

    // Chemins des fiches réelles du gestionnaire (recomps/ et emulateurs/, 24/11/2026) : tous
    // passent encore, et restent dans leur dossier de départ.
    #[test]
    fn sl4_real_sheets_still_work() {
        let exe = Path::new("jeu");
        let real = [
            "{appdata}/bbport-launcher/settings.json",
            "{appdata}/bbport-launcher",
            "{appdata}/bbport/mods",
            "{appdata}/TwilitRealm/Dusklight/config.json",
            "{appdata}/TwilitRealm/Dusklight",
            "{documents}/MarioWiiSaveData/Config.toml",
            "{documents}/MarioWiiSaveData",
            "{appdata}/WiiCompiled/Config.toml",
            "{appdata}/WiiCompiled",
            "{appdata}/ttyd",
            "{appdata}/ttyd/mods",
            "{appdata}/org.pkp-recomp.launcher/launcher.json",
            "{appdata}/org.pkp-recomp.launcher",
            "{appdata}/sm64coopdx/sm64config.txt",
            "{appdata}/sm64coopdx",
            "{appdata}/SMB1R/settings.cfg",
            "{appdata}/SMB1R",
            "{config}/SMS Launcher/preferences.json",
            "{config}/SMS Launcher",
            "{appdata}/melee-pc",
            "{appdata}/HWDER/mods",
            "{appdata}/dolphin-emu/GC/{region}/Card A",
            "{appdata}/dolphin-emu/Wii/title/00010000",
            "{appdata}/lichii/_",
            "{appdata}/puNES/prb",
            "{appdata}/mGBA/config.ini",
            "{config}/dolphin-emu",
            "{config}/dolphin-emu/Dolphin.ini",
            "{config}/melonDS/melonDS.toml",
            "{config}/mgba/config.ini",
            "{config}/ppsspp/PSP/SAVEDATA",
            "{config}/ppsspp/PSP/SYSTEM/ppsspp.ini",
            "{config}/puNES/puNES.cfg",
            "{config}/snes9x/snes9x.conf",
            "{exedir}/mkw.ini",
            "{exedir}/SMS-Launcher-Portable/preferences.json",
            "{exedir}/config/display.ini",
            "{exedir}/larecomp.ini",
            "{exedir}/user/config/qt-config.ini",
            "{exedir}/user/config/custom/0100F2C0115B6000.ini",
            "{exedir}/User/Config/Dolphin.ini",
            "{exedir}/settings.ini",
            "{exedir}/portable/melonDS.toml",
            "{exedir}/config.ini",
            "{exedir}/PCSX2/inis/PCSX2.ini",
            "{exedir}/memstick/PSP/SYSTEM/ppsspp.ini",
            "{exedir}/puNES.cfg",
            "{exedir}/snes9x.conf",
            "{exedir}/saves",
            "{exedir}/user/log/_",
            "{exedir}/jeu/logs/_",
            "{exedir}/build/play.prev.log",
            "{exedir}/boiii/minidumps/_",
        ];
        for path in real {
            let (var, rest) = path[1..].split_once("}/").unwrap();
            let base = match var {
                "exedir" => Some(exe.to_path_buf()),
                "appdata" => appdata(),
                "config" => config_dir(),
                "documents" => documents(),
                _ => unreachable!(),
            };
            // Machine de test sans ce dossier (variable absente) : rien à vérifier.
            let Some(base) = base else { continue };
            let expected = rest.split('/').fold(base, |p, part| p.join(part));
            assert_eq!(expand(path, exe), Some(expected), "{path} doit passer");
        }
    }

    #[test]
    fn applies_once_per_installation() {
        let base = std::env::temp_dir().join(format!("farfa-langue-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(base.join(INTERNAL_DIR)).unwrap();
        let rules = vec![
            LanguageRule { system: None, format: "ini".into(), file: Some("{exedir}/larecomp.ini".into()), key: "language".into(), value: "fr".into(), english: None },
            LanguageRule { system: None, format: "env".into(), file: None, key: "MHGU_LANG".into(), value: "fr".into(), english: None },
            LanguageRule { system: Some("autre".into()), format: "env".into(), file: None, key: "X".into(), value: "1".into(), english: None },
        ];
        assert!(!offers_english(&rules));
        assert_eq!(prepare(&base, &base, &rules), [("MHGU_LANG".to_string(), "fr".to_string())]);
        assert_eq!(std::fs::read_to_string(base.join("larecomp.ini")).unwrap(), "language=fr\n");
        // Le joueur change de langue : elle n'est plus touchée.
        std::fs::write(base.join("larecomp.ini"), "language=en\n").unwrap();
        prepare(&base, &base, &rules);
        assert_eq!(std::fs::read_to_string(base.join("larecomp.ini")).unwrap(), "language=en\n");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn english_chosen_by_the_player() {
        let base = std::env::temp_dir().join(format!("farfa-langue-en-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(base.join(INTERNAL_DIR)).unwrap();
        let rules = vec![
            LanguageRule { system: None, format: "ini".into(), file: Some("{exedir}/config/display.ini".into()), key: "language".into(), value: "fr".into(), english: Some("en-US".into()) },
            LanguageRule { system: None, format: "env".into(), file: None, key: "SSBU_LANGUAGE".into(), value: "fr".into(), english: Some("en-US".into()) },
        ];
        assert!(offers_english(&rules));
        let ini = base.join("config").join("display.ini");
        assert_eq!(choice(&base), "fr");
        assert_eq!(prepare(&base, &base, &rules), [("SSBU_LANGUAGE".to_string(), "fr".to_string())]);
        assert_eq!(std::fs::read_to_string(&ini).unwrap(), "language=fr\n");
        // « English » : posé au lancement suivant, puis retour au français.
        set_choice(&base, "en").unwrap();
        assert_eq!(choice(&base), "en");
        assert_eq!(prepare(&base, &base, &rules), [("SSBU_LANGUAGE".to_string(), "en-US".to_string())]);
        assert_eq!(std::fs::read_to_string(&ini).unwrap(), "language=en-US\n");
        set_choice(&base, "fr").unwrap();
        set_choice(&base, "fr").unwrap();
        assert_eq!(choice(&base), "fr");
        prepare(&base, &base, &rules);
        assert_eq!(std::fs::read_to_string(&ini).unwrap(), "language=fr\n");
        // Signature d'une règle sans anglais : la même qu'avant (pas de réécriture à la mise à jour).
        let sans: LanguageRule = serde_json::from_str(r#"{"format":"ini","file":"{exedir}/a.ini","key":"k","value":"fr"}"#).unwrap();
        assert!(!serde_json::to_string(&sans).unwrap().contains("english"));
        std::fs::remove_dir_all(&base).unwrap();
    }
}

#[cfg(test)]
mod live_catalog {
    /// Catalogue réel enregistré : `FARFA_E2E_CATALOG=<fichier> cargo test -- --ignored live_language_rules`.
    #[test]
    #[ignore]
    fn live_language_rules() {
        let text = std::fs::read_to_string(std::env::var("FARFA_E2E_CATALOG").unwrap()).unwrap();
        let catalog: crate::manager::Catalog = serde_json::from_str(&text).unwrap();
        let rules: Vec<_> = catalog.recomps.iter().flat_map(|r| r.language.iter().map(move |l| (r.id.clone(), l))).collect();
        assert_eq!(catalog.recomps.iter().filter(|r| !r.language.is_empty()).count(), 7);
        for (id, rule) in rules {
            let target = rule.file.as_deref().map(|f| super::expand(f, std::path::Path::new("<exe>")));
            println!("{id}: {} {:?} {} = {} -> {:?}", rule.format, rule.system, rule.key, rule.value, target);
            if rule.format != "env" {
                assert!(target.unwrap().is_some(), "{id} : dossier introuvable");
            }
        }
    }
}
