//! Programmes d'un jeu PC : lequel est le jeu, lequel est son launcher, un bonus ou un outil.
//!
//! - « Jouer » lance le jeu lui-même quand il est clair (`pick`) ; sinon le joueur choisit.
//! - Les autres programmes se lancent pour une fois, à côté de « Jouer » (launcher et Deck).
//! - Un programme désigné par l'interface est toujours cherché dans le dossier du jeu
//!   (`find`) : un chemin inventé n'est jamais lancé.

use std::path::Path;

use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::install::{detect, path_to_rel, rel_to_path};
use crate::install::extract::INTERNAL_DIR;
use crate::install::state::InstalledGame;
use crate::pc::{gog, PcOs};
use crate::platform::Target;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Game,
    Launcher,
    Bonus,
    Tool,
    /// Fichier écarté du tri, montré seulement à la demande (« Un autre fichier »).
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    /// `exe`, ou `exe|arguments` : un jeu GOG peut lancer deux fois le même programme (DOSBox).
    pub id: String,
    /// Relatif au dossier du jeu (séparateurs `/`).
    pub exe: String,
    pub label: String,
    pub role: Role,
    /// Celui que lance « Jouer ».
    pub current: bool,
    #[serde(skip)]
    pub args: Vec<String>,
    #[serde(skip)]
    pub cwd: Option<String>,
    /// Désigné par GOG comme le programme principal.
    #[serde(skip)]
    main: bool,
}

/// Morceaux de nom, sans espaces ni ponctuation.
const LAUNCHER_PARTS: &[&str] = &["launcher"];
const BONUS_PARTS: &[&str] = &["artbook", "artgallery", "soundtrack", "wallpaper", "bonuscontent"];
/// Mots entiers : « Editor » n'écarte pas « Creditor ».
const TOOL_WORDS: &[&str] = &["config", "configuration", "configurator", "configtool", "settings", "editor", "encoder", "server", "benchmark", "modtools"];

