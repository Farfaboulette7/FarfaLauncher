//! Lancement d'un jeu installé et fin de partie, sans Tauri : partagé par le
//! bouton « Jouer » du launcher (commands/launch.rs) et par le programme du
//! Steam Deck (deck.rs).
//!
//! `start` : sauvegarde du serveur si choisie, Proton / Call of Duty, langue,
//! programmes à lancer avant, manettes, contenu Switch, réglages optimisés,
//! shaders partagés, puis lancement. `finish` : temps de jeu, envoi de la
//! sauvegarde et des shaders, jeu démarré par son launcher retenu.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::error::{AppError, AppResult};
use crate::gamepad::PadInfo;
use crate::install::state::DirectLaunch;
use crate::install::{rel_to_path, state};
use crate::launch::{self, Launch, RunningGame};
use crate::pc::cod::CodMode;
use crate::pc::dosbox;
use crate::pc::proton::{self, Runner};
use crate::romm::playtime::{self, PendingSession};
use crate::save_sync::{self, SaveChoice, SaveUpload};
use crate::state::AppState;

/// Sessions plus courtes ignorées (plantage au démarrage, fausse manip).
pub const MIN_SESSION_SECS: i64 = 30;

/// Mode choisi pour un Call of Duty.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodChoice {
    mode: CodMode,
    /// Plutonium : en ligne (`true`) ou en LAN.
    #[serde(default)]
    online: bool,
}

impl CodChoice {
    pub fn new(mode: CodMode, online: bool) -> Self {
        Self { mode, online }
    }
}

/// Lancement d'un jeu PC, préparé avant la partie.
struct PreparedPc {
    exe: std::path::PathBuf,
    args: Vec<String>,
    cwd: Option<std::path::PathBuf>,
    runner: Option<Runner>,
}

/// Pseudo du joueur dans les Call of Duty : son compte du launcher (hors ligne, le dernier
/// connu), sinon celui de la session de l'ordinateur.
async fn player_name(state: &AppState) -> String {
    let clean = |n: String| n.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(15).collect::<String>();
    let me = match state.online_client() {
        Ok(c) => crate::romm::auth::me(&c).await.ok().map(|m| m.username),
        Err(_) => None,
    };
    let me = me.or_else(|| crate::cache::load_account(&state.cache_dir, &state.settings().server_url?).map(|(name, _)| name));
    if let Some(me) = me {
        let n = clean(me);
        if !n.is_empty() {
            return n;
        }
    }
    ["USERNAME", "USER"]
        .iter()
        .find_map(|k| std::env::var(k).ok())
        .map(clean)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Joueur".into())
}

/// Jeu PC : Proton prêt (téléchargé si besoin), client Call of Duty à jour.
async fn prepare_pc(state: &AppState, st: &state::InstalledGame, cod: Option<CodChoice>) -> AppResult<Option<PreparedPc>> {
    let Some(pc) = &st.pc else { return Ok(None) };
    let runner = match &pc.proton {
        Some(setup) => Some(proton::runner(&state.config_dir, setup, pc.steam_app_id, false, &tokio_util::sync::CancellationToken::new(), |_, _| {}).await?),
        None => None,
    };
    if let Some(game) = pc.cod {
        let choice = cod.ok_or(AppError::ModeRequired)?;
        let (client, catalog, base) = (state.client()?, state.catalog(), crate::manager::base_url(&state.settings()));
        let access = crate::pc::install::ManagerAccess { client: &client, base: base.as_deref(), catalog: &catalog };
        let player = player_name(state).await;
        let (exe, args, cwd) =
            crate::pc::install::prepare_cod(game, choice.mode, choice.online, &st.game_dir, runner.as_ref(), &player, &access).await?;
        return Ok(Some(PreparedPc { exe, args, cwd, runner }));
    }
    let exe = st.executable.as_deref().ok_or(AppError::NoExecutable)?;
    let mut args = pc.args.clone();
    if dosbox::is_dosbox(exe) {
        // Touches personnalisées : config lue en dernier par DOSBox.
        let path_for = |p: &std::path::Path| if runner.is_some() { proton::windows_path(p) } else { p.to_string_lossy().into_owned() };
        match dosbox::write(&st.game_dir, &pc.keys, path_for) {
            Ok(Some(conf)) => args.extend(["-conf".to_string(), path_for(&conf)]),
            Ok(None) => {}
            Err(e) => tracing::warn!("touches DOSBox non écrites: {e}"),
        }
    }
    Ok(Some(PreparedPc { exe: rel_to_path(exe), args, cwd: pc.cwd.as_deref().map(rel_to_path), runner }))
}

