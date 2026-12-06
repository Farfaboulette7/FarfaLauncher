//! Sauvegardes des jeux Switch (Citron, Eden) : `nand/user/save/0000000000000000/<profil>/<ID du jeu>`.
//!
//! La règle vient de FarfaRomManager (`sauvegardes: user/nand/user/save/0000000000000000/{profil}`,
//! `motif: {titleid}`), mais deux choses ne se connaissent qu'au lancement :
//! - `{profil}` : le profil Switch de l'émulateur, propre à chaque PC ;
//! - `{titleid}` : l'ID du jeu, lu dans le nom de ses fichiers ou son ticket, sinon le dossier
//!   que l'émulateur vient de créer pendant la partie.
//!
//! Écart E8 : c'est la règle qui active ce module (`{profil}` dans `sauvegardes:`), quelle que
//! soit la console de l'émulateur. Aucune clé nouvelle : les fiches Switch l'ont déjà.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::install::state::{self, InstalledGame};
use crate::manager::{Catalog, Emulator};

const PROFILE: &str = "{profil}";
const TITLE: &str = "{titleid}";

/// La règle de cet émulateur attend-elle d'être résolue au lancement ?
pub fn is_deferred(text: &str) -> bool {
    text.contains(PROFILE) || text.contains(TITLE)
}

fn is_hex(name: &str, len: usize) -> bool {
    name.len() == len && name.chars().all(|c| c.is_ascii_hexdigit())
}

fn modified(p: &Path) -> Option<SystemTime> {
    p.metadata().and_then(|m| m.modified()).ok()
}

/// Règle de sauvegarde à compléter au lancement : celle de la première console de l'émulateur
/// dont le dossier contient `{profil}`. `None` : rien à compléter.
fn profile_rule(emulator: &Emulator) -> Option<(&str, &[String])> {
    emulator.consoles.iter().find_map(|c| match emulator.saves.for_console(c) {
        (Some(dir), patterns) if dir.contains(PROFILE) => Some((dir, patterns)),
        _ => None,
    })
}

/// Dossier NAND de l'émulateur (`user/nand`), relatif à son exécutable : ce qui précède
/// `/user/save/` dans la règle à compléter. `None` : pas un émulateur Switch.
pub fn nand_dir(emulator: &Emulator) -> Option<String> {
    let (dir, _) = profile_rule(emulator)?;
    dir.split_once("/user/save/").map(|(nand, _)| nand.to_string()).filter(|n| !n.is_empty())
}

/// L'émulateur a-t-il une sauvegarde à compléter au lancement (essai du Deck refusé) ?
pub fn has_profile_rule(emulator: &Emulator) -> bool {
    profile_rule(emulator).is_some()
}

/// Profils de l'émulateur (dossiers de 32 chiffres hexadécimaux).
fn profiles(root: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(root)
        .map(|r| r.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir() && p.file_name().is_some_and(|n| is_hex(&n.to_string_lossy(), 32))).collect())
        .unwrap_or_default()
}

/// Profil à utiliser : celui qui a déjà une sauvegarde de ce jeu, sinon le plus récent.
fn pick_profile(root: &Path, title: &str) -> Option<PathBuf> {
    let all = profiles(root);
    let with_game = all.iter().filter_map(|p| Some((modified(&p.join(title))?, p.clone()))).max().map(|(_, p)| p);
    with_game.or_else(|| all.into_iter().filter_map(|p| Some((modified(&p)?, p))).max().map(|(_, p)| p))
}

/// Dossier de jeu créé ou modifié pendant la partie, dans n'importe quel profil.
fn learned_title(root: &Path, since: SystemTime) -> Option<String> {
    profiles(root)
        .iter()
        .flat_map(|p| std::fs::read_dir(p).into_iter().flatten().filter_map(Result::ok))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_ascii_uppercase();
            let when = modified(&e.path())?;
            (is_hex(&name, 16) && (name.starts_with("01") || name.starts_with("04")) && name.ends_with("000") && when >= since).then_some((when, name))
        })
        .max()
        .map(|(_, n)| n)
}

