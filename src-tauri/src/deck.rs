//! FarfaLauncherDeck : le moteur de FarfaLauncher sans interface, pour le
//! Steam Deck. Piloté par le plugin NieRDeck (onglet Catalogue) et lancé par
//! Steam (raccourci « jouer <id> » de chaque jeu installé).
//!
//! Chaque commande écrit des lignes JSON sur la sortie standard :
//! `{"type":"progress",...}` pendant une installation, puis une seule ligne
//! `{"type":"result",...}` ou `{"type":"error","code":...,"message":...}`.
//! Les journaux vont dans `~/.config/farfalauncherdeck/logs`.
//!
//! Le jeton RomM est lu sur l'entrée standard par `config` et gardé dans
//! `~/.config/farfalauncherdeck/token` (lisible par l'utilisateur seul) : il
//! n'apparaît jamais dans les arguments, la sortie ni les journaux.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::error::{AppError, AppResult};
use crate::install::{self, programs, state, InstallJob, InstallOutcome};
use crate::platform::{self, Target};
use crate::romm::client::{normalize_server_url, RommClient};
use crate::romm::library::{self, Game};
use crate::save_sync::{SaveCheck, SaveChoice};
use crate::state::AppState;

const USAGE: &str = "FarfaLauncherDeck — moteur de FarfaLauncher pour le Steam Deck