/// Jeu lancé par `start`.
pub struct Started {
    pub running: RunningGame,
    pub started: OffsetDateTime,
    /// Même instant, sur l'horloge arrêtée pendant la veille (temps de jeu).
    pub clock: std::time::Instant,
    pub shader_job: Option<crate::shaders::Job>,
    /// État du jeu au lancement.
    pub game: state::InstalledGame,
}

/// Prépare et lance le jeu. L'appelant a déjà vérifié qu'il n'est ni occupé ni
/// lancé, et l'a marqué en cours (`state.running`). `pads` : manettes branchées.
/// `program` : autre programme du jeu PC (`install/programs.rs`), pour cette fois seulement.
pub async fn start(state: &AppState, rom_id: i64, save_choice: SaveChoice, cod: Option<CodChoice>, menu: bool, program: Option<&str>, pads: &[PadInfo]) -> AppResult<Started> {
    let st = state::find(&state.config_dir, rom_id).ok_or(AppError::NotInstalled)?;
    st.executable.as_ref().ok_or(AppError::NoExecutable)?;
    if st.build_pending {
        return Err(AppError::BuildPending);
    }
    // Jeu d'émulateur installé sans que sa ROM soit préparée (zip, 3DS) : préparée maintenant.
    let healed = match state.catalog().emulator_for_install(&st) {
        Some(e) => crate::install::emulator::heal_rom(&state.config_dir, e, &st).await?,
        None => None,
    };
    let mut st = healed.unwrap_or(st);
    if let Some(id) = program {
        let p = crate::install::programs::find(&st, id)?;
        tracing::info!("« {} » : {} lancé pour cette fois", st.name, p.exe);
        crate::install::programs::apply(&mut st, &p);
        st.executable = Some(p.exe);
    }
    let exe = st.executable.clone().ok_or(AppError::NoExecutable)?;
    // « Ouvrir la recomp » : son launcher, sans les arguments qui le passent (`--play`…) ni le
    // jeu relevé derrière lui.
    // Un émulateur partagé s'ouvre aussi sans jeu (« Ouvrir l'émulateur »).
    let open_menu = menu && (st.shared.is_some() || state.catalog().recomp_menu(&st));
    // Émulateur : arguments relus sur le catalogue.
    // Recomp à un seul jeu avec `argument:` : lancée sur sa ROM, sans son menu.
    let refreshed = state
        .catalog()
        .emulator_for_install(&st)
        .and_then(|e| crate::install::emulator::refreshed_launch(e, &st))
        .or_else(|| state.catalog().recomp_launch(&st));
    let direct = refreshed.as_ref().or(st.direct_launch.as_ref()).filter(|d| !open_menu && !st.prefer_launcher && st.game_dir.join(rel_to_path(&d.exe)).exists());
    // Recomp ou émulateur : français par défaut, posé avant le lancement.
    // Ses variables (`variable:`) restent posées quand on ouvre le launcher de la recomp.
    let mut env: Vec<(String, String)> = direct.or(refreshed.as_ref().filter(|_| open_menu)).map(|d| d.env.clone()).unwrap_or_default();
    // Dossier de référence du programme (`{exedir}`) : celui de l'exécutable lancé.
    let exe_dir = {
        let program = st.game_dir.join(rel_to_path(direct.map(|d| d.exe.as_str()).unwrap_or(&exe)));
        match state.catalog().emulator_for_install(&st) {
            Some(e) => e.data_dir(&st.game_dir, direct.map(|d| d.exe.as_str()).unwrap_or(&exe)),
            None => program.parent().unwrap_or(&st.game_dir).to_path_buf(),
        }
    };
    // Liens (`lien:`) posés en premier, hors jeu PC : la sauvegarde reçue du serveur, la langue
    // et les manettes s'écrivent ensuite à travers eux, dans le dossier du jeu (sinon elles
    // iraient dans le vrai dossier, déplacé juste après).
    if st.pc.is_none() {
        let links = state.catalog().links_for_install(&st);
        if !links.is_empty() {
            let dir = exe_dir.clone();
            let _ = tokio::task::spawn_blocking(move || crate::links::apply(&links, &dir)).await;
        }
    }
    save_sync::before_play(state, rom_id, save_choice).await?;
    let prepared = prepare_pc(state, &st, cod).await?;
    let mut shader_job: Option<crate::shaders::Job> = None;
    if prepared.is_none() {
        let rules = state.catalog().language_for_install(&st);
        if !rules.is_empty() {
            env.extend(crate::language::prepare(&st.game_dir, &exe_dir, &rules));
        }
        // Programmes de l'émulateur à lancer d'abord (ex. shaders partagés de lichii-sync).
        if let Some(e) = state.catalog().emulator_for_install(&st) {
            launch::before::clean(&e.launch.clean, &exe_dir);
        }
        let before = state.catalog().emulator_for_install(&st).map(|e| launch::before::applicable(&e.launch.before)).unwrap_or_default();
        if !before.is_empty() {
            let dir = exe_dir.clone();
            let _ = tokio::task::spawn_blocking(move || launch::before::run_all(&before, &dir)).await;
        }
        // Manette de chaque joueur, posée avant que le jeu ne prenne les manettes.
        if let Some(format) = state.catalog().controllers_for_install(&st) {
            // Boutons réassignés dans la page « Contrôles » (formats qui les savent recevoir).
            let buttons = crate::controls::target_of(state, &st).1;
            let binds = buttons.as_ref().map_or_else(Vec::new, |b| {
                crate::controls::current(&state.config_dir, &crate::controls::Target { rom_id: st.rom_id, emulator: &b.emulator, layout: b.layout }).1
            });
            let layout = buttons.as_ref().map_or("", |b| b.layout);
            if let Err(e) = crate::controllers::apply(&format, &st.players, pads, &exe_dir, layout, &binds) {
                tracing::warn!("manettes non attribuées: {e}");
            }
            #[cfg(feature = "gui")]
            if let Err(e) = crate::controllers::apply_hotkeys(&format, &st.players, pads, &exe_dir, &binds, buttons.is_some_and(|b| b.gamecube)) {
                tracing::warn!("raccourcis non posés: {e}");
            }
        }
        // Steam Deck : raccourcis de L4 et L5 (deck_buttons.rs) chez les émulateurs qui n'en ont pas.
        #[cfg(all(target_os = "linux", not(feature = "gui")))]
        if let Some(e) = state.catalog().emulator_for_install(&st) {
            crate::deck_buttons::write_hotkeys(&e.id, &exe_dir);
        }
        // Émulateur Switch : profil et pseudo des salons au nom du compte RomM (pas hors ligne).
        let nand = state.catalog().emulator_for_install(&st).and_then(crate::switch_saves::nand_dir);
        if let (Some(nand), Ok(client)) = (nand, state.online_client()) {
            // Salons : même interface réseau que le launcher (net_iface.rs).
            if let Some(name) = crate::net_iface::used_for(client.base()).await {
                crate::net_iface::write(&exe_dir.join(rel_to_path(&nand)), &name);
            }
            match crate::romm::auth::me(&client).await {
                Ok(me) => crate::switch_profile::apply(&exe_dir.join(rel_to_path(&nand)), &me.username),
                Err(e) => tracing::warn!("pseudo du profil Switch non lu: {e}"),
            }
        }
        // Mises à jour et DLC du jeu lus dans son dossier (`contenu-externe:` de l'émulateur).
        let content = state.catalog().emulator_for_install(&st).and_then(|e| Some((e.name.clone(), state.catalog().external_content(e)?)));
        if let Some((name, rule)) = content {
            if let Some(rom_dir) = st.shared.as_ref().and_then(|s| s.rom_dir.as_ref()) {
                match crate::switch_content::apply(&rule, &exe_dir, rom_dir) {
                    Ok(()) => tracing::info!("{name} : contenu (mises à jour, DLC) lu dans {}", rom_dir.display()),
                    Err(err) => tracing::warn!("contenu du jeu non déclaré à {name}: {err}"),
                }
            }
        }
        // Réglages optimisés pour ce PC (FarfaRomManager), sauf si le joueur les a coupés.
        let rules = state.catalog().optimize_for_install(&st);
        if !rules.is_empty() && !state.settings().optimize_off.contains(&st.rom_id) {
            let title = crate::switch_saves::title_id(&state.catalog(), &state.config_dir, &st);
            let game = crate::optimize::GameRef { rom_id: st.rom_id, title: title.as_deref() };
            env.extend(crate::optimize::apply(&rules, crate::hardware::get(), &game, &exe_dir));
        }
        // Citron et Eden : shaders déjà vus par les autres joueurs, reçus du serveur.
        shader_job = shaders_job(state, &st, &exe_dir);
        if let Some(job) = &shader_job {
            job.before().await;
        }
    }
    // Steam Deck : Dolphin avec sa fenêtre et ses menus, que L4 rend accessibles (deck_buttons.rs).
    #[cfg(all(target_os = "linux", not(feature = "gui")))]
    let deck_args = direct.zip(state.catalog().emulator_for_install(&st)).and_then(|(d, e)| crate::deck_buttons::deck_args(&e.id, &d.args));
    #[cfg(not(all(target_os = "linux", not(feature = "gui"))))]
    let deck_args: Option<Vec<String>> = None;
    // Jeu PC : manettes PlayStation, Nintendo… présentées comme des manettes Xbox (virtual_pad.rs).
    #[cfg(all(windows, feature = "gui"))]
    if crate::controls::takes_virtual(&st) && crate::controls::virtual_on(&state.config_dir, rom_id) {
        let t = crate::controls::Target { rom_id, emulator: crate::virtual_pad::LAYOUT, layout: crate::virtual_pad::LAYOUT };
        // Les mêmes boutons pour toutes les manettes.
        let mine = crate::controls::current(&state.config_dir, &t).1.into_iter().flatten().next().unwrap_or_default().pad;
        let pads = pads.to_vec();
        let copied = tokio::task::spawn_blocking(move || crate::virtual_pad::prepare(&mine, &pads)).await.unwrap_or_default();
        if !copied.is_empty() {
            use crate::virtual_pad::SDL_IGNORE;
            // Launcher ouvert depuis Steam : garder ce que Steam cache déjà.
            env.push((SDL_IGNORE.into(), std::env::var(SDL_IGNORE).map_or(copied.clone(), |old| format!("{old},{copied}"))));
        }
    }
    let spec = match (&prepared, direct) {
        (Some(p), _) => Launch { exe: p.exe.clone(), args: &p.args, env: &env, cwd: p.cwd.clone(), learn: false, runner: p.runner.as_ref() },
        (None, Some(d)) => Launch { exe: rel_to_path(&d.exe), args: deck_args.as_deref().unwrap_or(&d.args), env: &env, cwd: d.cwd.as_deref().map(rel_to_path), learn: false, runner: None },
        // Jeu d'un runtime : son lancement est connu, le menu de la recomp n'a rien à apprendre.
        (None, None) => Launch { exe: rel_to_path(&exe), args: &[], env: &env, cwd: None, learn: st.shared.is_none() && !open_menu, runner: None },
    };
    let running = launch::spawn(&st.game_dir, spec)?;
    Ok(Started { running, started: OffsetDateTime::now_utc(), clock: std::time::Instant::now(), shader_job, game: st })
}