/// Dossier et motifs une fois `{profil}` et `{titleid}` connus.
pub fn resolve(rule_dir: &str, patterns: &[String], exe_dir: &Path, title: &str) -> Option<(PathBuf, Vec<String>)> {
    let (before, after) = rule_dir.split_once(PROFILE)?;
    let root = exe_dir.join(crate::install::rel_to_path(before));
    let profile = pick_profile(&root, title)?;
    let rest = crate::install::rel_to_path(&after.replace(TITLE, title));
    let dir = if rest.as_os_str().is_empty() { profile } else { profile.join(rest) };
    Some((dir, patterns.iter().map(|p| p.replace(TITLE, title)).collect()))
}

/// Jeu dont l'émulateur a une règle à compléter (`{profil}`), encore sans dossier : il se joue
/// sans rien demander, et l'ID s'apprend à la première partie où le jeu sauvegarde.
pub fn waiting(catalog: &Catalog, st: &InstalledGame) -> bool {
    let Some(emulator) = catalog.emulator_for_install(st) else { return false };
    profile_rule(emulator).is_some() && !st.shared.as_ref().and_then(|s| s.saves_dir.as_ref()).is_some_and(|d| d.is_dir())
}

/// Complète l'installation d'un jeu Switch avec son dossier de sauvegardes, s'il manque.
/// `since` : début de la partie qui vient de finir (l'ID peut alors s'apprendre). `true` si changé.
pub fn fill(catalog: &Catalog, config_dir: &Path, st: &mut InstalledGame, since: Option<SystemTime>) -> bool {
    let Some(emulator) = catalog.emulator_for_install(st) else { return false };
    let Some((rule, patterns)) = profile_rule(emulator) else { return false };
    let patterns = patterns.to_vec();
    let Some(exe) = st.executable.clone() else { return false };
    let exe_dir = emulator.data_dir(&st.game_dir, &exe);
    let Some(shared) = st.shared.as_ref() else { return false };
    if shared.saves_dir.as_ref().is_some_and(|d| d.is_dir()) {
        return false;
    }
    let rom_dir = shared.rom_dir.clone().unwrap_or_default();
    let roms: Vec<PathBuf> = st.roms.iter().map(|r| rom_dir.join(crate::install::rel_to_path(r))).collect();
    let root = exe_dir.join(crate::install::rel_to_path(rule.split(PROFILE).next().unwrap_or_default()));
    let previous = previous_save(config_dir, st);
    let title = title_of(config_dir, &emulator.id, st.rom_id, &roms)
        .or_else(|| previous.as_ref().map(|(_, t)| t.clone()))
        .or_else(|| since.and_then(|s| learned_title(&root, s)));
    let Some(title) = title else { return false };
    if let Some(nand) = nand_dir(emulator) {
        ensure_profile(&root, &exe_dir.join(crate::install::rel_to_path(&nand)), previous.as_ref().map(|(old, _)| old));
    }
    let migrated = match &previous {
        Some((old, t)) if *t == title => migrate(&root, old, t),
        _ => false,
    };
    let migrated = if migrated { previous.map(|(old, _)| old) } else { None };
    let Some((dir, pats)) = resolve(rule, &patterns, &exe_dir, &title) else { return false };
    tracing::info!("sauvegardes Switch de « {} » : {} {:?}", st.name, dir.display(), pats);
    // Même contenu que chez l'autre émulateur : même état vis-à-vis du serveur.
    if let Some(old) = migrated {
        st.saves.synced_hash = old.saves.synced_hash;
        st.saves.synced_server = old.saves.synced_server;
        st.saves.pending_upload = old.saves.pending_upload;
    }
    if let Some(shared) = st.shared.as_mut() {
        shared.saves_dir = Some(dir.clone());
        shared.save_patterns = pats.clone();
    }
    st.saves.dir = Some(dir);
    st.saves.patterns = pats;
    // Coupée faute de dossier : réactivée maintenant qu'il est connu.
    st.saves.off = false;
    st.saves.searched_after_play = false;
    if let Err(e) = state::write_state(config_dir, st) {
        tracing::error!("dossier des sauvegardes Switch non mémorisé: {}", e.code());
    }
    true
}

