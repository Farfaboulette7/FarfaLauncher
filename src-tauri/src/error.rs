//! Erreurs de l'application.
//!
//! Chaque erreur porte un `code` stable (que l'interface utilise pour réagir,
//! ex. retour à l'écran de connexion sur `auth_invalid`) et un message en
//! français compréhensible par un non-informaticien. Le détail technique ne
//! part que dans les logs.

use serde::Serialize;

#[derive(Debug, Clone, thiserror::Error)]
pub enum AppError {
    #[error("Adresse du serveur invalide.")]
    InvalidServerUrl,
    #[error("Pour votre sécurité, l'adresse du serveur doit commencer par https:// (http:// n'est accepté que sur le réseau local).")]
    InsecureServerUrl,
    #[error("Aucun serveur RomM n'a répondu à cette adresse. Vérifiez l'adresse et votre connexion Internet.")]
    ServerUnreachable,
    #[error("Ce serveur ne semble pas être un serveur RomM.")]
    NotRomm,
    #[error("Aucun serveur n'est configuré.")]
    NoServer,
    #[error("Votre session a expiré ou votre accès a été retiré. Reconnectez-vous.")]
    AuthInvalid,
    #[error("Votre compte n'a pas les droits nécessaires. Demandez à l'administrateur du serveur.")]
    Forbidden,
    #[error("Ce code d'appairage est invalide ou a expiré. Générez-en un nouveau dans RomM.")]
    PairCodeInvalid,
    #[error("Trop de tentatives. Patientez une minute puis réessayez.")]
    RateLimited,
    #[error("Ce token n'a pas un format valide (il doit commencer par rmm_).")]
    TokenFormat,
    #[error("Le serveur a refusé ce token. Il a peut-être été révoqué ou a expiré.")]
    TokenRejected,
    /// Jeton collé (ou code d'appairage) d'un compte administrateur qui a les droits
    /// d'administration : refusé, un jeu piégé pourrait le lire (faille SL11).
    #[error("Ce token a les droits d'administration de RomM (gestion des comptes). Un jeu lancé par le launcher pourrait les utiliser : utilisez plutôt « Se connecter avec le navigateur », ou créez dans RomM un token avec seulement les droits du launcher.")]
    TokenTooPowerful,
    #[error("Impossible d'accéder au trousseau sécurisé du système.")]
    Keychain,
    #[error("Aucune plateforme avec des jeux n'a été trouvée sur ce serveur RomM.")]
    PlatformMissing,
    #[error("Cette fonction demande une autorisation de plus : reconnectez-vous une fois (Paramètres → Se déconnecter).")]
    ScopeMissing,
    #[error("Ce dossier ne peut pas servir de dossier de sauvegardes (trop large ou trop volumineux). Choisissez le dossier qui contient uniquement les sauvegardes du jeu.")]
    SaveDirInvalid,
    #[error("Impossible de lire ou d'écrire le cache local.")]
    Cache,
    #[error("Téléchargement impossible. Vérifiez votre connexion et réessayez.")]
    Download,
    #[error("Le fichier téléchargé est corrompu. Réessayez l'installation.")]
    Integrity,
    #[error("Impossible d'écrire dans le dossier d'installation. Vérifiez qu'il existe et que vous y avez accès.")]
    Disk,
    #[error("Le disque est plein. Libérez de l'espace puis réessayez.")]
    DiskFull,
    /// Désinstallation : un dossier d'avant le launcher (repère `.farfa-migre`) n'a pas pu
    /// retourner à son chemin d'origine. Rien n'a été effacé, la désinstallation est arrêtée.
    #[error("Le dossier {path} n'a pas pu être remis à sa place : rien n'a été effacé. Fermez le programme qui l'utilise ou libérez de la place, puis réessayez.")]
    FolderNotRestored { path: String },
    #[error("Le pilote de la manette n'a pas été installé. Réessayez et acceptez la demande de Windows ; si vous l'aviez acceptée, redémarrez l'ordinateur.")]
    #[cfg_attr(not(windows), allow(dead_code))]
    PadDriver,
    #[error("Le pilote n'a pas été désinstallé. Réessayez et acceptez la demande de Windows, ou retirez-le dans Paramètres de Windows > Applications.")]
    #[cfg_attr(not(windows), allow(dead_code))]
    PadDriverKept,
    #[error("Un jeu est en cours. Fermez-le avant de désinstaller un pilote de manette.")]
    PadDriverInUse,
    #[error("Espace disque insuffisant : il faut {needed}, il reste {available}.")]
    NotEnoughSpace { needed: String, available: String },
    #[error("L'archive du jeu est illisible ou endommagée.")]
    Extract,
    #[error("Ce jeu 3DS doit être déchiffré, mais les clés de la console manquent sur le serveur. Prévenez l'administrateur.")]
    KeysMissing,
    #[error("Ce jeu 3DS est abîmé sur le serveur et ne peut pas être lancé. Prévenez l'administrateur.")]
    RomDamaged,
    #[error("Ce jeu 3DS n'a pas pu être déchiffré. Les détails sont dans les logs.")]
    Decrypt,
    #[error("Aucun exécutable n'a été trouvé dans ce jeu.")]
    NoExecutable,
    #[error("La construction du jeu n'est pas finie : reprenez-la depuis la page du jeu.")]
    BuildPending,
    #[error("Ce jeu n'est pas disponible pour votre système.")]
    NotAvailable,
    /// « Installer la version de test » : elle est plus ancienne que le launcher en service
    /// (le joueur a reçu entre-temps une version plus récente). Refusée (faille SL7).
    #[error("Cette version de test est plus ancienne que votre launcher : elle n'est plus utile, la correction est sans doute déjà dans votre version.")]
    TestVersionTooOld,
    #[error("Une installation de ce jeu est déjà en cours.")]
    Busy,
    #[error("Ce jeu n'est pas installé.")]
    NotInstalled,
    #[error("Opération annulée.")]
    Cancelled,
    #[error("Impossible de lancer le jeu. Essayez de choisir un autre exécutable, ou consultez les logs.")]
    LaunchFailed,
    #[error("Ce jeu est déjà en cours d'exécution.")]
    AlreadyRunning,
    #[error("Un dossier du même nom existe déjà à cet endroit. Choisissez un autre emplacement.")]
    DestinationExists,
    #[error("Impossible de déplacer le jeu à l'intérieur de son propre dossier.")]
    MoveIntoItself,
    #[error("L'installation du jeu a échoué ou a été annulée dans la fenêtre de l'installateur.")]
    InstallerFailed,
    #[error("Impossible de préparer Proton (téléchargement ou version introuvable). Vérifiez votre connexion ou choisissez une autre version.")]
    ProtonUnavailable,
    #[error("Plutonium n'est pas encore installé : vérifiez votre connexion puis relancez le jeu.")]
    PlutoniumMissing,
    #[error("Choisissez un mode de jeu.")]
    ModeRequired,
    /// Refus expliqué par le gestionnaire (écran « Admin » : fiche invalide, trophée changé…) : son message est montré tel quel.
    #[error("{message}")]
    Refused { message: String },
    #[error("L'image de la capture est noire : ce jeu bloque les captures en plein écran exclusif. Dans ses options d'affichage, choisissez « fenêtré sans bordure ».")]
    CaptureBlack,
    #[error("macOS bloque les captures. Autorisez FaRFa project dans Réglages Système › Confidentialité et sécurité › Enregistrement de l'écran, puis relancez le launcher. En attendant, vous pouvez importer une image.")]
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    CapturePermission,
    #[error("La capture a échoué. Vous pouvez importer une image à la place.")]
    CaptureFailed,
    #[error("Cette image est illisible. Formats acceptés : JPEG, PNG et WebP.")]
    ImageUnreadable,
    #[error("Les captures ne marchent pas sur ce système. Vous pouvez importer une image à la place.")]
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    CaptureUnsupported,
    #[error("Cette capture sert à un trophée : changez d'abord la photo du trophée.")]
    ShotInTrophy,
    #[error("Le serveur a renvoyé une erreur inattendue. Réessayez plus tard.")]
    Server,
    #[error("Une erreur inattendue est survenue. Les détails sont dans les logs.")]
    Internal,
}