/// Bilan d'une partie terminée.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finished {
    pub duration_ms: u64,
    /// Session comptée (assez longue).
    pub recorded: bool,
    /// Sessions encore en attente d'envoi à RomM (serveur injoignable).
    pub pending: usize,
    /// Envoi de la sauvegarde après la partie.
    pub save: SaveUpload,
    pub save_error: Option<AppError>,
    /// État du jeu, quand le jeu démarré par son launcher vient d'être relevé
    /// ou que le dossier des sauvegardes a été trouvé.
    pub game: Option<state::InstalledGame>,
}

/// Fin de partie : temps de jeu envoyé à RomM, sauvegarde et shaders envoyés.
/// `learned` : vrai jeu démarré par le launcher du jeu, relevé pendant la partie.
pub async fn finish(state: &AppState, rom_id: i64, started: OffsetDateTime, clock: std::time::Instant, learned: Option<DirectLaunch>, shader_job: Option<crate::shaders::Job>) -> Finished {
    let ended = OffsetDateTime::now_utc();
    let played = clock.elapsed();
    let game = learned.and_then(|d| remember_direct(state, rom_id, d));
    let session = PendingSession::new(rom_id, started, ended, played);
    let recorded = played.as_secs() as i64 >= MIN_SESSION_SECS;
    if recorded {
        // Gardée sur le disque d'abord : envoyée plus tard si besoin.
        if let Err(e) = playtime::enqueue(&state.config_dir, session.clone()) {
            tracing::error!("session de jeu non enregistrée localement: {}", e.code());
        }
    } else {
        tracing::info!("session de {} s ignorée (moins de {MIN_SESSION_SECS} s)", played.as_secs());
    }
    // La sauvegarde en premier (Steam Deck : le programme peut être arrêté peu après
    // la fermeture du jeu). Même pour une session courte : le joueur a pu sauvegarder.
    let (save, save_error) = save_sync::after_play(state, state.client().ok(), rom_id, std::time::SystemTime::from(started)).await;
    // Hors ligne : le temps de jeu reste dans la file, envoyé au retour du serveur.
    let pending = match state.online_client() {
        Ok(client) if recorded => playtime::flush(&client, &state.config_dir).await.unwrap_or_else(|_| playtime::pending_count(&state.config_dir)),
        _ => playtime::pending_count(&state.config_dir),
    };
    if let Some(job) = &shader_job {
        job.after(std::time::SystemTime::from(started)).await;
    }
    // Dossier des sauvegardes peut-être trouvé à la sortie du jeu : état à jour.
    let game = game.or_else(|| state::find(&state.config_dir, rom_id));
    Finished { duration_ms: session.duration_ms, recorded, pending, save, save_error, game }
}