/// Sauvegarde de ce jeu laissée par un autre émulateur (installation en réserve : Citron quand
/// le jeu passe à Eden…) et l'ID du jeu. La plus récente s'il y en a plusieurs.
fn previous_save(config_dir: &Path, st: &InstalledGame) -> Option<(InstalledGame, String)> {
    state::alternates(config_dir, st.rom_id)
        .into_iter()
        .filter(|a| a.game_dir != st.game_dir)
        .filter_map(|a| {
            let title = a.saves.patterns.iter().find(|p| is_hex(p, 16))?.to_ascii_uppercase();
            let when = modified(&a.saves.dir.as_ref()?.join(&title))?;
            Some((when, a, title))
        })
        .max_by_key(|(when, ..)| *when)
        .map(|(_, a, t)| (a, t))
}

fn profiles_dat(nand: &Path) -> PathBuf {
    nand.join(crate::install::rel_to_path(crate::switch_profile::PROFILES))
}

/// Profil de la console avant le premier lancement de l'émulateur. Sans lui, le dossier des
/// sauvegardes n'existe qu'après une partie : le jeu démarrerait sur une sauvegarde vide au lieu
/// de celle du serveur ou de l'ancien émulateur. Reprend le profil de l'ancien émulateur du jeu
/// (même UUID), sinon en crée un. Rien si l'émulateur a déjà un profil.
fn ensure_profile(root: &Path, nand: &Path, previous: Option<&InstalledGame>) {
    if !profiles(root).is_empty() {
        return;
    }
    let dat = profiles_dat(nand);
    if !dat.exists() {
        // <nand>/user/save/0000000000000000/<UUID> : la NAND de l'ancien émulateur.
        let old_nand = previous.and_then(|o| o.saves.dir.as_deref()?.ancestors().find(|p| p.ends_with("user/save"))?.parent()?.parent());
        let data = old_nand
            .and_then(|n| std::fs::read(profiles_dat(n)).ok())
            .filter(|d| crate::switch_profile::first_uuid(d).is_some())
            .unwrap_or_else(|| crate::switch_profile::new_profiles(*uuid::Uuid::new_v4().as_bytes()));
        let written = dat.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| crate::safe_file::write_atomic(&dat, &data));
        if let Err(e) = written {
            tracing::warn!("profil Switch non créé avant la partie: {e}");
            return;
        }
        tracing::info!("profil Switch posé avant le premier lancement : {}", dat.display());
    }
    let Some(uuid) = std::fs::read(&dat).ok().and_then(|d| crate::switch_profile::first_uuid(&d)) else { return };
    if let Err(e) = std::fs::create_dir_all(root.join(uuid)) {
        tracing::warn!("dossier du profil Switch non créé: {e}");
    }
}

/// Avant la première partie sur cet émulateur : copie la sauvegarde de l'ancien dans son profil
/// (posé par `ensure_profile`). Une sauvegarde déjà là n'est jamais remplacée. `true` : copiée.
fn migrate(root: &Path, old: &InstalledGame, title: &str) -> bool {
    let Some(old_dir) = old.saves.dir.as_deref() else { return false };
    let Some(target) = pick_profile(root, title).map(|p| p.join(title)) else { return false };
    if target.exists() {
        tracing::info!("sauvegarde Switch {title} déjà présente dans {} : rien n'est copié", target.display());
        return false;
    }
    // Copie à côté puis renommée : jamais une moitié de sauvegarde sous le vrai nom.
    let part = target.with_extension("farfa-part");
    let _ = std::fs::remove_dir_all(&part);
    match copy_keeping_dates(&old_dir.join(title), &part).and_then(|_| std::fs::rename(&part, &target)) {
        Ok(()) => {
            tracing::info!("sauvegarde Switch {title} reprise de {} vers {}", old_dir.display(), target.display());
            true
        }
        Err(e) => {
            tracing::error!("sauvegarde Switch {title} non reprise de l'ancien émulateur: {e}");
            let _ = std::fs::remove_dir_all(&part);
            false
        }
    }
}