fn squash(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn stem(exe: &str) -> String {
    Path::new(exe).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn parent(exe: &str) -> &str {
    exe.rsplit_once('/').map_or("", |(d, _)| d)
}

fn role_of(exe: &str) -> Role {
    let name = stem(exe);
    let flat = squash(&name);
    // `gtaEncoder` : une majuscule au milieu d'un mot en commence un autre.
    let mut spaced = String::new();
    for c in name.chars() {
        if c.is_uppercase() && spaced.ends_with(|p: char| p.is_lowercase()) {
            spaced.push(' ');
        }
        spaced.push(c);
    }
    let spaced = spaced.to_lowercase();
    let tool_word = spaced.split(|c: char| !c.is_alphanumeric()).any(|w| TOOL_WORDS.contains(&w));
    if LAUNCHER_PARTS.iter().any(|p| flat.contains(p)) {
        Role::Launcher
    } else if BONUS_PARTS.iter().any(|p| flat.contains(p)) {
        Role::Bonus
    } else if tool_word || exe.starts_with('_') {
        // `_Wrappers/DxWrapper/dxwnd.exe` : un dossier « _ » n'est jamais celui du jeu.
        Role::Tool
    } else {
        Role::Game
    }
}

fn program(exe: String, args: Vec<String>, cwd: Option<String>, label: Option<String>, role: Role) -> Program {
    let id = if args.is_empty() { exe.clone() } else { format!("{exe}|{}", args.join(" ")) };
    let label = label.unwrap_or_else(|| stem(&exe).replace('_', " "));
    Program { id, exe, label, role, current: false, args, cwd, main: false }
}

/// Programmes utiles du dossier, sans les annexes (désinstalleurs, rapports de plantage…).
pub fn list(game_dir: &Path, target: Target) -> Vec<Program> {
    let mut out: Vec<Program> = Vec::new();
    if target == Target::Windows {
        for t in gog::play_tasks(game_dir) {
            let role = match t.category.as_str() {
                "launcher" => Role::Launcher,
                "tool" => Role::Tool,
                _ => role_of(&t.task.exe),
            };
            let mut p = program(t.task.exe, t.task.args, t.task.cwd, Some(t.name).filter(|n| !n.is_empty()), role);
            p.main = t.main;
            if !out.iter().any(|o| o.id == p.id) {
                out.push(p);
            }
        }
    }
    let gog = !out.is_empty();
    for exe in detect::find_candidates(game_dir, target).iter().map(|p| path_to_rel(p)) {
        // GOG décrit déjà DOSBox et ses réglages, avec les bons arguments.
        if out.iter().any(|p| p.exe == exe) || (gog && ["dosbox", "gogdos"].iter().any(|d| exe.to_lowercase().contains(d))) {
            continue;
        }
        let role = role_of(&exe);
        out.push(program(exe, Vec::new(), None, None, role));
    }
    // Unreal : `Jeu.exe` ne fait que lancer `…/Binaries/Win64/Jeu-Win64-Shipping.exe`.
    let shipping = |p: &Program| p.role == Role::Game && !p.main && stem(&p.exe).to_lowercase().ends_with("-shipping");
    if out.iter().any(|p| p.role == Role::Game && !shipping(p)) {
        out.retain(|p| !shipping(p));
    }
    // Même nom dans deux dossiers (Hades : x64, x64Vk, x86) : le dossier les distingue.
    let labels: Vec<String> = out.iter().map(|p| p.label.clone()).collect();
    for p in &mut out {
        if labels.iter().filter(|l| **l == p.label).count() > 1 && !parent(&p.exe).is_empty() {
            p.label = format!("{} ({})", p.label, parent(&p.exe));
        }
    }
    out
}

/// Programme que « Jouer » doit lancer ; `None` : vrai doute, au joueur de choisir.
pub fn pick<'a>(programs: &'a [Program], name: &str) -> Option<&'a Program> {
    let main = programs.iter().find(|p| p.main);
    if let Some(m) = main.filter(|m| m.role != Role::Launcher) {
        return Some(m);
    }
    let pool = [Role::Game, Role::Launcher, Role::Bonus, Role::Tool]
        .into_iter()
        .map(|r| programs.iter().filter(|p| p.role == r).collect::<Vec<_>>())
        .find(|v| !v.is_empty())?;
    // GOG désigne un launcher : gardé si le jeu derrière n'est pas clair (compilation).
    clear_one(&pool, name).or(main)
}

fn clear_one<'a>(pool: &[&'a Program], name: &str) -> Option<&'a Program> {
    if let [only] = pool {
        return Some(only);
    }
    // `NieRAutomata` et `NieRAutomataCompat`, `tlou-i` et `tlou-i-l` : le nom nu est le jeu, les
    // autres ses variantes. Un chiffre derrière annonce plutôt un autre jeu (`Doom`, `Doom2`).
    let short = pool.iter().min_by_key(|p| stem(&p.exe).len())?;
    let base = stem(&short.exe).to_lowercase();
    let variant = |p: &&&Program| {
        parent(&p.exe) == parent(&short.exe)
            && stem(&p.exe).to_lowercase().strip_prefix(&base).and_then(|s| s.chars().next()).is_some_and(|c| !c.is_ascii_digit())
    };
    if pool.iter().filter(|p| p.id != short.id).all(|p| variant(&p)) {
        return Some(short);
    }
    // Sinon le seul qui porte le nom du jeu.
    let game = squash(name);
    let named: Vec<_> = pool
        .iter()
        .filter(|p| {
            let s = squash(&stem(&p.exe));
            s.len() >= 3 && !game.is_empty() && (game.starts_with(&s) || s.starts_with(&game))
        })
        .collect();
    match named.as_slice() {
        [one] => Some(one),
        _ => None,
    }
}

/// Système des programmes d'un jeu installé.
pub fn target_of(st: &InstalledGame) -> Target {
    match &st.pc {
        Some(pc) if pc.os == PcOs::Windows => Target::Windows,
        _ => crate::platform::detect(),
    }
}