Commandes (réponses en JSON, une ligne par message) :
  info                          version, serveur, connexion, jeux installés
  config --serveur <url> [--gestionnaire <url>] [--dossier <chemin>] [--jeton]
                                règle le serveur ; --jeton lit le jeton sur l'entrée standard
  deconnexion                   oublie le jeton
  consoles                      consoles du serveur jouables sur le Deck
  jeux <console> [<début>]      jeux d'une console (par 100)
  recherche <texte>             recherche dans tout le serveur
  installes [--resumes]         jeux installés ; --resumes : comme `jeux` (badges, filtres)
  favoris                       favoris de l'utilisateur (collection RomM, comme le launcher), avec
                                leurs résumés ; hors ligne, les derniers connus
  favori <id> oui|non           ajoute ou retire un jeu des favoris
  jeu <id>                      fiche complète d'un jeu
  image <url> [<url>...]        télécharge des images du serveur en cache, renvoie leurs chemins
  captures <id>                 captures des joueurs sur ce jeu (images : commande `image`)
  captures-importer <id> <image> [<image>...]
                                ajoute des images du Deck, datées du fichier, et les envoie
  capture-supprimer <n>         supprime une de ses captures (son id, ou « dossier/nom » en attente)
  trophees                      trophées, ceux du joueur et ses demandes en attente (envoyées si possible)
  trophee-demander              demande une validation (JSON { trophy, steps: [{ step, shot | file, date,
                                comment }] } sur l'entrée standard), renvoie `trophees`
  trophee-oublier <clé>         oublie une demande pas encore partie
  trophee-videos-envoyer        envoie les vidéos en attente (peut durer des heures)
  trophee-video-reessayer <clé> réessaie une vidéo arrêtée par une erreur
  trophee-video-oublier <clé>   abandonne une vidéo ; la demande continue
  trophee-proposer              propose un trophée ou une modification (JSON { id, trophy, seen, rom, game,
                                title, description, steps } sur l'entrée standard), renvoie `trophees`
  trophee-retirer <id> oui|non  retire une proposition (oui : le serveur l'a déjà reçue), renvoie `trophees`
  trophee-creer                 crée un trophée, publié aussitôt (administrateur, même JSON)
  trophee-archiver <id> oui|non  archive un trophée du joueur, ou le remet en service, renvoie `trophees`
  trophee-decider <id> admin|auteur
                                valide ou refuse une demande (JSON { account, step, key, shot, accept,
                                message, date } sur l'entrée standard), renvoie `trophees`
  noms <id> [<id>...]           noms de ces jeux ({ id: nom })
  installer <id> [--emulateur <id>] [--recomp [<id>]]
                                avec l'émulateur ou la recomp choisis (sinon ceux conseillés) ;
                                la façon de jouer d'avant reste installée, en réserve
  utiliser <id> recomp|emulator <id>
                                joue avec une autre façon déjà installée, sans retélécharger
  modes <id>                    modes d'un Call of Duty installé (vide pour un autre jeu)
  executables <id> [--tous]     programmes d'un jeu installé (--tous : aussi ceux que le tri écarte)
  programme <id> <programme>    lance ce programme à la place du jeu, à la prochaine partie seulement
  choisir <id> <exécutable>     termine une installation qui attend ce choix
  fiche <id> [<console>]        ce que l'onglet Informations du launcher montre en plus de `jeu` :
                                temps de jeu, nouveautés, classement, shaders partagés, page RomM
  succes <id>                   succès RetroAchievements du jeu, ceux du joueur et la progression
                                des amis (`null` si le jeu n'en a pas ; images : commande `image`)
  compte-ra                     compte RetroAchievements lié dans RomM (pseudo, page du profil RomM)
  livret <id> [<n>]             livret PDF n° n (0 par défaut) téléchargé : { path, count }
  commandes <id>                page Contrôles du launcher (jeu installé) : joueurs, boutons de la console
  rapport-fichiers <id>         fichiers joints à un rapport de bug (montrés avant l'envoi)
  signaler <id> [--apres-plantage]
                                envoie un rapport de bug ; la description est lue sur l'entrée standard
  plantage <id> oui|non         proposer (ou plus) un rapport après un plantage de ce jeu
  mes-rapports                  signalements du joueur, avec les réponses, et ceux déjà lus (`seen`)
  rapports-vus                  retient des signalements lus (JSON { id: updatedAt } sur l'entrée standard)
  repondre-rapport <id>         répond au support dans un signalement (texte sur l'entrée standard)
  support                       le support est-il en ligne ?
  avis <id>                     avis des joueurs sur un jeu (notes RomM)
  avis-publier <id> <note|-> <note /10|-> <difficulté|-> <terminé %|->
                                publie ou met à jour son avis (texte sur l'entrée standard)
  avis-supprimer <id> <note>    supprime son avis
  signalements <id>             signalements d'un jeu, tous joueurs (`null` : gestionnaire trop ancien)
  mes-demandes                  demandes de jeux du joueur
  soutien                       section « Soutenir le projet » (soutien.json du gestionnaire), `null` : cachée
  demander                      demande un jeu (JSON { name, console, link, message } sur l'entrée standard)
  limite <Mo/s>                 limite de débit des téléchargements (0 : aucune) ; SIGUSR1 la fait relire
                                à un `installer` en cours, SIGUSR2 le met en pause (téléchargement gardé)
  amis                          amis et leur présence (`null` : gestionnaire sans la présence)
  presence                      signale NieRDeck ouvert (en ligne, ou en jeu) ; à rappeler chaque minute
  presence-quitter              hors ligne tout de suite (mise en veille)
  hors-ligne oui|non            « Apparaître hors ligne »
  avatar <id>                   avatar RomM d'un joueur, téléchargé : { path }
  stats [<id>]                  statistiques d'un joueur (les siennes sans id), noms des jeux compris
  classement                    classement général du temps de jeu
  stats-masquees oui|non        « Masquer mes statistiques »
  langue <id> [fr|en]         langue du jeu (Black Ops III, recomps qui proposent l'anglais)
  historique <id>               versions précédentes de la sauvegarde
  restaurer <id> <version>      remet une version (l'actuelle est gardée dans l'historique)
  desinstaller <id> [--garder-sauvegardes]
  jouer <id> [--mode campagne|multi|zombies] [--en-ligne]
                                sauvegarde du serveur, réglages, jeu, envoi de la sauvegarde ;
                                Call of Duty : mode (sinon le premier), Plutonium en LAN sauf --en-ligne
  synchroniser [<id>]           envoie les sauvegardes changées et le temps de jeu en attente
  veille [<secondes>]           mise en veille : chaque partie en cours envoie sa sauvegarde
                                (8 s d'attente au plus), sans fermer le jeu
  reveil                        sortie de veille : sauvegardes des parties en cours changées
                                entre-temps sur le serveur (autre appareil)
  resultat <id> [<depuis>] [<attendre>]
                                dernier envoi de sauvegarde d'un jeu (fin de partie ou veille),
                                s'il date d'après <depuis> (secondes Unix), en l'attendant
                                <attendre> secondes au plus
  essai <id> [<secondes>]       smoke test : lance le jeu sans rien envoyer au serveur, vérifie
                                qu'il tient <secondes> (10 par défaut), puis le ferme

Variable FARFALAUNCHERDECK_JETON : jeton RomM pris là plutôt que dans le fichier `token`
(smoke test : le jeton n'est jamais écrit sur le disque).";

/// Fermeture demandée du jeu en cours (`jouer`), levée à la réception du signal d'arrêt de Steam.
static GAME_STOP: std::sync::OnceLock<Arc<std::sync::atomic::AtomicBool>> = std::sync::OnceLock::new();

/// Annulation de l'installation en cours (`installer`), levée par le signal d'arrêt que
/// NieRDeck envoie quand le joueur annule : le téléchargement s'arrête proprement.
static INSTALL_CANCEL: std::sync::OnceLock<CancellationToken> = std::sync::OnceLock::new();

/// Pause de l'installation en cours (SIGUSR2 de NieRDeck) : elle s'arrête comme une annulation,
/// mais ce qui est déjà téléchargé reste (`.part`), repris au prochain `installer`.
static INSTALL_PAUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Mise en veille annoncée par NieRDeck (`veille` → SIGUSR1 au `jouer` en cours).
static SUSPEND: std::sync::OnceLock<Arc<tokio::sync::Notify>> = std::sync::OnceLock::new();

fn suspend_notify() -> Arc<tokio::sync::Notify> {
    SUSPEND.get_or_init(|| Arc::new(tokio::sync::Notify::new())).clone()
}

/// Taille des pages de `jeux`.
const PAGE: usize = 100;

/// Point d'entrée du programme `farfalauncherdeck`.
pub fn main() {
    // Lancé par Steam, la sortie d'erreur est perdue : une panique va aussi dans le journal.
    std::panic::set_hook(Box::new(|info| {
        let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let msg = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        tracing::error!("panique à {place} : {msg}\n{}", std::backtrace::Backtrace::force_capture());
        emit(json!({ "type": "error", "code": "internal", "message": format!("panique à {place} : {msg}") }));
    }));
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Avant tout autre fil : retirer la variable de l'environnement est alors sans risque.
    take_env_token();
    // Journal écrit par un fil à part : sa garde le vide à la fin du programme.
    let log_guard = crate::logging::init(&config_dir().join("logs"));
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(r) => r,
        Err(e) => {
            emit(json!({ "type": "error", "code": "internal", "message": e.to_string() }));
            std::process::exit(1);
        }
    };
    let code = runtime.block_on(async move {
        // « Quitter le jeu » de Steam envoie le signal d'arrêt à tout le groupe : le
        // jeu se ferme, et ce programme doit survivre pour envoyer la sauvegarde.
        #[cfg(unix)]
        if args.first().is_some_and(|c| c == "installer") {
            // Prêt dès le début : une annulation avant le premier téléchargement compte aussi.
            let _ = INSTALL_CANCEL.set(CancellationToken::new());
            // Limite de débit des réglages ; SIGUSR1 la relit (changée pendant l'installation),
            // SIGUSR2 met l'installation en pause.
            crate::install::download::set_limit_mb(open_state().settings().download_limit_mb);
            use tokio::signal::unix::{signal, SignalKind};
            if let Ok(mut s) = signal(SignalKind::user_defined1()) {
                tokio::spawn(async move {
                    while s.recv().await.is_some() {
                        let mb = open_state().settings().download_limit_mb;
                        crate::install::download::set_limit_mb(mb);
                        tracing::info!("limite de débit relue : {mb} Mo/s (0 = aucune)");
                    }
                });
            }
            if let Ok(mut s) = signal(SignalKind::user_defined2()) {
                tokio::spawn(async move {
                    while s.recv().await.is_some() {
                        tracing::info!("installation mise en pause");
                        INSTALL_PAUSED.store(true, std::sync::atomic::Ordering::Relaxed);
                        if let Some(cancel) = INSTALL_CANCEL.get() {
                            cancel.cancel();
                        }
                    }
                });
            }
        }
        #[cfg(unix)]
        if args.first().is_some_and(|c| c == "jouer" || c == "installer") {
            use tokio::signal::unix::{signal, SignalKind};
            for kind in [SignalKind::terminate(), SignalKind::interrupt(), SignalKind::hangup()] {
                if let Ok(mut s) = signal(kind) {
                    tokio::spawn(async move {
                        while s.recv().await.is_some() {
                            if let Some(cancel) = INSTALL_CANCEL.get() {
                                tracing::info!("arrêt demandé ({kind:?}) : installation annulée");
                                cancel.cancel();
                                continue;
                            }
                            tracing::info!("arrêt demandé ({kind:?}) : fermeture du jeu, puis envoi de la sauvegarde");
                            // Le jeu tourne dans son propre groupe : on lui transmet la demande.
                            if let Some(stop) = GAME_STOP.get() {
                                stop.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                        }
                    });
                }
            }
        }
        // Mise en veille : `veille` (NieRDeck) envoie SIGUSR1 au `jouer` en cours, qui envoie
        // la sauvegarde lui-même (il tient le verrou du jeu). Posé avant le fichier
        // `sessions/<id>.jouer` : seul un `jouer` qui l'attend reçoit ce signal.
        #[cfg(unix)]
        if args.first().is_some_and(|c| c == "jouer") {
            use tokio::signal::unix::{signal, SignalKind};
            if let Ok(mut s) = signal(SignalKind::user_defined1()) {
                let notify = suspend_notify();
                tokio::spawn(async move {
                    while s.recv().await.is_some() {
                        tracing::info!("mise en veille annoncée : envoi de la sauvegarde en cours de partie");
                        notify.notify_one();
                    }
                });
            }
        }
        match run(args).await {
            Ok(result) => {
                emit(json!({ "type": "result", "data": result }));
                0
            }
            Err(e) => {
                emit(json!({ "type": "error", "code": e.code(), "message": e.to_string() }));
                1
            }
        }
    });
    drop(runtime);
    drop(log_guard);
    std::process::exit(code);
}

/// Une ligne JSON sur la sortie standard, envoyée tout de suite.
fn emit(v: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

fn home() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

fn config_dir() -> PathBuf {
    match std::env::var_os("FARFALAUNCHERDECK_CONFIG") {
        Some(d) => PathBuf::from(d),
        None => home().join(".config").join("farfalauncherdeck"),
    }
}

fn token_file(config_dir: &Path) -> PathBuf {
    config_dir.join("token")
}

/// Variable du jeton pour le smoke test (jamais écrit sur le disque).
const TOKEN_VAR: &str = "FARFALAUNCHERDECK_JETON";

/// Jeton lu dans `TOKEN_VAR` au démarrage, puis retiré de l'environnement : les jeux,
/// émulateurs et outils lancés ensuite n'en héritent pas.
static ENV_TOKEN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

fn take_env_token() {
    let token = std::env::var(TOKEN_VAR).ok();
    std::env::remove_var(TOKEN_VAR);
    let _ = ENV_TOKEN.set(token);
}

fn load_token(config_dir: &Path) -> Option<String> {
    pick_token(ENV_TOKEN.get().cloned().flatten(), config_dir)
}

/// Le jeton de l'environnement d'abord (smoke test), sinon celui du fichier `token`.
fn pick_token(env: Option<String>, config_dir: &Path) -> Option<String> {
    let clean = |t: String| Some(t.trim().to_string()).filter(|t| !t.is_empty());
    env.and_then(clean).or_else(|| std::fs::read_to_string(token_file(config_dir)).ok().and_then(clean))
}

/// Écrit le jeton, lisible par l'utilisateur seul.
fn store_token(config_dir: &Path, token: &str) -> AppResult<()> {
    std::fs::create_dir_all(config_dir).map_err(|_| AppError::Internal)?;
    let path = token_file(config_dir);
    let tmp = path.with_extension("tmp");
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp).map_err(|_| AppError::Internal)?;
        f.write_all(token.as_bytes()).map_err(|_| AppError::Internal)?;
    }
    std::fs::rename(&tmp, &path).map_err(|_| AppError::Internal)
}

/// État du moteur, comme au démarrage du launcher, avec le client connecté.
fn open_state() -> AppState {
    let config_dir = config_dir();
    let log_dir = config_dir.join("logs");
    let cache_dir = config_dir.join("cache");
    crate::saves::set_prefixes_dir(crate::pc::proton::prefixes_dir(&config_dir));
    let default_root = home().join("FarfaLauncher").join("Jeux");
    let state = AppState::new(config_dir.clone(), log_dir, cache_dir, default_root);
    // Pas de question possible sur le Deck : en cas de conflit, la plus récente gagne.
    state.newest_wins.store(true, std::sync::atomic::Ordering::Relaxed);
    if let (Some(url), Some(token)) = (state.settings().server_url, load_token(&config_dir)) {
        match RommClient::new(&url, Some(token)) {
            Ok(client) => state.set_client(Some(client)),
            Err(e) => tracing::error!("client RomM impossible: {}", e.code()),
        }
    }
    state
}

/// Catalogue de FarfaRomManager et recomps partagées, relus sur le serveur
/// (gardés tels quels s'il ne répond pas).
async fn refresh_catalog(state: &AppState) {
    crate::runtimes::refresh(state).await;
    crate::manager::refresh(state).await;
    crate::runtimes::combine(state);
}

fn rom_id(arg: Option<&String>) -> AppResult<i64> {
    arg.and_then(|a| a.parse().ok()).ok_or(AppError::Internal)
}

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn option<'a>(args: &'a [String], name: &str) -> Option<&'a String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1))
}

async fn run(args: Vec<String>) -> AppResult<Value> {
    let Some(cmd) = args.first().map(String::as_str) else {
        eprintln!("{USAGE}");
        return Err(AppError::Internal);
    };
    let rest = &args[1..];
    match cmd {
        "aide" | "--help" | "-h" => {
            eprintln!("{USAGE}");
            Ok(Value::Null)
        }
        "version" | "--version" => Ok(json!(env!("CARGO_PKG_VERSION"))),
        "info" => info(&open_state()).await,
        "config" => config(&open_state(), rest).await,
        "deconnexion" => {
            let state = open_state();
            let _ = std::fs::remove_file(token_file(&state.config_dir));
            Ok(json!({ "connected": false }))
        }
        "consoles" => consoles(&open_state()).await,
        "jeux" => {
            let state = open_state();
            let console = rom_id(rest.first())?;
            let offset = rest.get(1).and_then(|o| o.parse().ok()).unwrap_or(0);
            games_page(&state, console, offset).await
        }
        "recherche" => {
            let state = open_state();
            let term = rest.join(" ");
            let client = state.client()?;
            refresh_catalog(&state).await;
            let games = library::search_games(&client, &term, target(), 50).await?;
            Ok(json!({ "games": summaries(&state, games) }))
        }
        "installes" => {
            let state = open_state();
            if flag(rest, "--resumes") {
                return installed_summaries(&state).await;
            }
            Ok(json!({ "games": state::list_installed(&state.config_dir) }))
        }
        "favoris" => favorites(&open_state()).await,
        "favori" => {
            let state = open_state();
            let id = rom_id(rest.first())?;
            let on = match rest.get(1).map(String::as_str) {
                Some("oui") => true,
                Some("non") => false,
                _ => return Err(AppError::Internal),
            };
            let client = state.client()?;
            let rom_ids = crate::romm::favorites::set(&client, id, on).await?;
            crate::cache::save_favorites(&state.cache_dir, client.base(), &rom_ids);
            Ok(json!({ "romIds": rom_ids }))
        }
        "jeu" => game(&open_state(), rom_id(rest.first())?).await,
        "image" => images(&open_state(), rest).await,
        "captures" => {
            let (state, id) = (open_state(), rom_id(rest.first())?);
            Ok(serde_json::to_value(crate::shots::list(&state, id).await?).unwrap_or(Value::Null))
        }
        "captures-importer" => {
            let (state, id) = (open_state(), rom_id(rest.first())?);
            for path in &rest[1..] {
                crate::pictures::keep_file(&state.config_dir, &id.to_string(), Path::new(path))?;
            }
            Ok(Value::Null)
        }
        "capture-supprimer" => {
            let (state, key) = (open_state(), rest.first().ok_or(AppError::Internal)?);
            crate::trophies::check_unused(&state, key.parse().ok(), Some(key)).await?;
            match key.parse() {
                Ok(id) => crate::shots::delete(&state, id).await?,
                Err(_) => crate::shots::delete_local(&state, key).await?,
            }
            Ok(Value::Null)
        }
        "trophees" => {
            let state = open_state();
            send_shots(&state).await;
            trophies(&state).await
        }
        // JSON { trophy, steps: [{ step, shot | file, video, date, comment }] } sur l'entrée standard.
        "trophee-demander" => {
            let state = open_state();
            let request = serde_json::from_str(&read_text()?).map_err(|_| AppError::Internal)?;
            crate::trophies::request(&state, request)?;
            send_shots(&state).await;
            trophies(&state).await
        }
        "trophee-oublier" => {
            crate::trophies::forget(&open_state(), rest.first().ok_or(AppError::Internal)?)?;
            Ok(Value::Null)
        }
        // Peut durer des heures : NieRDeck le lance à part. Un seul à la fois (verrou d'un jeu qui n'existe pas).
        "trophee-videos-envoyer" => {
            let state = open_state();
            let _lock = lock(&state, -1)?;
            crate::videos::send(&state).await;
            Ok(Value::Null)
        }
        "trophee-video-reessayer" => {
            crate::videos::retry(&open_state(), rest.first().ok_or(AppError::Internal)?)?;
            Ok(Value::Null)
        }
        "trophee-video-oublier" => {
            crate::videos::forget(&open_state(), rest.first().ok_or(AppError::Internal)?).await?;
            Ok(Value::Null)
        }
        "trophee-proposer" => {
            let state = open_state();
            crate::trophies::propose(&state, serde_json::from_str(&read_text()?).map_err(|_| AppError::Internal)?)?;
            send_shots(&state).await;
            trophies(&state).await
        }
        "trophee-retirer" => {
            let state = open_state();
            let sent = rest.get(1).is_some_and(|a| a == "oui");
            crate::trophies::withdraw(&state, rest.first().ok_or(AppError::Internal)?, sent).await?;
            trophies(&state).await
        }
        "trophee-creer" => {
            let state = open_state();
            let body: Value = serde_json::from_str(&read_text()?).map_err(|_| AppError::Internal)?;
            crate::trophies::create(&state, &body).await?;
            trophies(&state).await
        }
        "trophee-archiver" => {
            let state = open_state();
            let archived = rest.get(1).is_some_and(|a| a == "oui");
            crate::trophies::act(&state, false, rest.first().ok_or(AppError::Internal)?, "/archive", &json!({ "archived": archived })).await?;
            trophies(&state).await
        }
        "trophee-decider" => {
            let state = open_state();
            let body: Value = serde_json::from_str(&read_text()?).map_err(|_| AppError::Internal)?;
            let admin = rest.get(1).is_some_and(|a| a == "admin");
            crate::trophies::act(&state, admin, rest.first().ok_or(AppError::Internal)?, "/decision", &body).await?;
            trophies(&state).await
        }
        // Noms de jeux : lus par les NieRDeck d'avant la 1.5.2 (activité des joueurs).
        "noms" => {
            let ids: Vec<i64> = rest.iter().filter_map(|a| a.parse().ok()).collect();
            let games = library::list_games_by_ids(&open_state().client()?, &ids, target()).await;
            Ok(Value::Object(games.into_iter().map(|g| (g.id.to_string(), json!(g.name))).collect()))
        }
        "installer" => {
            // `--recomp` seul force la recomp ; suivi d'un identifiant, il la choisit.
            let recomp = option(rest, "--recomp").filter(|v| !v.starts_with("--")).cloned();
            install_game(&open_state(), rom_id(rest.first())?, option(rest, "--emulateur").cloned(), flag(rest, "--recomp"), recomp).await
        }
        "utiliser" => {
            let state = open_state();
            let id = rom_id(rest.first())?;
            let kind = rest.get(1).filter(|k| matches!(k.as_str(), "recomp" | "emulator")).ok_or(AppError::Internal)?;
            let way = rest.get(2).ok_or(AppError::Internal)?;
            use_install(&state, id, kind, way)
        }
        "fiche" => sheet(&open_state(), rom_id(rest.first())?, rest.get(1).cloned().unwrap_or_default()).await,
        "succes" => achievements(&open_state(), rom_id(rest.first())?).await,
        "soutien" => Ok(crate::support::fetch(&open_state()).await.map(|i| serde_json::to_value(i).unwrap_or(Value::Null)).unwrap_or(Value::Null)),
        "demander" => {
            // JSON { name, console, link, message } sur l'entrée standard.
            let req: Value = serde_json::from_str(&read_text()?).map_err(|_| AppError::Internal)?;
            let field = |k: &str| req[k].as_str().unwrap_or("").to_string();
            crate::community::send_game_request(&open_state(), &field("name"), &field("console"), &field("link"), &field("message")).await
        }
        "limite" => {
            let mb: u32 = rest.first().and_then(|v| v.parse().ok()).ok_or(AppError::Internal)?;
            let state = open_state();
            state.update_settings(|s| s.download_limit_mb = mb)?;
            tracing::info!("limite de débit des téléchargements : {mb} Mo/s (0 = aucune)");
            Ok(json!({ "downloadLimitMb": mb }))
        }
        "amis" => {
            let state = open_state();
            Ok(crate::presence::friends(&state).await?.map(|f| serde_json::to_value(f).unwrap_or(Value::Null)).unwrap_or(Value::Null))
        }
        // NieRDeck ouvert : « en ligne » (ou « en jeu » si une partie tourne), comme le launcher
        // ouvert. À rappeler toutes les minutes (le gestionnaire oublie un compte après 3 min).
        "presence" => {
            let state = open_state();
            if !state.settings().presence_hidden {
                if let Ok(client) = crate::presence::manager(&state) {
                    let game = running_games(&state).into_iter().map(|(id, _)| id).min().map(|id| crate::presence::game_ref(&state, id));
                    crate::presence::post(&client, &crate::presence::body(game)).await;
                }
            }
            Ok(json!({ "hidden": state.settings().presence_hidden }))
        }
        "presence-quitter" => {
            crate::presence::leave(&open_state()).await;
            Ok(Value::Null)
        }
        "hors-ligne" => {
            let hidden = match rest.first().map(String::as_str) {
                Some("oui") => true,
                Some("non") => false,
                _ => return Err(AppError::Internal),
            };
            crate::presence::set_hidden(&open_state(), hidden).await?;
            Ok(json!({ "hidden": hidden }))
        }
        "avatar" => {
            let state = open_state();
            let id: i64 = rest.first().and_then(|v| v.parse().ok()).ok_or(AppError::Internal)?;
            let client = crate::presence::manager(&state)?;
            // Une version par jour, comme le launcher (friend_avatar).
            let day = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0);
            let path = crate::cache::cached_download(&client, &state.cache_dir.join("images"), &format!("ami-{id}-{day}"), &format!("api/presence/avatar/{id}"), Some("png")).await?;
            Ok(json!({ "path": path }))
        }
        "stats" => {
            let state = open_state();
            let id = rest.first().and_then(|v| v.parse().ok());
            match crate::stats::profile(&state, id).await? {
                Some(mut p) => {
                    name_stats_games(&state, &mut p).await;
                    Ok(p)
                }
                None => Ok(Value::Null),
            }
        }
        "classement" => Ok(crate::stats::ranking(&open_state()).await?.unwrap_or(Value::Null)),
        "stats-masquees" => {
            let hidden = match rest.first().map(String::as_str) {
                Some("oui") => true,
                Some("non") => false,
                _ => return Err(AppError::Internal),
            };
            crate::stats::set_hidden(&open_state(), hidden).await?;
            Ok(json!({ "hidden": hidden }))
        }
        "rapport-fichiers" => Ok(json!({ "files": crate::community::report_files(&open_state(), rom_id(rest.first())?)? })),
        "signaler" => {
            let id = rom_id(rest.first())?;
            let text = read_text()?;
            let report = crate::community::send_report(&open_state(), id, &text, flag(rest, "--apres-plantage")).await?;
            Ok(json!({ "id": report }))
        }
        "plantage" => {
            let id = rom_id(rest.first())?;
            let ask = match rest.get(1).map(String::as_str) {
                Some("oui") => true,
                Some("non") => false,
                _ => return Err(AppError::Internal),
            };
            crate::community::set_crash_prompt(&open_state(), id, ask)?;
            Ok(json!({ "romId": id, "ask": ask }))
        }
        "mes-rapports" => {
            let state = open_state();
            let reports = crate::community::my_reports(&state).await?;
            Ok(json!({ "reports": reports, "seen": state.settings().reports_seen }))
        }
        "rapports-vus" => {
            let state = open_state();
            let seen: std::collections::BTreeMap<String, u64> = serde_json::from_str(&read_text()?).map_err(|_| AppError::Internal)?;
            state.update_settings(|s| s.reports_seen.extend(seen))?;
            Ok(Value::Null)
        }
        "repondre-rapport" => {
            let id = rest.first().ok_or(AppError::Internal)?;
            crate::community::reply_report(&open_state(), id, &read_text()?).await
        }
        "support" => crate::community::support_status(&open_state()).await,
        "avis" => crate::community::game_reviews(&open_state(), rom_id(rest.first())?).await,
        "avis-publier" => {
            // avis-publier <id> <note|-> <note /10|-> <difficulté|-> <terminé %|->, texte sur l'entrée standard.
            let id = rom_id(rest.first())?;
            let num = |i: usize| rest.get(i).and_then(|v| v.parse::<i64>().ok());
            let text = read_text()?;
            crate::community::save_game_review(&open_state(), id, num(1), &text, num(2), num(3), num(4)).await
        }
        "avis-supprimer" => {
            let id = rom_id(rest.first())?;
            let note = rest.get(1).and_then(|v| v.parse().ok()).ok_or(AppError::Internal)?;
            crate::community::delete_game_review(&open_state(), id, note).await?;
            Ok(Value::Null)
        }
        "signalements" => Ok(crate::community::game_reports(&open_state(), rom_id(rest.first())?).await?.unwrap_or(Value::Null)),
        "mes-demandes" => crate::community::my_game_requests(&open_state()).await,
        "compte-ra" => {
            let account = crate::achievements::account(&open_state()).await?;
            serde_json::to_value(account).map_err(|_| AppError::Internal)
        }
        "livret" => {
            let index = rest.get(1).and_then(|n| n.parse().ok()).unwrap_or(0);
            manual(&open_state(), rom_id(rest.first())?, index).await
        }
        "commandes" => {
            let info = crate::controls::info_of(&open_state(), rom_id(rest.first())?)?;
            serde_json::to_value(info).map_err(|_| AppError::Internal)
        }
        "commandes-regler" => {
            // Boutons de chaque joueur, en JSON sur l'entrée standard.
            let binds = serde_json::from_str(&read_text()?).map_err(|_| AppError::Internal)?;
            let info = crate::controls::save_binds(&open_state(), rom_id(rest.first())?, binds)?;
            serde_json::to_value(info).map_err(|_| AppError::Internal)
        }
        "commandes-portee" => {
            let scope = serde_json::from_value(json!(rest.get(1))).map_err(|_| AppError::Internal)?;
            let info = crate::controls::save_scope(&open_state(), rom_id(rest.first())?, scope)?;
            serde_json::to_value(info).map_err(|_| AppError::Internal)
        }
        "langue" => language(&open_state(), rom_id(rest.first())?, rest.get(1).map(String::as_str)).await,
        "historique" => {
            let state = open_state();
            Ok(json!({ "versions": crate::save_sync::history(&state, rom_id(rest.first())?).await? }))
        }
        "restaurer" => {
            let state = open_state();
            let id = rom_id(rest.first())?;
            let version = rest.get(1).ok_or(AppError::Internal)?;
            // Pas pendant une partie : son `jouer` tient le verrou.
            let _lock = lock(&state, id)?;
            crate::save_sync::restore_version(&state, id, version).await?;
            Ok(json!({ "romId": id }))
        }
        "modes" => {
            // Modes d'un Call of Duty installé (vide pour un autre jeu) : NieRDeck les propose à « Jouer ».
            let state = open_state();
            let st = state::find(&state.config_dir, rom_id(rest.first())?).ok_or(AppError::NotInstalled)?;
            Ok(json!(st.pc.and_then(|p| p.cod).map(|c| c.modes()).unwrap_or_default()))
        }
        "executables" => {
            let state = open_state();
            let st = state::find(&state.config_dir, rom_id(rest.first())?).ok_or(AppError::NotInstalled)?;
            // `programs` : NieRDeck 1.5.5 ; `candidates` : versions d'avant.
            Ok(json!({ "candidates": candidates(&st), "programs": programs::of_game(&st, flag(rest, "--tous")) }))
        }
        "programme" => {
            // Autre programme du jeu, pour la prochaine partie seulement : pris par `jouer`, que
            // Steam lance juste après (rien dans les options du raccourci, qui resteraient).
            let state = open_state();
            let id = rom_id(rest.first())?;
            let st = state::find(&state.config_dir, id).ok_or(AppError::NotInstalled)?;
            let p = programs::find(&st, rest.get(1).ok_or(AppError::NoExecutable)?)?;
            std::fs::write(once_file(&state, id), &p.id).map_err(|e| crate::error::log_err(AppError::Disk, "programme choisi", e))?;
            Ok(json!({ "romId": id }))
        }
        "choisir" => choose(&open_state(), rom_id(rest.first())?, rest.get(1).cloned().ok_or(AppError::NoExecutable)?).await,
        "desinstaller" => {
            let state = open_state();
            let id = rom_id(rest.first())?;
            let _lock = lock(&state, id)?;
            state::find(&state.config_dir, id).ok_or(AppError::NotInstalled)?;
            // Comme le launcher : liens `lien:` et boiii remis en place, réserve comprise.
            install::uninstall_all(&state, id, flag(rest, "--garder-sauvegardes")).await?;
            Ok(json!({ "romId": id }))
        }
        "jouer" => {
            let mode = match option(rest, "--mode") {
                Some(m) => Some(cod_mode(m)?),
                None => None,
            };
            play(&open_state(), rom_id(rest.first())?, mode, flag(rest, "--en-ligne")).await
        }
        // Interne : veilleur lancé par `jouer`.
        "apres" => {
            let pid = rest.first().and_then(|a| a.parse().ok()).ok_or(AppError::Internal)?;
            let id = rom_id(rest.get(1))?;
            let started = rest.get(2).and_then(|a| a.parse().ok()).ok_or(AppError::Internal)?;
            // Absent si le jeu n'a pas été lancé par Steam.
            let shortcut = rest.get(3).and_then(|a| a.parse().ok());
            after_game(&open_state(), pid, id, started, shortcut).await
        }
        "synchroniser" => sync(&open_state(), rest.first().and_then(|a| a.parse().ok()), false).await,
        "veille" => suspend(&open_state(), rest.first().and_then(|a| a.parse().ok()).unwrap_or(8)).await,
        "reveil" => resume(&open_state()).await,
        "resultat" => {
            let since = rest.get(1).and_then(|a| a.parse().ok()).unwrap_or(0);
            let wait = rest.get(2).and_then(|a| a.parse().ok()).unwrap_or(0);
            Ok(wait_save_result(&open_state(), rom_id(rest.first())?, since, "", wait).await.unwrap_or(Value::Null))
        }
        "essai" => {
            let secs = rest.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
            smoke_launch(&open_state(), rom_id(rest.first())?, secs).await
        }
        _ => {
            eprintln!("{USAGE}");
            Err(AppError::Internal)
        }
    }
}

/// Texte saisi par le joueur, lu sur l'entrée standard (jamais en argument : accents, guillemets,
/// longueur). 64 Ko au plus.
fn read_text() -> AppResult<String> {
    use std::io::Read;
    let mut text = String::new();
    std::io::stdin().take(64 * 1024).read_to_string(&mut text).map_err(|_| AppError::Internal)?;
    Ok(text)
}

/// Le Deck : SteamOS (builds Linux acceptées).
fn target() -> Target {
    platform::detect()
}

async fn info(state: &AppState) -> AppResult<Value> {
    let settings = state.settings();
    let (connected, username) = match state.client() {
        Ok(client) => match crate::romm::auth::me(&client).await {
            Ok(me) => {
                crate::shots::set_owner(&state.config_dir, client.base(), me.id);
                (json!(true), Some(me.username))
            }
            Err(AppError::ServerUnreachable | AppError::Server) => (json!("offline"), None),
            Err(_) => (json!(false), None),
        },
        Err(_) => (json!(false), None),
    };
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "target": target(),
        "serverUrl": settings.server_url,
        "managerUrl": crate::manager::base_url(&settings),
        "installDir": state.install_root(),
        "connected": connected,
        "username": username,
        "installed": state::list_installed(&state.config_dir).len(),
        "pendingSessions": crate::romm::playtime::pending_count(&state.config_dir),
        "downloadLimitMb": settings.download_limit_mb,
    }))
}

async fn config(state: &AppState, args: &[String]) -> AppResult<Value> {
    let server = option(args, "--serveur").map(|u| normalize_server_url(u)).transpose()?;
    let manager = option(args, "--gestionnaire").map(|u| normalize_server_url(u)).transpose()?;
    let dir = option(args, "--dossier").map(PathBuf::from);
    if let Some(d) = &dir {
        if !d.is_absolute() {
            return Err(AppError::Internal);
        }
    }
    state.update_settings(|s| {
        if let Some(url) = &server {
            s.server_url = Some(url.clone());
        }
        if manager.is_some() {
            s.manager_url = manager.clone();
        }
        if dir.is_some() {
            s.install_dir = dir.clone();
        }
    })?;
    if flag(args, "--jeton") {
        let mut token = String::new();
        std::io::stdin().read_line(&mut token).map_err(|_| AppError::Internal)?;
        let token = token.trim();
        let url = state.server_url()?;
        let client = RommClient::new(&url, Some(token.to_string()))?;
        // Vérifié avant d'être gardé ; refusé s'il a les droits d'administration de RomM,
        // comme dans le launcher (faille SL11).
        let me = crate::romm::auth::me(&client).await?;
        if crate::romm::auth::has_admin_rights(&client, &me).await {
            tracing::warn!("jeton refusé : droits d'administration de RomM");
            return Err(AppError::TokenTooPowerful);
        }
        store_token(&state.config_dir, token)?;
        crate::shots::set_owner(&state.config_dir, &url, me.id);
        state.set_client(Some(client));
    } else if let (Some(url), Some(token)) = (server, load_token(&state.config_dir)) {
        // Serveur changé avec un jeton déjà connu (fichier ou FARFALAUNCHERDECK_JETON) : connecté tout de suite.
        state.set_client(Some(RommClient::new(&url, Some(token))?));
    }
    info(state).await
}

/// Consoles où le Deck peut jouer : recomps, jeux PC et consoles avec un émulateur.
async fn consoles(state: &AppState) -> AppResult<Value> {
    let client = state.client()?;
    refresh_catalog(state).await;
    let catalog = state.catalog();
    let me = target();
    let mut platforms = library::list_platforms(&client).await?;
    for p in platforms.iter_mut() {
        p.has_emulator = catalog.offer(&p.slug, me).is_some_and(|o| o.available) || catalog.offer(&p.fs_slug, me).is_some_and(|o| o.available);
    }
    platforms.retain(|p| p.rom_count > 0 && (p.has_emulator || crate::pc::is_pc_folder(&p.fs_slug)));
    // Les recomps sont rangées dans leur vraie console (souvent sans émulateur pour le
    // Deck) : regroupées dans une console à part, en tête.
    let recomps = deck_recomps(state).len();
    let mut list = vec![json!({ "id": RECOMPS, "slug": "recomps", "fsSlug": "recomps", "name": "Recomps", "romCount": recomps, "iconUrls": [], "hasEmulator": false })];
    list.extend(platforms.iter().map(|p| json!(p)));
    Ok(json!({ "consoles": list }))
}

/// Console virtuelle des recomps (`jeux -1`).
const RECOMPS: i64 = -1;

/// Jeux dont la recomp a une build pour le Deck.
fn deck_recomps(state: &AppState) -> Vec<i64> {
    let me = target();
    let mut ids: Vec<i64> = state
        .catalog()
        .recomps
        .iter()
        .filter(|r| r.archives(me).1.is_some())
        .flat_map(|r| r.games.iter().filter_map(|g| g.rom_id))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

async fn games_page(state: &AppState, console: i64, offset: usize) -> AppResult<Value> {
    let client = state.client()?;
    refresh_catalog(state).await;
    if console == RECOMPS {
        let mut games = library::list_games_by_ids(&client, &deck_recomps(state), target()).await;
        games.sort_by_key(|g| g.name.to_lowercase());
        return Ok(json!({ "games": summaries(state, games), "more": false, "offset": 0 }));
    }
    let (games, more) = library::list_games_page(&client, &[console], target(), offset, PAGE).await?;
    Ok(json!({ "games": summaries(state, games), "more": more, "offset": offset }))
}

/// Favoris (collection RomM, comme le launcher) avec leurs résumés ; hors ligne, la dernière
/// liste connue, sans résumés.
async fn favorites(state: &AppState) -> AppResult<Value> {
    let client = state.client()?;
    let (rom_ids, offline) = match crate::romm::favorites::list(&client).await {
        Ok(ids) => {
            crate::cache::save_favorites(&state.cache_dir, client.base(), &ids);
            (ids, false)
        }
        Err(e @ (AppError::ServerUnreachable | AppError::Server)) => match crate::cache::load_favorites(&state.cache_dir, client.base()) {
            Some(ids) => (ids, true),
            None => return Err(e),
        },
        Err(e) => return Err(e),
    };
    let games = if offline {
        Vec::new()
    } else {
        refresh_catalog(state).await;
        let mut games = library::list_games_by_ids(&client, &rom_ids, target()).await;
        games.sort_by_key(|g| g.name.to_lowercase());
        summaries(state, games)
    };
    Ok(json!({ "romIds": rom_ids, "offline": offline, "games": games }))
}

/// Jeux installés, avec les mêmes résumés que `jeux` (badges, filtres).
async fn installed_summaries(state: &AppState) -> AppResult<Value> {
    let ids: Vec<i64> = state::list_installed(&state.config_dir).iter().map(|g| g.rom_id).filter(|id| *id > 0).collect();
    let client = state.client()?;
    // Jeux lus avant le catalogue : serveur éteint, réponse vide au premier échec (NieRDeck
    // montre alors la liste locale) sans attendre aussi la mise à jour du catalogue.
    let mut games = library::list_games_by_ids(&client, &ids, target()).await;
    if games.is_empty() {
        return Ok(json!({ "games": [] }));
    }
    refresh_catalog(state).await;
    games.sort_by_key(|g| g.name.to_lowercase());
    Ok(json!({ "games": summaries(state, games) }))
}

/// Ce que la liste affiche d'un jeu, avec son état d'installation, ses façons de jouer et ses
/// badges (mêmes règles que les cartes du launcher : `play_status`).
fn summaries(state: &AppState, mut games: Vec<Game>) -> Vec<Value> {
    let catalog = state.catalog();
    let manifest = state.manifest();
    let recomps = catalog.recomp_rom_ids();
    let installed: std::collections::HashMap<i64, state::InstalledGame> = state::list_installed(&state.config_dir).into_iter().map(|g| (g.rom_id, g)).collect();
    let now = state::now() as i64;
    games.retain(|g| !manifest.is_runtime(g.id));
    games
        .iter_mut()
        .map(|g| {
            if let Some((runtime, def)) = manifest.page(g.id) {
                g.runtime = Some(crate::runtimes::link(runtime, def));
            }
            crate::runtimes::annotate(g, &catalog, &recomps, target());
            let modes = crate::play_status::play_modes(g);
            json!({
                "id": g.id,
                "name": g.name,
                "platformId": g.platform_id,
                "console": g.console,
                "coverUrl": g.cover_url,
                // Boîte 3D comme dans le launcher (BoxArt) : faces scrapées, sinon boîte détourée.
                "boxFaces": g.box_faces,
                "box3dUrl": g.box3d_url,
                "releaseYear": g.release_year,
                "recomp": g.recomp,
                "pc": g.pc.is_some(),
                "emulator": g.emulator.as_ref().filter(|e| e.available).map(|e| &e.name),
                "installed": installed.get(&g.id).is_some_and(|i| i.executable.is_some()),
                // Filtres Recomp / Émulation et badge « comment y jouer » (playModes).
                "modes": { "recomp": modes.0, "emulation": modes.1 },
                "available": crate::play_status::is_available(g),
                "detailsLoaded": g.details_loaded,
                "update": crate::play_status::has_update(g, installed.get(&g.id)),
                "createdAt": g.created_at,
                "new": crate::play_status::is_new(&g.created_at, now),
            })
        })
        .collect()
}

async fn game(state: &AppState, id: i64) -> AppResult<Value> {
    let installed = state::find(&state.config_dir, id);
    // Serveur éteint : un jeu installé garde sa page (Jouer), faite de ce que le Deck en sait,
    // après un seul essai (3 s) plutôt qu'un délai par requête (15 s).
    if let Some(st) = &installed {
        if !wait_for_server(state, 0).await {
            return Ok(json!({
                "game": { "id": id, "name": st.name },
                "installed": st,
                "offline": true,
                "canInstall": false,
                "installWith": "none",
            }));
        }
    }
    let client = state.client()?;
    refresh_catalog(state).await;
    let catalog = state.catalog();
    let mut game = crate::runtimes::fetch_details(&client, &state.manifest(), &catalog, id, target()).await?;
    crate::runtimes::annotate(&mut game, &catalog, &catalog.recomp_rom_ids(), target());
    // Recomp (ou jeu PC) pour le Deck, sinon émulateur de la console.
    let recomp_ok = game.my_archive.is_some() || game.runtime.is_some() || game.pc.is_some();
    let emulator_ok = game.emulator.as_ref().is_some_and(|e| e.available);
    Ok(json!({
        "game": game,
        "installed": installed,
        "canInstall": recomp_ok || emulator_ok,
        "installWith": if recomp_ok { "recomp" } else if emulator_ok { "emulator" } else { "none" },
    }))
}

/// Images du serveur (jaquettes, captures…) téléchargées dans le cache du programme.
async fn images(state: &AppState, urls: &[String]) -> AppResult<Value> {
    let client = state.client()?;
    let dir = state.cache_dir.join("images");
    let prefix = format!("{}/assets/", client.base());
    let mut out = serde_json::Map::new();
    for url in urls {
        if let Some(path) = crate::pictures::cached(state, url).await {
            out.insert(url.clone(), json!(path.ok()));
            continue;
        }
        // N'accepte que des ressources statiques du serveur configuré.
        let Some(rest) = url.strip_prefix(&prefix) else {
            out.insert(url.clone(), Value::Null);
            continue;
        };
        let path = crate::cache::cached_download(&client, &dir, url, &format!("assets/{rest}"), None).await.ok();
        out.insert(url.clone(), json!(path));
    }
    Ok(Value::Object(out))
}

/// Numéro du raccourci Steam qui a lancé ce programme : Steam le donne dans la moitié haute de
/// `SteamGameId`.
fn steam_shortcut() -> Option<u32> {
    let id = std::env::var("SteamGameId").ok()?.parse::<u64>().ok()?;
    u32::try_from(id >> 32).ok().filter(|n| *n != 0)
}

/// Range sur le jeu les captures prises avec STEAM + R1 pendant la partie.
fn take_shots(state: &AppState, shortcut: Option<u32>, id: i64, started: time::OffsetDateTime) {
    let (Some(steam), Some(shortcut)) = (crate::steam::steam_root(), shortcut) else {
        tracing::info!("captures Steam non reprises : raccourci du jeu inconnu");
        return;
    };
    let taken = crate::shots::take_from_steam(&state.config_dir, &steam, shortcut, id, started.into());
    if taken > 0 {
        tracing::info!("{taken} capture(s) Steam rangée(s) (jeu {id})");
    }
}

async fn trophies(state: &AppState) -> AppResult<Value> {
    Ok(serde_json::to_value(crate::trophies::view(state).await?).unwrap_or(Value::Null))
}

/// Envoie les captures demandées pour un trophée, puis les demandes ; après 25 s, le reste attend la fois suivante (NieRDeck
/// n'attend pas sans fin). Un seul programme à la fois (verrou d'un jeu qui n'existe pas).
async fn send_shots(state: &AppState) {
    let Ok(_lock) = lock(state, 0) else { return };
    if let Err(e) = crate::shots::send_pending(state, std::time::Duration::from_secs(25), &crate::trophies::wanted_shots(state)).await {
        tracing::info!("captures gardées ici ({})", e.code());
    }
    crate::trophies::send_requests(state).await;
}

/// Verrou d'un jeu entre les programmes lancés en même temps (installation et partie).
fn lock(state: &AppState, rom_id: i64) -> AppResult<std::fs::File> {
    let dir = state.config_dir.join("locks");
    std::fs::create_dir_all(&dir).map_err(|_| AppError::Internal)?;
    let file = std::fs::File::create(dir.join(format!("{rom_id}.lock"))).map_err(|_| AppError::Internal)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(_) => Err(AppError::Busy),
    }
}

/// Garde la recomp choisie pour un jeu qui en a plusieurs (comme le launcher) : elle reste la
/// sienne même si le conseil du catalogue change.
fn keep_recomp_choice(state: &AppState, id: i64, wanted: Option<String>) -> AppResult<()> {
    let catalog = state.catalog();
    let choices = catalog.recomps_for_rom(id);
    let wanted = wanted.filter(|w| choices.iter().any(|r| &r.id == w)).or_else(|| (choices.len() > 1).then(|| catalog.recomp_for_rom(id).map(|r| r.id.clone())).flatten());
    drop(catalog);
    if let Some(w) = wanted {
        if state.settings().recomp_choice.get(&id) != Some(&w) {
            tracing::info!("recomp choisie pour le jeu {id} : {w}");
            state.update_settings(|s| {
                s.recomp_choice.insert(id, w);
            })?;
            crate::runtimes::combine(state);
        }
    }
    Ok(())
}

async fn install_game(state: &AppState, id: i64, emulator: Option<String>, force_recomp: bool, recomp: Option<String>) -> AppResult<Value> {
    let _lock = lock(state, id)?;
    let client = state.client()?;
    refresh_catalog(state).await;
    if emulator.is_none() {
        keep_recomp_choice(state, id, recomp)?;
    }
    let manifest = state.manifest();
    let catalog = state.catalog();
    // Comme le launcher : la recomp si le jeu en a une pour ce système, sinon l'émulateur.
    let with_emulator = if emulator.is_some() {
        true
    } else if force_recomp || manifest.page(id).is_some() {
        false
    } else {
        let game = crate::runtimes::fetch_details(&client, &manifest, &catalog, id, target()).await?;
        game.my_archive.is_none() && game.pc.is_none()
    };
    let job = InstallJob {
        client,
        config_dir: state.config_dir.clone(),
        install_root: state.install_root(),
        target: target(),
        cancel: INSTALL_CANCEL.get_or_init(CancellationToken::new).clone(),
        proton: None,
        manifest,
        catalog,
        manager_base: crate::manager::base_url(&state.settings()),
        with_emulator,
        emulator_id: emulator,
        runtime_lock: state.runtime_lock.clone(),
        on_progress: Arc::new(|p| emit(json!({ "type": "progress", "data": p }))),
    };
    // Dossiers des jeux avant l'installation : une annulation retire celui qu'elle vient de créer.
    let root = state.install_root();
    let before: HashSet<PathBuf> = std::fs::read_dir(&root).map(|rd| rd.filter_map(Result::ok).map(|e| e.path()).collect()).unwrap_or_default();
    let result = job.run(id).await;
    if matches!(result, Err(AppError::Cancelled)) && INSTALL_PAUSED.load(std::sync::atomic::Ordering::Relaxed) {
        // En pause : le téléchargement commencé reste pour la reprise.
        return Ok(json!({ "status": "paused", "romId": id }));
    }
    if matches!(result, Err(AppError::Cancelled)) && state::find(&state.config_dir, id).is_none() {
        remove_cancelled_download(&root, &before);
    }
    match result? {
        InstallOutcome::Installed { game } => Ok(json!({ "status": "installed", "game": game })),
        InstallOutcome::NeedsChoice { game } => {
            let candidates = candidates(&game);
            Ok(json!({ "status": "needsChoice", "game": game, "candidates": candidates }))
        }
    }
}

/// Succès RetroAchievements d'un jeu, comme l'onglet « Succès » du launcher, avec `friends`
/// (progression des amis, `null` si le gestionnaire ne la donne pas). `null` : pas de succès.
async fn achievements(state: &AppState, id: i64) -> AppResult<Value> {
    let Some(game) = crate::achievements::game(state, id).await? else { return Ok(Value::Null) };
    let friends = crate::achievements::friends(state, game.ra_id).await.ok().flatten();
    let mut out = serde_json::to_value(&game).map_err(|_| AppError::Internal)?;
    out["friends"] = friends.unwrap_or(Value::Null);
    Ok(out)
}

/// Nom des jeux d'un profil de statistiques (`top`, `recent` n'ont que l'identifiant RomM) :
/// lus au serveur, sinon ceux des jeux installés.
async fn name_stats_games(state: &AppState, profile: &mut Value) {
    let mut ids: Vec<i64> = ["top", "recent"]
        .iter()
        .flat_map(|k| profile[*k].as_array().cloned().unwrap_or_default())
        .filter_map(|g| g["romId"].as_i64())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let mut names: std::collections::HashMap<i64, String> = std::collections::HashMap::new();
    if let Ok(client) = state.client() {
        for g in library::list_games_by_ids(&client, &ids, target()).await {
            names.insert(g.id, g.name);
        }
    }
    for k in ["top", "recent"] {
        if let Some(list) = profile[k].as_array_mut() {
            for g in list {
                let Some(id) = g["romId"].as_i64() else { continue };
                let name = names.get(&id).cloned().or_else(|| state::find(&state.config_dir, id).map(|st| st.name));
                g["name"] = json!(name);
            }
        }
    }
}

/// Livret PDF n° `index` d'un jeu, téléchargé dans le cache : son chemin, et combien le jeu en a.
async fn manual(state: &AppState, id: i64, index: usize) -> AppResult<Value> {
    let client = state.client()?;
    let game = library::fetch_game_details(&client, id, target()).await?;
    let manual = game.manuals.get(index).ok_or(AppError::Internal)?;
    let path = crate::cache::manual_file(&client, &state.cache_dir, id, manual).await?;
    Ok(json!({ "path": path, "count": game.manuals.len() }))
}

/// Le reste de la fiche d'un jeu (onglets Informations et Nouveautés du launcher). Chaque
/// partie vaut `null` si le serveur ne la donne pas : la fiche s'affiche quand même.
async fn sheet(state: &AppState, id: i64, console: String) -> AppResult<Value> {
    let client = state.client()?;
    refresh_catalog(state).await;
    let secs = std::time::Duration::from_secs(10);
    let playtime = tokio::time::timeout(secs, crate::romm::playtime::total_ms(&client, id)).await.ok().and_then(Result::ok).flatten();
    let ranking = tokio::time::timeout(secs, crate::stats::game_ranking(state, id)).await.ok().and_then(Result::ok).flatten();
    let shaders = match crate::manager::base_url(&state.settings()) {
        Some(base) => {
            let manager = client.with_base(&base);
            let path = format!("api/shaders/rom/{id}?systeme={}", crate::language::current_system());
            tokio::time::timeout(secs, manager.get_json::<Value>(&path)).await.ok().and_then(Result::ok)
        }
        None => None,
    };
    let changelog = state.catalog().changelog(id, &console, target());
    Ok(json!({
        "playtimeMs": playtime,
        "ranking": ranking,
        "shaders": shaders,
        "changelog": changelog,
        "rommPage": format!("{}/rom/{id}", client.base().trim_end_matches('/')),
    }))
}

/// Installation annulée d'un jeu qui n'était pas installé : le dossier qu'elle a créé ne
/// contient que le téléchargement en cours (`.farfalauncher`), on le supprime pour rendre la
/// place. Un dossier avec autre chose dedans (autre installation en même temps) est gardé.
fn remove_cancelled_download(root: &Path, before: &HashSet<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    for dir in rd.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir() && !before.contains(p)) {
        let only_partial = std::fs::read_dir(&dir).is_ok_and(|rd| rd.filter_map(Result::ok).all(|e| e.file_name() == crate::install::extract::INTERNAL_DIR));
        if only_partial {
            match std::fs::remove_dir_all(&dir) {
                Ok(()) => tracing::info!("installation annulée : {} supprimé", dir.display()),
                Err(e) => tracing::warn!("installation annulée : {} non supprimé ({e})", dir.display()),
            }
        }
    }
}

/// Met en service une installation en réserve (recomp ou émulateur) ; celle d'avant y passe.
fn use_install(state: &AppState, id: i64, kind: &str, way: &str) -> AppResult<Value> {
    let _lock = lock(state, id)?;
    let st = state::activate(&state.config_dir, id, kind, way)?;
    if kind == "recomp" && state.catalog().recomps_for_rom(id).iter().any(|r| r.id == way) && state.settings().recomp_choice.get(&id).map(String::as_str) != Some(way) {
        state.update_settings(|s| {
            s.recomp_choice.insert(id, way.to_string());
        })?;
        crate::runtimes::combine(state);
    }
    tracing::info!("« {} » se joue maintenant avec {kind} {way}", st.name);
    Ok(json!({ "installed": st }))
}

/// Langue d'un jeu installé : `{"language": "fr"|"en"|null, "bo3": bool}` (null : pas de
/// choix pour ce jeu). Avec `lang`, la change d'abord.
async fn language(state: &AppState, id: i64, lang: Option<&str>) -> AppResult<Value> {
    use crate::pc::cod;
    let st = state::find(&state.config_dir, id).ok_or(AppError::NotInstalled)?;
    if let Some(l) = lang {
        if !matches!(l, "fr" | "en") {
            return Err(AppError::Internal);
        }
    }
    if matches!(st.pc.as_ref().and_then(|p| p.cod.as_ref()), Some(cod::CodGame::Bo3)) {
        let dir = st.game_dir.clone();
        if let Some(l) = lang {
            let _lock = lock(state, id)?;
            let l = l.to_string();
            let d = dir.clone();
            tokio::task::spawn_blocking(move || -> AppResult<()> {
                cod::repair_bo3_zone(&d).map_err(|e| crate::error::log_err(AppError::Disk, "zone/ de Black Ops III", e))?;
                cod::set_bo3_language(&d, &l).map_err(|e| crate::error::log_err(AppError::Disk, "langue de Black Ops III", e))
            })
            .await
            .map_err(|_| AppError::Internal)??;
        }
        return Ok(json!({ "language": cod::bo3_language(&dir), "bo3": true }));
    }
    let rules = state.catalog().language_for_install(&st);
    if !crate::language::offers_english(&rules) {
        return Ok(json!({ "language": null, "bo3": false }));
    }
    if let Some(l) = lang {
        let _lock = lock(state, id)?;
        crate::language::set_choice(&st.game_dir, l).map_err(|e| crate::error::log_err(AppError::Disk, "langue du jeu", e))?;
    }
    Ok(json!({ "language": crate::language::choice(&st.game_dir), "bo3": false }))
}

fn candidates(st: &state::InstalledGame) -> Vec<String> {
    programs::of_game(st, false).into_iter().map(|p| p.id).collect()
}

async fn choose(state: &AppState, id: i64, executable: String) -> AppResult<Value> {
    let mut st = state::find(&state.config_dir, id).ok_or(AppError::NotInstalled)?;
    let executable = programs::choose(&mut st, &executable)?;
    let game = if st.executable.is_none() {
        let details = crate::runtimes::fetch_details(&state.client()?, &state.manifest(), &state.catalog(), id, target()).await?;
        install::finalize(&state.config_dir, st, &executable, &details).await?
    } else {
        install::change_executable(&state.config_dir, st, &executable).await?
    };
    Ok(json!({ "game": game }))
}

/// Pas de question possible pendant un lancement depuis Steam : en cas de
/// différence, la sauvegarde la plus récente l'emporte (l'autre reste en
/// copie de secours : sur le serveur, ou dans `.farfalauncher/backups`).
/// Date illisible, égalité ou pas de sauvegarde locale : le serveur gagne (jamais la locale
/// par défaut, elle pourrait être vieille de plusieurs jours).
fn save_choice(name: &str, check: &SaveCheck) -> SaveChoice {
    match check {
        SaveCheck::Conflict { local_modified, server_modified } => {
            let server = crate::save_sync::parse_server_date(server_modified);
            let choice = match (local_modified, server) {
                (Some(local), Some(server)) if *local as i64 > server => SaveChoice::Local,
                _ => SaveChoice::Server,
            };
            tracing::info!(
                "« {name} » : sauvegardes différentes (Deck : {}, serveur : {server_modified}{}) → {choice:?}",
                local_modified.map(|t| crate::save_sync::format_unix(t as i64)).unwrap_or_else(|| "aucune".into()),
                if server.is_none() { ", date illisible" } else { "" },
            );
            choice
        }
        SaveCheck::Unknown { .. } => {
            tracing::warn!("« {name} » : dossier des sauvegardes pas encore connu, mais une sauvegarde existe sur le serveur : elle sera comparée à celle du Deck après la partie (la perdante est gardée)");
            SaveChoice::Unchanged
        }
        _ => SaveChoice::Unchanged,
    }
}

/// Serveur RomM joignable ? Essayé pendant `secs` secondes au plus (Wi-Fi qui revient
/// après la veille), puis noté (`set_offline`) : hors ligne, plus d'attente à chaque requête.
async fn wait_for_server(state: &AppState, secs: u64) -> bool {
    let Ok(client) = state.client() else { return false };
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        let req = client.get("api/heartbeat").timeout(std::time::Duration::from_secs(3));
        if client.send_now(req).await.is_ok() {
            state.set_offline(false);
            return true;
        }
        if std::time::Instant::now() >= limit {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    state.set_offline(true);
    false
}

/// Étape d'avant-partie du `jouer` en cours (`sessions/<id>.lancement.json`), lue par NieRDeck
/// pendant l'écran de chargement de Steam. Retirée quand le jeu démarre (ou ne démarre pas).
static PREP_FILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

fn write_prep_step(kind: &str, detail: &str, got: u64, total: u64) {
    use crate::error::LockOrRecover;
    static LAST: std::sync::Mutex<Option<(String, std::time::Instant)>> = std::sync::Mutex::new(None);
    let Some(path) = PREP_FILE.get() else { return };
    let mut last = LAST.lock_or_recover();
    // Pendant un téléchargement : au plus deux écritures par seconde (la dernière passe toujours).
    let finished = total > 0 && got >= total;
    if !finished && last.as_ref().is_some_and(|(k, at)| k == kind && at.elapsed() < std::time::Duration::from_millis(500)) {
        return;
    }
    *last = Some((kind.to_string(), std::time::Instant::now()));
    let body = json!({ "kind": kind, "detail": detail, "got": got, "total": total, "at": state::now() });
    if let Err(e) = crate::safe_file::write_atomic(path, &body.to_string()) {
        tracing::warn!("étape du lancement non écrite: {e}");
    }
}

/// Retire le fichier d'étape à la fin de la préparation, même sur une erreur.
struct PrepGuard;
impl Drop for PrepGuard {
    fn drop(&mut self) {
        if let Some(path) = PREP_FILE.get() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Partie en cours : `sessions/<id>.jouer` (pid du `jouer`), pour `veille` et `reveil`.
fn running_file(state: &AppState, id: i64) -> PathBuf {
    let dir = state.config_dir.join("sessions");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("{id}.jouer"))
}

/// Programme demandé pour la prochaine partie (commande `programme`).
fn once_file(state: &AppState, id: i64) -> PathBuf {
    running_file(state, id).with_extension("programme")
}

/// Prend ce programme. Demande de plus d'une minute : oubliée, le jeu n'a pas démarré derrière.
fn take_once(file: &Path) -> Option<String> {
    let fresh = std::fs::metadata(file).ok()?.modified().ok()?.elapsed().is_ok_and(|e| e.as_secs() < 60);
    let id = std::fs::read_to_string(file).ok();
    let _ = std::fs::remove_file(file);
    id.filter(|_| fresh)
}

/// Parties en cours : (jeu, pid) des `jouer` encore vivants. Les fichiers d'une partie
/// finie sans nettoyage (programme tué) sont retirés.
fn running_games(state: &AppState) -> Vec<(i64, u32)> {
    let Ok(rd) = std::fs::read_dir(state.config_dir.join("sessions")) else { return Vec::new() };
    let mut out = Vec::new();
    for path in rd.filter_map(Result::ok).map(|e| e.path()) {
        if path.extension().is_none_or(|e| e != "jouer") {
            continue;
        }
        let id = path.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<i64>().ok());
        let pid = std::fs::read_to_string(&path).ok().and_then(|t| t.trim().parse::<u32>().ok());
        match (id, pid) {
            (Some(id), Some(pid)) if is_play_process(pid) => out.push((id, pid)),
            _ => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    out
}

/// `pid` est bien un `farfalauncherdeck jouer` (un pid peut être réutilisé).
fn is_play_process(pid: u32) -> bool {
    let Ok(cmd) = std::fs::read(format!("/proc/{pid}/cmdline")) else { return false };
    let args: Vec<&[u8]> = cmd.split(|b| *b == 0).collect();
    args.get(1).is_some_and(|a| *a == b"jouer")
}

/// Dernier envoi de sauvegarde d'un jeu, lu par NieRDeck (`resultat`) pour le dire au joueur.
fn save_result_file(state: &AppState, id: i64) -> PathBuf {
    let dir = state.config_dir.join("sessions");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("{id}.sauvegarde.json"))
}

/// `moment` : `fin` (fin de partie) ou `veille`.
fn write_save_result(state: &AppState, id: i64, moment: &str, save: &crate::save_sync::SaveUpload, error: Option<&AppError>) {
    write_end_result(state, id, moment, save, error, None);
}

/// `write_save_result`, avec le plantage de la partie qui vient de finir : NieRDeck propose alors
/// un rapport (`askReport`), sauf si le joueur l'a coupé pour ce jeu.
fn write_end_result(state: &AppState, id: i64, moment: &str, save: &crate::save_sync::SaveUpload, error: Option<&AppError>, crash: Option<&crate::launch::Crash>) {
    let st = state::find(&state.config_dir, id);
    let no_dir = st.as_ref().is_some_and(|st| st.saves.dir.is_none());
    let ask_report = crate::community::ask_report(crash, &state.settings().crash_prompt_off, id);
    let body = json!({
        "crash": crash,
        "askReport": ask_report,
        "romId": id,
        "name": st.as_ref().map(|s| s.name.clone()),
        "at": state::now(),
        "moment": moment,
        "save": save,
        // `off` sans dossier connu : rien n'a pu être envoyé (pas un choix du joueur).
        "noSaveDir": no_dir,
        "error": error.map(|e| json!({ "code": e.code(), "message": e.to_string() })),
    });
    if let Err(e) = crate::safe_file::write_atomic(&save_result_file(state, id), &body.to_string()) {
        tracing::warn!("résultat de la sauvegarde non écrit: {e}");
    }
}

/// Résultat d'après `since` (et du `moment` donné, s'il n'est pas vide), attendu `wait`
/// secondes au plus.
async fn wait_save_result(state: &AppState, id: i64, since: u64, moment: &str, wait: u64) -> Option<Value> {
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(wait);
    loop {
        let found = std::fs::read_to_string(save_result_file(state, id))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .filter(|v| v["at"].as_u64().is_some_and(|at| at >= since) && (moment.is_empty() || v["moment"] == moment));
        if found.is_some() || std::time::Instant::now() >= limit {
            return found;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

/// Mise en veille (NieRDeck) : chaque partie en cours envoie sa sauvegarde (SIGUSR1 à son
/// `jouer`, qui tient le verrou du jeu), attendue `wait` secondes au plus.
async fn suspend(state: &AppState, wait: u64) -> AppResult<Value> {
    let since = state::now();
    let games = running_games(state);
    for (id, pid) in &games {
        let sent = std::process::Command::new("kill").args(["-USR1", &pid.to_string()]).status().is_ok_and(|s| s.success());
        tracing::info!("mise en veille : partie du jeu {id} prévenue (pid {pid}, {})", if sent { "ok" } else { "échec" });
    }
    let mut out = Vec::new();
    for (id, _) in games {
        let r = wait_save_result(state, id, since, "veille", wait).await;
        out.push(r.unwrap_or_else(|| json!({ "romId": id, "timeout": true })));
    }
    Ok(json!({ "games": out }))
}

/// Sortie de veille (NieRDeck) : pour chaque partie en cours, la sauvegarde du serveur
/// a-t-elle changé depuis le dernier échange (partie jouée ailleurs pendant la veille) ?
async fn resume(state: &AppState) -> AppResult<Value> {
    let games = running_games(state);
    if games.is_empty() {
        return Ok(json!({ "games": [] }));
    }
    // Le Wi-Fi revient quelques secondes après la veille.
    if !wait_for_server(state, 20).await {
        tracing::warn!("sortie de veille : serveur injoignable, sauvegardes non vérifiées");
        return Ok(json!({ "games": [], "offline": true }));
    }
    let client = state.client()?;
    let mut out = Vec::new();
    for (id, _) in games {
        let Some(st) = state::find(&state.config_dir, id) else { continue };
        if st.saves.off || st.saves.dir.is_none() {
            continue;
        }
        let store = crate::save_store::SaveStore::of(&state.config_dir, &state.catalog(), &state.settings(), client.clone(), &st);
        let changed = match store.find().await {
            Ok(Some(remote)) if st.saves.synced_server.as_deref() != Some(remote.updated_at.as_str()) => {
                // Date changée : le contenu aussi ? (copie refaite sans changement…)
                match store.download(&remote).await.ok().and_then(|b| crate::saves::hash_zip(&b).ok()) {
                    Some(h) => h.is_some() && h != st.saves.synced_hash,
                    None => true,
                }
            }
            _ => false,
        };
        if changed {
            tracing::warn!("« {} » : sauvegarde changée sur le serveur pendant la veille (autre appareil)", st.name);
        }
        out.push(json!({ "romId": id, "name": st.name, "changed": changed }));
    }
    Ok(json!({ "games": out }))
}

/// Mode d'un Call of Duty donné à `jouer --mode`.
fn cod_mode(arg: &str) -> AppResult<crate::pc::cod::CodMode> {
    use crate::pc::cod::CodMode;
    match arg.to_lowercase().as_str() {
        "sp" | "campagne" | "solo" => Ok(CodMode::Sp),
        "mp" | "multi" | "multijoueur" => Ok(CodMode::Mp),
        "zm" | "zombies" => Ok(CodMode::Zm),
        _ => Err(AppError::ModeRequired),
    }
}

/// Mode d'un Call of Duty lancé par Steam : celui demandé (`--mode`), sinon le premier du jeu
/// (la campagne). Le raccourci Steam n'en donne pas : sans ce choix, `jouer` s'arrêtait sur
/// `mode_required`. Plutonium en LAN par défaut : pas de compte à connecter sur le Deck.
fn deck_cod_choice(st: &state::InstalledGame, mode: Option<crate::pc::cod::CodMode>, online: bool) -> AppResult<Option<crate::play::CodChoice>> {
    let Some(game) = st.pc.as_ref().and_then(|p| p.cod) else { return Ok(None) };
    let modes = game.modes();
    let mode = match mode {
        Some(m) if modes.iter().any(|i| i.mode == m) => m,
        Some(_) => return Err(AppError::ModeRequired),
        None => modes.first().map(|i| i.mode).ok_or(AppError::ModeRequired)?,
    };
    tracing::info!("« {} » : mode {mode:?}{}", st.name, if online { " en ligne" } else { "" });
    Ok(Some(crate::play::CodChoice::new(mode, online)))
}

async fn play(state: &AppState, id: i64, mode: Option<crate::pc::cod::CodMode>, cod_online: bool) -> AppResult<Value> {
    let _lock = lock(state, id)?;
    let st = state::find(&state.config_dir, id).ok_or(AppError::NotInstalled)?;
    st.executable.as_ref().ok_or(AppError::NoExecutable)?;
    let cod = deck_cod_choice(&st, mode, cod_online)?;
    let program = take_once(&once_file(state, id));
    let _ = PREP_FILE.set(running_file(state, id).with_extension("lancement.json"));
    crate::launch::on_step(write_prep_step);
    let prep = PrepGuard;
    crate::launch::step("server", "", 0, 0);
    // Sortie de veille : le Wi-Fi met quelques secondes à revenir. Sans serveur, on joue
    // avec la locale ; avant d'être envoyée, elle sera comparée au serveur (garde-fou).
    let online = wait_for_server(state, 10).await;
    if !online && state.client().is_ok() {
        tracing::warn!("« {} » : serveur injoignable après 10 s, partie hors ligne (sauvegarde comparée au serveur avant l'envoi)", st.name);
    }
    // Réglages du catalogue à jour (langue, optimisations) ; hors ligne, ceux du cache.
    if online {
        refresh_catalog(state).await;
    }
    crate::launch::step("save", "", 0, 0);
    let check = match crate::save_sync::check(state, id).await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("« {} » : sauvegardes non comparées ({}), on joue avec la locale", st.name, e.code());
            SaveCheck::Ready
        }
    };
    let choice = save_choice(&st.name, &check);
    tracing::info!("« {} » : lancement depuis le Deck (sauvegarde : {choice:?})", st.name);
    #[cfg(not(feature = "gui"))]
    let pads = crate::gamepad::snapshot();
    // Compilé avec le launcher : ses manettes sont déjà lues.
    #[cfg(feature = "gui")]
    let pads = crate::gamepad::connected();
    crate::launch::step("prepare", "", 0, 0);
    let started = crate::play::start(state, id, choice, cod, false, program.as_deref(), &pads).await;
    drop(prep);
    let started = match started {
        Ok(s) => s,
        Err(e) => {
            // Steam ne montre pas la réponse de `jouer` : l'erreur reste au moins dans le journal.
            tracing::error!("« {} » : lancement impossible ({})", st.name, e.code());
            return Err(e);
        }
    };
    emit(json!({ "type": "started", "data": { "romId": id, "saveChoice": format!("{choice:?}") } }));
    let crate::play::Started { running, started, clock, shader_job, .. } = started;
    let _ = GAME_STOP.set(running.stop_flag());
    spawn_watcher(id, started.unix_timestamp());
    let running_marker = running_file(state, id);
    let _ = std::fs::write(&running_marker, std::process::id().to_string());
    let presence = presence_while_playing(state, id);
    // Jeu d'émulateur : ses raccourcis sur les boutons du Deck, jusqu'à la fin de la partie.
    let game_over = Arc::new(std::sync::atomic::AtomicBool::new(false));
    #[cfg(target_os = "linux")]
    if let Some(b) = crate::controls::target_of(state, &st).1 {
        let (_, binds) = crate::controls::current(&state.config_dir, &crate::controls::Target { rom_id: id, emulator: &b.emulator, layout: b.layout });
        crate::deck_buttons::watch(crate::deck_buttons::bound(&b.emulator, binds.first().and_then(Option::as_ref)), game_over.clone());
    }
    let mut game = tokio::task::spawn_blocking(move || running.wait_outcome(|| {}));
    let suspend = suspend_notify();
    let (learned, crash) = loop {
        tokio::select! {
            r = &mut game => break r.unwrap_or((None, None)),
            _ = suspend.notified() => {
                // Mise en veille : la sauvegarde part maintenant, le jeu reste ouvert.
                if state.is_offline() {
                    wait_for_server(state, 2).await;
                }
                let (save, error) = crate::save_sync::upload_during_play(state, id, std::time::SystemTime::from(started)).await;
                tracing::info!("« {} » : sauvegarde à la mise en veille → {save:?}", st.name);
                write_save_result(state, id, "veille", &save, error.as_ref());
            }
        }
    };
    game_over.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Some((task, client)) = presence {
        task.abort();
        // Partie finie : le Deck n'a pas de launcher ouvert, le joueur passe hors ligne.
        let _ = tokio::time::timeout(std::time::Duration::from_secs(3), client.send(client.delete("api/presence", &json!({})))).await;
    }
    // Launcher du jeu ou artbook ouvert puis refermé aussitôt : pas un plantage.
    let crash = crash.filter(|_| program.is_none());
    let crashed = crash.is_some();
    // Partie commencée hors ligne : le serveur est peut-être revenu.
    if state.is_offline() {
        wait_for_server(state, 3).await;
    }
    let finished = crate::play::finish(state, id, started, clock, learned, shader_job).await;
    // Avant l'annonce de la fin : NieRDeck relit alors les captures.
    take_shots(state, steam_shortcut(), id, started);
    write_end_result(state, id, "fin", &finished.save, finished.save_error.as_ref(), crash.as_ref());
    let _ = std::fs::remove_file(&running_marker);
    // Statistiques entre amis : la session part aussi au gestionnaire (sans retenir plus de 10 s).
    let _ = tokio::time::timeout(std::time::Duration::from_secs(10), crate::stats::sync(state)).await;
    // Fin de partie traitée ici : le veilleur n'a plus que la synchronisation à vérifier.
    let _ = std::fs::write(session_marker(state, id, started.unix_timestamp()), b"");
    Ok(json!({ "finished": finished, "crashed": crashed, "crash": crash }))
}

/// Essai permis : un jeu d'émulateur sans shaders partagés (`shaders:`) ni sauvegarde à
/// compléter au lancement (`{profil}`). Écart E9 : la fiche décide, quelle que soit la console.
fn smoke_allowed(catalog: &crate::manager::Catalog, st: &state::InstalledGame) -> bool {
    st.pc.is_none() && catalog.emulator_for_install(st).is_some_and(|e| smoke_emulator(catalog, e))
}

fn smoke_emulator(catalog: &crate::manager::Catalog, e: &crate::manager::Emulator) -> bool {
    catalog.shader_rule(e).is_none() && !crate::switch_saves::has_profile_rule(e)
}

/// Smoke test (`scripts/smoke-test.ps1`) : lance un jeu installé comme `jouer`, mais sans
/// rien écrire sur le serveur.
/// - Seulement un jeu d'émulateur sans partage avec le serveur (`smoke_allowed`) : `play::start`
///   ne prépare alors ni jeu PC (client Call of Duty) ni partage des shaders
///   (`shaders::Job::before` peut envoyer au gestionnaire). Le reste est refusé.
/// - `SaveChoice::Unchanged` : ni téléchargement ni envoi de sauvegarde.
/// - Ni `play::finish` (temps de jeu, sauvegarde, shaders), ni `stats::sync`, ni la présence.
/// Le jeu doit tenir `secs` secondes, puis il est fermé (prié de se fermer, puis arrêté).
async fn smoke_launch(state: &AppState, id: i64, secs: u64) -> AppResult<Value> {
    use std::sync::atomic::{AtomicBool, Ordering};
    let _lock = lock(state, id)?;
    let st = state::find(&state.config_dir, id).ok_or(AppError::NotInstalled)?;
    st.executable.as_ref().ok_or(AppError::NoExecutable)?;
    // Réglages du catalogue à jour (lecture seule), comme `jouer`.
    if state.client().is_ok() {
        refresh_catalog(state).await;
    }
    if !smoke_allowed(&state.catalog(), &st) {
        tracing::warn!("essai refusé pour « {} » : seulement un jeu d'émulateur sans shaders partagés ni sauvegarde à compléter (rien ne doit partir au serveur)", st.name);
        return Err(AppError::NotAvailable);
    }
    let crate::play::Started { running, shader_job, .. } = crate::play::start(state, id, SaveChoice::Unchanged, None, false, None, &[]).await?;
    // Impossible sans `shaders:` ; vérifié quand même : aucun partage de shaders.
    debug_assert!(shader_job.is_none());
    emit(json!({ "type": "started", "data": { "romId": id } }));
    let stop = running.stop_flag();
    let window = Arc::new(AtomicBool::new(false));
    let seen = window.clone();
    let mut game = tokio::task::spawn_blocking(move || running.wait_outcome(|| seen.store(true, Ordering::Relaxed)));
    // Fini avant le délai : le jeu s'est fermé tout seul (planté).
    let early = tokio::time::timeout(std::time::Duration::from_secs(secs), &mut game).await.ok();
    let alive = early.is_none();
    stop.store(true, Ordering::Relaxed);
    let (_, crash) = match early {
        Some(r) => r,
        None => game.await,
    }
    .unwrap_or((None, None));
    Ok(json!({ "romId": id, "alive": alive, "seconds": secs, "window": window.load(Ordering::Relaxed), "crash": crash }))
}

/// Présence des amis pendant la partie : « en jeu » toutes les 60 s (sauf « Apparaître hors
/// ligne » ou hors ligne). Si Steam arrête ce programme, le gestionnaire l'oublie après 3 min.
fn presence_while_playing(state: &AppState, id: i64) -> Option<(tokio::task::JoinHandle<()>, crate::romm::client::RommClient)> {
    if state.settings().presence_hidden {
        return None;
    }
    let client = crate::presence::manager(state).ok()?;
    let body = crate::presence::body(Some(crate::presence::game_ref(state, id)));
    let c = client.clone();
    let task = tokio::spawn(async move {
        loop {
            crate::presence::post(&c, &body).await;
            tokio::time::sleep(std::time::Duration::from_secs(crate::presence::INTERVAL_SECS)).await;
        }
    });
    Some((task, client))
}

/// Partie dont `jouer` a terminé lui-même le traitement (temps de jeu enregistré).
fn session_marker(state: &AppState, id: i64, started: i64) -> PathBuf {
    let dir = state.config_dir.join("sessions");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("{id}-{started}.done"))
}

/// En mode Jeu, « Quitter le jeu » de Steam arrête ce programme peu après le jeu,
/// parfois avant l'envoi de la sauvegarde. Un veilleur lancé hors de Steam
/// (service utilisateur systemd) attend sa fin, puis finit le travail : temps de
/// jeu et sauvegarde.
fn spawn_watcher(id: i64, started: i64) {
    #[cfg(target_os = "linux")]
    {
        let Ok(exe) = std::env::current_exe() else { return };
        let mut cmd = std::process::Command::new("systemd-run");
        cmd.args(["--user", "--quiet", "--collect", "--unit", &format!("farfalauncherdeck-{id}-{started}")]);
        if let Some(dir) = std::env::var_os("FARFALAUNCHERDECK_CONFIG") {
            cmd.arg(format!("--setenv=FARFALAUNCHERDECK_CONFIG={}", dir.to_string_lossy()));
        }
        cmd.arg("--").arg(exe).args(["apres", &std::process::id().to_string(), &id.to_string(), &started.to_string()]);
        cmd.args(steam_shortcut().map(|n| n.to_string()));
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        match cmd.status() {
            Ok(s) if s.success() => tracing::info!("veilleur de fin de partie lancé"),
            other => tracing::warn!("veilleur de fin de partie non lancé: {other:?}"),
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (id, started);
}

/// Veilleur : attend la fin du programme `pid` (la partie), puis enregistre le
/// temps de jeu s'il ne l'a pas fait et envoie la sauvegarde.
async fn after_game(state: &AppState, pid: u32, id: i64, started: i64, shortcut: Option<u32>) -> AppResult<Value> {
    // Lancé avec la partie : mesure le temps de jeu sans la veille.
    let clock = std::time::Instant::now();
    let proc_dir = PathBuf::from(format!("/proc/{pid}"));
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(24 * 3600);
    while proc_dir.exists() && std::time::Instant::now() < limit {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
    let marker = session_marker(state, id, started);
    // `jouer` arrêté par Steam : son fichier de partie reste.
    if std::fs::read_to_string(running_file(state, id)).ok().is_some_and(|p| p.trim() == pid.to_string()) {
        let _ = std::fs::remove_file(running_file(state, id));
    }
    let finished_normally = marker.exists();
    if finished_normally {
        let _ = std::fs::remove_file(&marker);
    } else if let Ok(start) = time::OffsetDateTime::from_unix_timestamp(started) {
        let end = time::OffsetDateTime::now_utc();
        let played = clock.elapsed();
        take_shots(state, shortcut, id, start);
        tracing::info!("partie arrêtée avant sa fin normale : temps de jeu et sauvegarde repris par le veilleur");
        if played.as_secs() as i64 >= crate::play::MIN_SESSION_SECS {
            if let Err(e) = crate::romm::playtime::enqueue(&state.config_dir, crate::romm::playtime::PendingSession::new(id, start, end, played)) {
                tracing::error!("session de jeu non enregistrée localement: {}", e.code());
            }
        }
    }
    // Le résultat de `jouer` reste, sauf si le veilleur a fait le travail (ou envoyé à son tour).
    sync(state, Some(id), !finished_normally).await
}

/// Envoie les sauvegardes changées depuis le dernier échange (partie interrompue
/// par Steam avant l'envoi…) et le temps de jeu en attente. Appelé par NieRDeck
/// à la fermeture d'un jeu.
/// `report` : écrit le résultat (`resultat`) de chaque jeu ; sinon seulement d'un envoi.
async fn sync(state: &AppState, only: Option<i64>, report: bool) -> AppResult<Value> {
    let client = state.client()?;
    let since = std::time::SystemTime::now() - std::time::Duration::from_secs(6 * 3600);
    let mut out = Vec::new();
    for st in state::list_installed(&state.config_dir) {
        if only.is_some_and(|id| id != st.rom_id) || st.saves.dir.is_none() || st.saves.off {
            continue;
        }
        // Jeu en cours (son `jouer` tient le verrou) : il enverra lui-même.
        let Ok(_lock) = lock(state, st.rom_id) else { continue };
        let (save, error) = crate::save_sync::after_play(state, Some(client.clone()), st.rom_id, since).await;
        if only.is_some() && (report || !matches!(save, crate::save_sync::SaveUpload::Unchanged | crate::save_sync::SaveUpload::Off)) {
            write_save_result(state, st.rom_id, "fin", &save, error.as_ref());
        }
        out.push(json!({ "romId": st.rom_id, "save": save, "error": error }));
    }
    let pending = crate::romm::playtime::flush(&client, &state.config_dir).await.unwrap_or_else(|_| crate::romm::playtime::pending_count(&state.config_dir));
    // En dernier : les images sont plus longues à envoyer que le reste.
    send_shots(state).await;
    Ok(json!({ "games": out, "pendingSessions": pending }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asked_program_is_used_once() {
        let file = std::env::temp_dir().join(format!("farfa-deck-programme-{}", std::process::id()));
        std::fs::write(&file, "Launcher.exe").unwrap();
        assert_eq!(take_once(&file).as_deref(), Some("Launcher.exe"));
        assert_eq!(take_once(&file), None);
        // Demande oubliée : le jeu, lancé plus tard, repart normalement.
        std::fs::write(&file, "Launcher.exe").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(120);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
        assert_eq!(take_once(&file), None);
        assert!(!file.exists());
    }

    #[test]
    fn token_from_env_first_then_file() {
        let dir = std::env::temp_dir().join(format!("farfa-deck-token-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Ni variable ni fichier.
        assert_eq!(pick_token(None, &dir), None);
        std::fs::write(token_file(&dir), " rmm_fichier \n").unwrap();
        // Fichier seul, nettoyé.
        assert_eq!(pick_token(None, &dir).as_deref(), Some("rmm_fichier"));
        // La variable passe avant le fichier.
        assert_eq!(pick_token(Some("rmm_variable".into()), &dir).as_deref(), Some("rmm_variable"));
        // Variable vide : le fichier.
        assert_eq!(pick_token(Some("  ".into()), &dir).as_deref(), Some("rmm_fichier"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Écart E9 : l'essai est refusé pour un émulateur qui a `shaders:` ou une sauvegarde à
    // compléter (`{profil}`), quelle que soit sa console ; permis sinon, même sur Switch.
    #[test]
    fn smoke_test_depends_on_the_card_not_the_console() {
        let catalog: crate::manager::Catalog = serde_json::from_str(r#"{"emulators":[
            {"id":"a","name":"A","consoles":["gba"],"version":{"cle":"k","nom":"1"},"shaders":"cache/{titleid}/v.bin"},
            {"id":"b","name":"B","consoles":["wii"],"version":{"cle":"k","nom":"1"},"saves":{"dir":"nand/{profil}"}},
            {"id":"c","name":"C","consoles":["switch"],"version":{"cle":"k","nom":"1"},"saves":{"dir":"saves"},"shaders":false},
            {"id":"s","name":"S","consoles":["switch"],"version":{"cle":"k","nom":"1"},"saves":{"dir":"saves"}},
            {"id":"d","name":"D","consoles":["psx"],"version":{"cle":"k","nom":"1"},"saves":{"dir":"{romdir}"}}]}"#).unwrap();
        let ok: Vec<bool> = catalog.emulators.iter().map(|e| smoke_emulator(&catalog, e)).collect();
        // s : Switch sans `shaders:` → ancienne règle, partage, donc refusé.
        assert_eq!(ok, [false, false, true, false, true]);
    }
}