/// Copie un dossier en gardant la date des fichiers : sur le Deck, la sauvegarde la plus récente
/// l'emporte sur celle du serveur. Les liens symboliques sont ignorés.
fn copy_keeping_dates(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, dst, ft) = (e.path(), to.join(e.file_name()), e.file_type()?);
        if ft.is_dir() {
            copy_keeping_dates(&src, &dst)?;
        } else if ft.is_file() {
            std::fs::copy(&src, &dst)?;
            std::fs::File::options().write(true).open(&dst)?.set_modified(e.metadata()?.modified()?)?;
        }
    }
    Ok(())
}

/// ID de titre (majuscules) d'un jeu Switch : mémorisé, dans le nom des fichiers, dans le
/// ticket d'un NSP ou l'en-tête d'un NUP.
fn title_of(config_dir: &Path, emulator: &str, rom_id: i64, roms: &[PathBuf]) -> Option<String> {
    let has_ext = |p: &PathBuf, ext: &str| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext));
    crate::shaders::known_title(config_dir, emulator, rom_id)
        .or_else(|| crate::shaders::title_from_names(roms.iter().filter_map(|p| p.file_name()?.to_str())))
        .or_else(|| roms.iter().filter(|p| has_ext(p, "nsp")).find_map(|p| crate::shaders::title_from_nsp(p)))
        .or_else(|| roms.iter().filter(|p| has_ext(p, "nup")).find_map(|p| crate::shaders::title_from_nup(p)))
        .map(|t| t.to_ascii_uppercase())
}

/// ID de titre d'un jeu installé sous émulateur (Switch, Switch 2), s'il est connu sans y avoir
/// joué : lu dans le nom de ses fichiers, son NSP ou son NUP. Sert aux lignes `optimiser:` d'un
/// jeu précis et à `{titleid}` de `dossier-mods:`. Écart E10 : aucune console testée ; un jeu
/// d'une autre console n'a simplement pas d'ID de titre (`None`).
pub fn title_id(catalog: &Catalog, config_dir: &Path, st: &InstalledGame) -> Option<String> {
    let emulator = catalog.emulator_for_install(st)?;
    let rom_dir = st.shared.as_ref()?.rom_dir.clone().unwrap_or_default();
    let roms: Vec<PathBuf> = st.roms.iter().map(|r| rom_dir.join(crate::install::rel_to_path(r))).collect();
    title_of(config_dir, &emulator.id, st.rom_id, &roms)
}