fn is_pc(st: &InstalledGame) -> bool {
    st.pc.as_ref().is_some_and(|p| p.cod.is_none())
}

/// Programmes proposés pour un jeu installé. `all` : aussi ceux que le tri a écartés (jeux PC).
/// Une recomp garde sa liste brute : son launcher a ses propres règles (`launch/direct.rs`).
pub fn of_game(st: &InstalledGame, all: bool) -> Vec<Program> {
    let target = target_of(st);
    let mut out = if is_pc(st) {
        list(&st.game_dir, target)
    } else {
        let raw = |e: String| Program { label: e.clone(), ..program(e, Vec::new(), None, None, Role::Game) };
        detect::find_candidates(&st.game_dir, target).iter().map(|p| raw(path_to_rel(p))).collect()
    };
    if all && is_pc(st) {
        let mut files = Vec::new();
        every_program(&st.game_dir, Path::new(""), 0, target, &mut files);
        files.sort_by_key(|f| (f.matches('/').count(), f.to_lowercase()));
        for f in files {
            if !out.iter().any(|p| p.exe == f) {
                out.push(program(f, Vec::new(), None, None, Role::Other));
            }
        }
    }
    let args = st.pc.as_ref().map(|p| p.args.as_slice()).unwrap_or_default();
    // Exécutable changé avant la 1.5.5 : les arguments de l'ancien sont restés, le programme suffit.
    let same = |p: &Program| Some(&p.exe) == st.executable.as_ref();
    if let Some(i) = out.iter().position(|p| same(p) && p.args == args).or_else(|| out.iter().position(same)) {
        out[i].current = true;
    } else if let Some(exe) = st.executable.clone().filter(|e| is_pc(st) && st.game_dir.join(rel_to_path(e)).is_file()) {
        // Fichier écarté du tri, mais choisi par le joueur : montré comme les autres.
        let role = role_of(&exe);
        out.insert(0, Program { current: true, ..program(exe, args.to_vec(), None, None, role) });
    }
    out
}

/// Tous les programmes du dossier, sans tri.
fn every_program(root: &Path, rel: &Path, depth: usize, target: Target, out: &mut Vec<String>) {
    const MAX_DEPTH: usize = 12;
    let Ok(rd) = std::fs::read_dir(root.join(rel)) else { return };
    for entry in rd.filter_map(Result::ok) {
        let name = entry.file_name();
        let child = rel.join(&name);
        // Ni les liens : ils pourraient sortir du dossier du jeu.
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            if depth < MAX_DEPTH && !(depth == 0 && name.to_string_lossy().eq_ignore_ascii_case(INTERNAL_DIR)) {
                every_program(root, &child, depth + 1, target, out);
            }
        } else if ft.is_file() {
            let lower = name.to_string_lossy().to_lowercase();
            let runs = match target {
                Target::Windows => lower.ends_with(".exe"),
                _ => lower.ends_with(".sh") || lower.ends_with(".appimage") || detect::is_elf_executable(&root.join(&child)),
            };
            if runs {
                out.push(path_to_rel(&child));
            }
        }
    }
}

/// Programme désigné par l'interface, retrouvé dans le dossier du jeu.
pub fn find(st: &InstalledGame, id: &str) -> AppResult<Program> {
    of_game(st, true).into_iter().find(|p| p.id == id).ok_or(AppError::NoExecutable)
}

/// Pose les arguments et le dossier de travail du programme : ceux de l'ancien ne lui vont pas.
pub fn apply(st: &mut InstalledGame, p: &Program) {
    if let Some(pc) = st.pc.as_mut().filter(|pc| pc.cod.is_none()) {
        pc.args = p.args.clone();
        pc.cwd = p.cwd.clone();
    }
}