/// Partage des shaders pour un jeu lancé par un émulateur dont la fiche a `shaders:`
/// (Citron, Eden…), ou repli sur l'ancien test de la console (voir `Catalog::shader_rule`).
fn shaders_job(state: &AppState, st: &state::InstalledGame, exe_dir: &std::path::Path) -> Option<crate::shaders::Job> {
    let catalog = state.catalog();
    let e = catalog.emulator_for_install(st)?;
    let rule = catalog.shader_rule(e)?;
    let emulator = e.id.clone();
    let (shader_root, cache_name) = crate::shaders::locate_rule(exe_dir, &rule)?;
    let base = crate::manager::base_url(&state.settings())?;
    let rom_dir = st.shared.as_ref()?.rom_dir.clone()?;
    Some(crate::shaders::Job {
        // Hors ligne : pas de partage des shaders pour cette partie.
        manager: state.online_client().ok()?.with_base(&base),
        emulator,
        rom_id: st.rom_id,
        shader_root,
        cache_name,
        config_dir: state.config_dir.clone(),
        roms: st.roms.iter().map(|r| rom_dir.join(rel_to_path(r))).collect(),
    })
}

/// Retient le jeu démarré par le launcher ; renvoie l'état s'il a changé.
fn remember_direct(state: &AppState, rom_id: i64, direct: DirectLaunch) -> Option<state::InstalledGame> {
    let mut st = state::find(&state.config_dir, rom_id)?;
    if st.direct_launch.as_ref() == Some(&direct) {
        return None;
    }
    st.direct_launch = Some(direct);
    match state::write_state(&state.config_dir, &st) {
        Ok(()) => Some(st),
        Err(e) => {
            tracing::error!("lancement direct non retenu: {}", e.code());
            None
        }
    }
}