impl AppError {
    pub fn code(&self) -> &'static str {
        match self {
            AppError::InvalidServerUrl => "invalid_server_url",
            AppError::InsecureServerUrl => "insecure_server_url",
            AppError::ServerUnreachable => "server_unreachable",
            AppError::NotRomm => "not_romm",
            AppError::NoServer => "no_server",
            AppError::AuthInvalid => "auth_invalid",
            AppError::Forbidden => "forbidden",
            AppError::PairCodeInvalid => "pair_code_invalid",
            AppError::RateLimited => "rate_limited",
            AppError::TokenFormat => "token_format",
            AppError::TokenRejected => "token_rejected",
            AppError::TokenTooPowerful => "token_too_powerful",
            AppError::Keychain => "keychain",
            AppError::PlatformMissing => "platform_missing",
            AppError::ScopeMissing => "scope_missing",
            AppError::SaveDirInvalid => "save_dir_invalid",
            AppError::Cache => "cache",
            AppError::Download => "download",
            AppError::Integrity => "integrity",
            AppError::Disk => "disk",
            AppError::DiskFull => "disk_full",
            AppError::FolderNotRestored { .. } => "folder_not_restored",
            AppError::NotEnoughSpace { .. } => "not_enough_space",
            AppError::Extract => "extract",
            AppError::KeysMissing => "keys_missing",
            AppError::RomDamaged => "rom_damaged",
            AppError::Decrypt => "decrypt",
            AppError::NoExecutable => "no_executable",
            AppError::BuildPending => "build_pending",
            AppError::NotAvailable => "not_available",
            AppError::TestVersionTooOld => "test_version_too_old",
            AppError::Busy => "busy",
            AppError::NotInstalled => "not_installed",
            AppError::Cancelled => "cancelled",
            AppError::LaunchFailed => "launch_failed",
            AppError::AlreadyRunning => "already_running",
            AppError::DestinationExists => "destination_exists",
            AppError::MoveIntoItself => "move_into_itself",
            AppError::InstallerFailed => "installer_failed",
            AppError::ProtonUnavailable => "proton_unavailable",
            AppError::PadDriver => "pad_driver",
            AppError::PadDriverKept => "pad_driver_kept",
            AppError::PadDriverInUse => "pad_driver_in_use",
            AppError::PlutoniumMissing => "plutonium_missing",
            AppError::ModeRequired => "mode_required",
            AppError::Refused { .. } => "refused",
            AppError::CaptureBlack => "capture_black",
            AppError::CapturePermission => "capture_permission",
            AppError::CaptureFailed => "capture_failed",
            AppError::CaptureUnsupported => "capture_unsupported",
            AppError::ImageUnreadable => "image_unreadable",
            AppError::ShotInTrophy => "shot_in_trophy",
            AppError::Server => "server",
            AppError::Internal => "internal",
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("AppError", 2)?;
        st.serialize_field("code", self.code())?;
        st.serialize_field("message", &self.to_string())?;
        st.end()
    }
}