/// Choix du joueur : gardé aux mises à jour. Rend l'exécutable.
pub fn choose(st: &mut InstalledGame, id: &str) -> AppResult<String> {
    let p = find(st, id)?;
    apply(st, &p);
    if let Some(pc) = st.pc.as_mut() {
        pc.chosen = true;
    }
    Ok(p.exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(files: &[&str]) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("farfa-programs-{}", uuid::Uuid::new_v4()));
        for f in files {
            let p = d.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"MZ").unwrap();
        }
        d
    }

    fn installed(game_dir: &Path, exe: &str) -> InstalledGame {
        let mut st: InstalledGame = serde_json::from_value(serde_json::json!({
            "romId": 1, "name": "Jeu", "version": null, "target": Target::Windows, "archiveName": "", "executable": exe,
            "installedAt": 0, "updatedAt": 0, "pc": {"kind": "gogInstaller", "os": "windows"}
        }))
        .unwrap();
        st.game_dir = game_dir.to_path_buf();
        st
    }

    fn picked(name: &str, files: &[&str]) -> Option<String> {
        let d = game(files);
        let r = pick(&list(&d, Target::Windows), name).map(|p| p.exe.clone());
        std::fs::remove_dir_all(d).unwrap();
        r
    }

    /// Vrais contenus de jeux.
    #[test]
    fn picks_the_game() {
        let is = |name: &str, files: &[&str], want: &str| assert_eq!(picked(name, files).as_deref(), Some(want), "{name}");
        is("The Last of Us Part I", &["launcher.exe", "tlou-i-l.exe", "tlou-i.exe", "crs-handler.exe"], "tlou-i.exe");
        is("Diablo II: Resurrected", &["BlizzardError.exe", "D2R.exe", "Diablo II Resurrected Launcher.exe"], "D2R.exe");
        is("The Witcher 3", &["REDprelauncher.exe", "bin/x64_dx12/witcher3.exe", "bin/x64_dx12/D3D12_0/D3D12StateObjectCompiler.exe", "bin/x64_dx12/D3D12_0/d3dconfig.exe"], "bin/x64_dx12/witcher3.exe");
        is("STAR WARS: Galactic Racer", &["Launcher.exe", "SWGR.exe", "Engine/Binaries/Win64/EpicWebHelper.exe", "Griffin/Binaries/Win64/SWGR-Win64-Shipping.exe"], "SWGR.exe");
        is("Stellar Blade", &["SB.exe", "Engine/Binaries/Win64/UnrealCEFSubProcess.exe", "SB/Binaries/Win64/SB-Win64-Shipping.exe"], "SB.exe");
        is("Persona 3 Reload", &["P3R/Binaries/Win64/P3R.exe", "Artbook/P3R_Artbook/Binaries/Win64/P3R_Artbook.exe", "Soundtrack/P3R_Soundtrack/Binaries/Win64/P3R_Soundtrack.exe"], "P3R/Binaries/Win64/P3R.exe");
        is("Castlevania: Belmont's Curse", &["Castlevania Belmont's Curse.exe", "Digital Sound and Art Gallery/CVBC Digital Sound and Art Gallery.exe"], "Castlevania Belmont's Curse.exe");
        is("NieR: Automata", &["NieRAutomata.exe", "NieRAutomataCompat.exe"], "NieRAutomata.exe");
        is("Prey", &["Binaries/Prey.exe", "Binaries/Restarter.exe"], "Binaries/Prey.exe");
        is("Kingdom Come: Deliverance II", &["Bin/BsSndRpt64.exe", "Bin/KingdomCome.exe"], "Bin/KingdomCome.exe");
        is("Grand Theft Auto IV", &["gtaEncoder.exe", "GTAIV.exe", "_Wrappers/DxWrapper/dxwnd.exe"], "GTAIV.exe");
        is("Ghost of Tsushima", &["GhostOfTsushima.exe", "NoDVD/RUNE/GhostOfTsushima.exe"], "GhostOfTsushima.exe");
        // Rien d'autre que son launcher : c'est lui.
        is("Jeu", &["Launcher.exe"], "Launcher.exe");
    }

    #[test]
    fn asks_when_unclear() {
        assert_eq!(picked("Hades", &["x64/Hades.exe", "x64Vk/Hades.exe", "x86/Hades.exe"]), None);
        assert_eq!(picked("Collection", &["Doom.exe", "Doom2.exe"]), None);
        assert_eq!(picked("Resident Evil", &["bhd.exe", "rehd-nodoors.exe"]), None);
        assert_eq!(picked("Jeu", &["readme.txt"]), None);
        let d = game(&["x64/Hades.exe", "x86/Hades.exe"]);
        assert_eq!(list(&d, Target::Windows).iter().map(|p| p.label.as_str()).collect::<Vec<_>>(), ["Hades (x64)", "Hades (x86)"]);
    }

    fn gog(files: &[&str], tasks: &str) -> std::path::PathBuf {
        let d = game(files);
        std::fs::write(d.join("goggame-1.info"), format!(r#"{{"playTasks":[{tasks}]}}"#)).unwrap();
        d
    }

    #[test]
    fn gog_launcher_is_skipped_only_when_the_game_is_clear() {
        let launcher = |exe: &str| format!(r#"{{"type":"FileTask","category":"game","isPrimary":true,"name":"Jeu","path":"{exe}"}}"#);
        let d = gog(&["REDprelauncher.exe", "bin/Cyberpunk2077.exe"], &launcher("REDprelauncher.exe"));
        assert_eq!(pick(&list(&d, Target::Windows), "Cyberpunk 2077").unwrap().exe, "bin/Cyberpunk2077.exe");
        // Compilation : son menu reste, les jeux sont proposés à côté.
        let d = gog(&["dmcLauncher.exe", "dmc1.exe", "dmc2.exe"], &launcher("dmcLauncher.exe"));
        let progs = list(&d, Target::Windows);
        assert_eq!(pick(&progs, "Devil May Cry HD Collection").unwrap().exe, "dmcLauncher.exe");
        assert_eq!(progs.len(), 3);
    }

    #[test]
    fn gog_tasks_keep_their_own_arguments() {
        let d = gog(
            &["DOSBOX/DOSBox.exe", "DOSBOX/GOGDOSConfig.exe"],
            r#"{"type":"FileTask","category":"game","isPrimary":true,"name":"DOOM","path":"DOSBOX\\DOSBox.exe","arguments":"-conf a.conf","workingDir":"DOSBOX"},
               {"type":"FileTask","category":"game","name":"DOOM en réseau","path":"DOSBOX\\DOSBox.exe","arguments":"-conf b.conf","workingDir":"DOSBOX"},
               {"type":"FileTask","category":"document","name":"Manuel","path":"m.pdf"}"#,
        );
        let mut st = installed(&d, "DOSBOX/DOSBox.exe");
        let first = list(&d, Target::Windows)[0].clone();
        apply(&mut st, &first);
        let progs = of_game(&st, false);
        assert_eq!(progs.iter().map(|p| (p.label.as_str(), p.current)).collect::<Vec<_>>(), [("DOOM", true), ("DOOM en réseau", false)]);
        assert_eq!(choose(&mut st, &progs[1].id).unwrap(), "DOSBOX/DOSBox.exe");
        let pc = st.pc.as_ref().unwrap();
        assert_eq!((pc.args.as_slice(), pc.chosen), (["-conf".to_string(), "b.conf".into()].as_slice(), true));
        // Un autre fichier n'hérite pas de ces arguments ; hors du dossier, refusé.
        choose(&mut st, "DOSBOX/GOGDOSConfig.exe").unwrap();
        assert!(st.pc.as_ref().unwrap().args.is_empty() && st.pc.as_ref().unwrap().cwd.is_none());
        st.executable = Some("DOSBOX/GOGDOSConfig.exe".into());
        let shown = of_game(&st, false);
        assert!(shown[0].current && shown[0].exe == "DOSBOX/GOGDOSConfig.exe" && shown.iter().filter(|p| p.current).count() == 1);
        assert!(choose(&mut st, "../../autre.exe").is_err());
        assert!(choose(&mut st, "/bin/sh").is_err());
    }
}