#[cfg(all(test, windows, feature = "gui"))]
mod tests {
    use super::*;

    /// Tout le lancement d'un jeu PC, avec le vrai pilote : le jeu (un .cmd qui note ses variables)
    /// reçoit bien celle qui lui cache la manette recopiée
    /// (cargo test -- --ignored pc_game_ignores_the_copied_pad).
    #[tokio::test]
    #[ignore]
    async fn pc_game_ignores_the_copied_pad() {
        let dir = std::env::temp_dir().join(format!("farfa-pc-{}", uuid::Uuid::new_v4()));
        let game = dir.join("Jeux/Jeu");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("jeu.cmd"), "@set > variables.txt\r\n").unwrap();
        let st = serde_json::json!({ "romId": 7, "name": "Jeu", "target": "Windows", "archiveName": "", "executable": "jeu.cmd", "installedAt": 0, "updatedAt": 0,
            "saves": { "off": true }, "pc": { "kind": "portable", "os": "windows" } });
        std::fs::write(game.join("farfalauncher.json"), st.to_string()).unwrap();
        std::fs::write(dir.join("installed.json"), serde_json::json!({ "games": [{ "romId": 7, "gameDir": game }] }).to_string()).unwrap();
        let state = AppState::new(dir.clone(), dir.join("log"), dir.join("cache"), dir.join("Jeux"));
        let pad = PadInfo { vendor: 0x57e, product: 0x2009, ..crate::gamepad::tests::info("Switch Pro", "nintendo") };
        let started = start(&state, 7, SaveChoice::Unchanged, None, false, None, &[pad]).await.unwrap();
        tokio::task::spawn_blocking(move || started.running.wait(|| {})).await.unwrap();
        crate::virtual_pad::stop();
        let seen = std::fs::read_to_string(game.join("variables.txt")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(seen.lines().any(|l| l.starts_with(crate::virtual_pad::SDL_IGNORE) && l.contains("0x057e/0x2009")), "{seen}");
    }
}