pub type AppResult<T> = Result<T, AppError>;

/// Journalise le détail technique et renvoie l'erreur « utilisateur ».
pub fn log_err<E: std::fmt::Display>(err: AppError, context: &str, detail: E) -> AppError {
    tracing::error!("{context}: {detail}");
    err
}

/// Prise d'un verrou (`Mutex`) qui ne panique jamais.
///
/// Si une commande a paniqué en tenant le verrou, Rust le marque « empoisonné » et chaque
/// `lock().unwrap()` suivant panique à son tour : plus rien ne marche jusqu'au redémarrage du
/// launcher (L7 de docs/audit-2026-11.md). Ici on reprend la valeur telle qu'elle est (un
/// jeu peut rester marqué « occupé », ce qui vaut mieux que tout bloquer) et on le journalise.
pub trait LockOrRecover<T> {
    fn lock_or_recover(&self) -> std::sync::MutexGuard<'_, T>;
}

impl<T> LockOrRecover<T> for std::sync::Mutex<T> {
    fn lock_or_recover(&self) -> std::sync::MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|poisoned| {
            tracing::error!("verrou empoisonné par une panique précédente : valeur reprise telle quelle");
            poisoned.into_inner()
        })
    }
}

#[cfg(test)]
mod lock_tests {
    use super::LockOrRecover;
    use std::sync::{Arc, Mutex};

    // Un verrou empoisonné (panique en le tenant) reste utilisable, avec sa valeur.
    #[test]
    fn poisoned_mutex_is_recovered() {
        let m = Arc::new(Mutex::new(vec![1]));
        let m2 = m.clone();
        let _ = std::thread::spawn(move || {
            let _guard = m2.lock().unwrap();
            panic!("panique volontaire du test");
        })
        .join();
        assert!(m.is_poisoned());
        m.lock_or_recover().push(2);
        assert_eq!(*m.lock_or_recover(), vec![1, 2]);
    }
}