/// Tous les jeux Switch et Switch 2 installés sous émulateur : dossier complété s'il manque.
/// Renvoie le nombre de jeux complétés.
pub fn fill_all(catalog: &Catalog, config_dir: &Path) -> usize {
    let mut found = 0;
    for mut st in state::list_installed(config_dir) {
        if fill(catalog, config_dir, &mut st, None) {
            found += 1;
        } else if waiting(catalog, &st) {
            tracing::info!("sauvegardes Switch de « {} » : dossier pas encore créé par l'émulateur, appris à la prochaine partie", st.name);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_and_title_are_found() {
        let exe = std::env::temp_dir().join(format!("farfa-swsave-{}", uuid::Uuid::new_v4()));
        let root = exe.join("user/nand/user/save/0000000000000000");
        let rule = "user/nand/user/save/0000000000000000/{profil}";
        let pats = vec!["{titleid}".to_string()];
        // Aucun profil encore : rien.
        assert!(resolve(rule, &pats, &exe, "0100AE00096EA000").is_none());
        std::fs::create_dir_all(root.join("8B78E244D05F295F3A00000000000000/01006A800016E000")).unwrap();
        std::fs::create_dir_all(root.join("E950DDCEAF68288B78E244D05F295F3A/0100AE00096EA000")).unwrap();
        std::fs::create_dir_all(root.join("pas-un-profil")).unwrap();
        // Le profil qui a déjà ce jeu.
        let (dir, p) = resolve(rule, &pats, &exe, "0100AE00096EA000").unwrap();
        assert_eq!(dir, root.join("E950DDCEAF68288B78E244D05F295F3A"));
        assert_eq!(p, ["0100AE00096EA000"]);
        assert_eq!(resolve(rule, &pats, &exe, "01006A800016E000").unwrap().0, root.join("8B78E244D05F295F3A00000000000000"));
        // ID appris : le dossier de jeu modifié pendant la partie.
        let since = SystemTime::now() - std::time::Duration::from_secs(5);
        assert_eq!(learned_title(&root, since).as_deref().map(|t| t.len()), Some(16));
        assert_eq!(learned_title(&root, SystemTime::now() + std::time::Duration::from_secs(60)), None);
        assert!(is_deferred(rule) && !is_deferred("memcards"));
        // Switch 2 : ID en 04….
        std::fs::create_dir_all(root.join("E950DDCEAF68288B78E244D05F295F3A/0400245021D2C000")).unwrap();
        assert_eq!(learned_title(&root, since).as_deref(), Some("0400245021D2C000"));
        std::fs::remove_dir_all(&exe).unwrap();
    }

    // Kirby passé de Citron à Eden sur le Deck (2026-12-06) : la save de Citron doit suivre.
    #[test]
    fn save_follows_the_game_to_a_new_emulator() {
        let base = std::env::temp_dir().join(format!("farfa-migre-{}", uuid::Uuid::new_v4()));
        let (old_nand, new_nand) = (base.join("citron/user/nand"), base.join("eden/user/nand"));
        let uuid = "E538191DED17C073E061464867E13DDD";
        let old_dir = old_nand.join("user/save/0000000000000000").join(uuid);
        let title = "01006B601380E000";
        std::fs::create_dir_all(old_dir.join(title).join("sub")).unwrap();
        std::fs::write(old_dir.join(title).join("file0"), b"partie").unwrap();
        std::fs::write(old_dir.join(title).join("sub/x"), b"x").unwrap();
        let date = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        std::fs::File::options().write(true).open(old_dir.join(title).join("file0")).unwrap().set_modified(date).unwrap();
        let mut dat = vec![0u8; 0x10 + 8 * 0xC8];
        for (i, b) in (0..16).zip([0xdd, 0x3d, 0xe1, 0x67, 0x48, 0x46, 0x61, 0xe0, 0x73, 0xc0, 0x17, 0xed, 0x1d, 0x19, 0x38, 0xe5]) {
            dat[0x10 + i] = b;
        }
        let dat_path = old_nand.join(crate::switch_profile::PROFILES);
        std::fs::create_dir_all(dat_path.parent().unwrap()).unwrap();
        std::fs::write(&dat_path, &dat).unwrap();
        let mut old: InstalledGame = serde_json::from_str(r#"{"romId":1,"name":"K","target":"SteamOS","archiveName":"a","installedAt":0,"updatedAt":0}"#).unwrap();
        old.saves.dir = Some(old_dir.clone());
        let root = new_nand.join("user/save/0000000000000000");

        // Eden jamais lancé : il reçoit le profil de Citron, et la sauvegarde avec sa date.
        ensure_profile(&root, &new_nand, Some(&old));
        assert!(migrate(&root, &old, title));
        let copied = root.join(uuid).join(title);
        assert_eq!(std::fs::read(copied.join("file0")).unwrap(), b"partie");
        assert_eq!(std::fs::read(copied.join("sub/x")).unwrap(), b"x");
        assert_eq!(modified(&copied.join("file0")), Some(date));
        assert_eq!(std::fs::read(new_nand.join(crate::switch_profile::PROFILES)).unwrap(), dat);
        // Déjà là : jamais remplacée.
        std::fs::write(copied.join("file0"), b"nouvelle").unwrap();
        assert!(!migrate(&root, &old, title));
        assert_eq!(std::fs::read(copied.join("file0")).unwrap(), b"nouvelle");
        std::fs::remove_dir_all(&base).unwrap();
    }

    // Pas d'ancien émulateur (nouvel appareil) : un profil est créé avant la 1re partie, pour que
    // le dossier soit connu et la sauvegarde du serveur posée avant que le jeu démarre.
    #[test]
    fn a_profile_exists_before_the_first_launch() {
        let base = std::env::temp_dir().join(format!("farfa-profil-neuf-{}", uuid::Uuid::new_v4()));
        let nand = base.join("eden/user/nand");
        let root = nand.join("user/save/0000000000000000");
        let rule = "user/nand/user/save/0000000000000000/{profil}";
        let pats = vec!["{titleid}".to_string()];
        assert!(resolve(rule, &pats, &base.join("eden"), "01006B601380E000").is_none());
        ensure_profile(&root, &nand, None);
        let uuid = crate::switch_profile::first_uuid(&std::fs::read(profiles_dat(&nand)).unwrap()).unwrap();
        let (dir, p) = resolve(rule, &pats, &base.join("eden"), "01006B601380E000").unwrap();
        assert_eq!((dir, p), (root.join(&uuid), vec!["01006B601380E000".to_string()]));
        // Profil déjà là : rien ne change.
        ensure_profile(&root, &nand, None);
        assert_eq!(profiles(&root).len(), 1);
        std::fs::remove_dir_all(&base).unwrap();
    }

    // Écart E10 : l'ID de titre (lignes `optimiser:` d'un jeu) ne dépend plus de la console.
    #[test]
    fn title_id_without_console_test() {
        let catalog: Catalog = serde_json::from_str(r#"{"emulators":[{"id":"e","name":"E","consoles":["nouvelle-console"],"version":{"cle":"k","nom":"1"}}]}"#).unwrap();
        let shared = format!(
            r#"{{"runtimeRomId":{},"game":"e","runtimeName":"E","dataDir":"","saveDir":"","kind":"emulator","romDir":"roms"}}"#,
            crate::manager::runtime_id("e")
        );
        let st: InstalledGame = serde_json::from_str(&format!(
            r#"{{"romId":5,"name":"J","target":"Windows","archiveName":"e_Windows.zip","roms":["Jeu [0100AE00096EA000][v0].nsp"],"installedAt":0,"updatedAt":0,"shared":{shared}}}"#
        ))
        .unwrap();
        let dir = std::env::temp_dir().join(format!("farfa-titleid-{}", uuid::Uuid::new_v4()));
        assert_eq!(title_id(&catalog, &dir, &st).as_deref(), Some("0100AE00096EA000"));
    }

    // Écart E8 : `{profil}` dans la règle active la complétion, quelle que soit la console.
    #[test]
    fn the_rule_decides_not_the_console() {
        let emulator = |consoles: &str, dir: &str| -> Emulator {
            serde_json::from_str(&format!(
                r#"{{"id":"e","name":"E","consoles":[{consoles}],"version":{{"cle":"k","nom":"1"}},"saves":{{"dir":"{dir}","patterns":["{{titleid}}"]}}}}"#
            ))
            .unwrap()
        };
        let other = emulator(r#""nouvelle-console""#, "user/save/{profil}");
        assert_eq!(profile_rule(&other).map(|r| r.0), Some("user/save/{profil}"));
        assert!(profile_rule(&emulator(r#""switch""#, "saves")).is_none());
        // Une règle propre à une console, avec `{profil}`, est trouvée elle aussi.
        let mut multi = emulator(r#""gba","switch-2""#, "saves");
        multi.saves.variants = vec![crate::manager::SaveVariant { system: None, console: Some("switch-2".into()), dir: Some("nand/{profil}".into()), patterns: vec![] }];
        assert_eq!(profile_rule(&multi).map(|r| (r.0, r.1.to_vec())), Some(("nand/{profil}", vec!["{titleid}".to_string()])));
    }

    #[test]
    fn nand_dir_of_the_switch_rule() {
        let emulator = |dir: &str| -> Emulator {
            serde_json::from_str(&format!(r#"{{"id":"e","name":"E","consoles":["switch"],"version":{{"cle":"k","nom":"1"}},"saves":{{"dir":"{dir}","patterns":[]}}}}"#)).unwrap()
        };
        assert_eq!(nand_dir(&emulator("user/nand/user/save/0000000000000000/{profil}")).as_deref(), Some("user/nand"));
        assert_eq!(nand_dir(&emulator("saves/{profil}")), None);
        assert_eq!(nand_dir(&emulator("saves")), None);
    }
}
