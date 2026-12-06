//! Pseudo du joueur dans les émulateurs Switch (Eden, Citron, Eglantine, Lichii…) : son compte
//! RomM devient le nom du profil de la console et son pseudo dans les salons multijoueur.
//!
//! Sans cela, tous les joueurs ont le même profil (posé par `ssbu-profils.zip`) et souvent le
//! même pseudo de salon : un salon refuse un second joueur au pseudo déjà présent
//! (`IdNameCollision` d'Eden).
//!
//! L'UUID du profil ne change jamais : les sauvegardes sont rangées sous lui
//! (`nand/user/save/0000000000000000/<UUID>/…`, voir [`crate::switch_saves`]).
//! Activé, comme ce module-là, par `{profil}` dans la règle `sauvegardes:` : aucune clé nouvelle.

use std::path::Path;

/// Profils de la console, dans la NAND de l'émulateur : 0x10 octets d'en-tête, puis 8 profils
/// de 0xC8 octets (UUID, UUID, date, nom sur 0x20 octets UTF-8, données).
pub(crate) const PROFILES: &str = "system/save/8000000000000010/su/avators/profiles.dat";
const HEADER: usize = 0x10;
const ENTRY: usize = 0xC8;
const NAME_AT: usize = 0x28;
const NAME_LEN: usize = 0x20;
const FILE_LEN: usize = HEADER + 8 * ENTRY;
/// Nom d'un profil sur la console : 10 caractères au plus.
const PROFILE_CHARS: usize = 10;

/// Nom du profil : les 10 premiers caractères du pseudo (et 32 octets au plus).
pub fn profile_name(account: &str) -> String {
    let mut name = String::new();
    for c in account.trim().chars().take(PROFILE_CHARS) {
        if name.len() + c.len_utf8() > NAME_LEN {
            break;
        }
        name.push(c);
    }
    name.trim_end().to_string()
}

/// Pseudo de salon accepté par Eden : 4 à 20 caractères parmi `a-z A-Z 0-9 . _ -` et l'espace.
/// Accents retirés, autres caractères enlevés, complété par `_` s'il est trop court.
pub fn room_nickname(account: &str) -> Option<String> {
    let fold = |c: char| match c {
        'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => 'a',
        'À' | 'Á' | 'Â' | 'Ä' | 'Ã' | 'Å' => 'A',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'É' | 'È' | 'Ê' | 'Ë' => 'E',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
        'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' => 'O',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'Ú' | 'Ù' | 'Û' | 'Ü' => 'U',
        'ç' => 'c',
        'Ç' => 'C',
        'ñ' => 'n',
        'Ñ' => 'N',
        c => c,
    };
    let kept: String = account.trim().chars().map(fold).filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ')).take(20).collect();
    let kept = kept.trim().to_string();
    if kept.is_empty() {
        return None;
    }
    Some(format!("{kept:_<4}"))
}

/// Donne ce nom à chaque profil présent (UUID non nul). `true` si le fichier a changé.
fn rename_profiles(data: &mut [u8], name: &str) -> bool {
    if data.len() != FILE_LEN {
        return false;
    }
    let mut field = [0u8; NAME_LEN];
    field[..name.len()].copy_from_slice(name.as_bytes());
    let mut changed = false;
    for i in 0..8 {
        let at = HEADER + i * ENTRY;
        if data[at..at + 0x10].iter().all(|&b| b == 0) {
            continue;
        }
        let slot = &mut data[at + NAME_AT..at + NAME_AT + NAME_LEN];
        if slot != field {
            slot.copy_from_slice(&field);
            changed = true;
        }
    }
    changed
}

/// UUID du premier profil, écrit comme le dossier de ses sauvegardes : les 16 octets à
/// l'envers, en hexadécimal majuscule (`dd3de167…38e5` → `E538…3DDD`).
pub(crate) fn first_uuid(data: &[u8]) -> Option<String> {
    let uuid = data.get(HEADER..HEADER + 0x10).filter(|_| data.len() == FILE_LEN)?;
    (!uuid.iter().all(|&b| b == 0)).then(|| uuid.iter().rev().map(|b| format!("{b:02X}")).collect())
}

/// `profiles.dat` d'un seul profil, comme celui qu'Eden écrit à son premier lancement (même
/// UUID deux fois, date nulle). Le nom sera celui du compte avant la partie (`apply`).
pub(crate) fn new_profiles(uuid: [u8; 16]) -> Vec<u8> {
    let mut data = vec![0u8; FILE_LEN];
    data[HEADER..HEADER + 0x10].copy_from_slice(&uuid);
    data[HEADER + 0x10..HEADER + 0x20].copy_from_slice(&uuid);
    data[HEADER + NAME_AT..HEADER + NAME_AT + 6].copy_from_slice(b"Joueur");
    data
}

/// Avant la partie : profil et pseudo de salon au nom du compte. `nand` : dossier NAND de
/// l'émulateur (`…/user/nand`) ; ses réglages sont dans `…/user/config/qt-config.ini`.
/// Fichiers encore absents (émulateur jamais lancé) : rien, ce sera fait la fois suivante.
pub fn apply(nand: &Path, account: &str) {
    let name = profile_name(account);
    if !name.is_empty() {
        let path = nand.join(crate::install::rel_to_path(PROFILES));
        if let Ok(mut data) = std::fs::read(&path) {
            if rename_profiles(&mut data, &name) {
                match crate::safe_file::write_atomic(&path, &data) {
                    Ok(()) => tracing::info!("profil Switch renommé « {name} »"),
                    Err(e) => tracing::warn!("profil Switch non renommé: {e}"),
                }
            }
        }
    }
    let Some(nickname) = room_nickname(account) else { return };
    let Some(ini) = nand.parent().map(|u| u.join("config").join("qt-config.ini")) else { return };
    let Ok(old) = std::fs::read_to_string(&ini) else { return };
    let new = crate::language::set_ini(&old, "UI.Multiplayer\\nickname\\default", "false");
    let new = crate::language::set_ini(&new, "UI.Multiplayer\\nickname", &nickname);
    if new != old {
        match crate::safe_file::write_atomic(&ini, new) {
            Ok(()) => tracing::info!("pseudo des salons : « {nickname} »"),
            Err(e) => tracing::warn!("pseudo des salons non écrit: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_name_keeps_ten_characters() {
        assert_eq!(profile_name("Farfaboulette"), "Farfaboule");
        assert_eq!(profile_name("  Paul "), "Paul");
        assert_eq!(profile_name("Élodie"), "Élodie");
        // 10 caractères de 4 octets dépasseraient les 32 octets du champ.
        assert_eq!(profile_name(&"😀".repeat(12)).len(), 32);
    }

    #[test]
    fn room_nickname_follows_eden_rules() {
        assert_eq!(room_nickname("Farfaboulette").as_deref(), Some("Farfaboulette"));
        assert_eq!(room_nickname("Élo").as_deref(), Some("Elo_"));
        assert_eq!(room_nickname("a@b!c#d").as_deref(), Some("abcd"));
        assert_eq!(room_nickname("UnPseudoBeaucoupTropLongPourEden").map(|n| n.len()), Some(20));
        assert_eq!(room_nickname("@@@"), None);
    }

    #[test]
    fn renames_present_profiles_only_and_keeps_uuid() {
        let mut data = vec![0u8; FILE_LEN];
        let uuid = [0x3a, 0x5f, 0x29, 0x5f, 0xd0, 0x44, 0xe2, 0x78, 0x8b, 0x28, 0x68, 0xaf, 0xce, 0xdd, 0x50, 0xe9];
        data[HEADER..HEADER + 16].copy_from_slice(&uuid);
        data[HEADER + NAME_AT..HEADER + NAME_AT + 9].copy_from_slice(b"Farfaboul");
        let before = data.clone();
        assert!(rename_profiles(&mut data, "Paul"));
        assert_eq!(&data[HEADER + NAME_AT..HEADER + NAME_AT + 5], b"Paul\0");
        assert_eq!(&data[HEADER..HEADER + 16], &uuid);
        // Seul le nom a changé ; le 2e emplacement (vide) n'est pas touché.
        let diff: Vec<usize> = (0..FILE_LEN).filter(|&i| data[i] != before[i]).collect();
        assert!(diff.iter().all(|&i| (HEADER + NAME_AT..HEADER + NAME_AT + NAME_LEN).contains(&i)));
        assert!(!rename_profiles(&mut data, "Paul"));
        assert!(!rename_profiles(&mut vec![0u8; 12], "Paul"));
    }

    #[test]
    fn first_uuid_is_the_save_folder_name() {
        let mut data = vec![0u8; FILE_LEN];
        assert_eq!(first_uuid(&data), None);
        // Octets vus dans le profiles.dat de Citron sur le Deck, et le dossier de ses sauvegardes.
        data[HEADER..HEADER + 16].copy_from_slice(&[0xdd, 0x3d, 0xe1, 0x67, 0x48, 0x46, 0x61, 0xe0, 0x73, 0xc0, 0x17, 0xed, 0x1d, 0x19, 0x38, 0xe5]);
        assert_eq!(first_uuid(&data).as_deref(), Some("E538191DED17C073E061464867E13DDD"));
        assert_eq!(first_uuid(&data[..100]), None);
        // Profil créé par le launcher : relu comme ceux des émulateurs.
        let made = new_profiles([0x11; 16]);
        assert_eq!(first_uuid(&made).as_deref(), Some("11".repeat(16).as_str()));
        assert_eq!(made[HEADER + 0x10..HEADER + 0x20], [0x11; 16]);
    }

    #[test]
    fn apply_writes_profile_and_room_nickname() {
        let dir = std::env::temp_dir().join(format!("farfa-profil-{}", uuid::Uuid::new_v4()));
        let nand = dir.join("user/nand");
        let dat = nand.join(PROFILES);
        std::fs::create_dir_all(dat.parent().unwrap()).unwrap();
        let mut data = vec![0u8; FILE_LEN];
        data[HEADER] = 1;
        std::fs::write(&dat, &data).unwrap();
        std::fs::create_dir_all(dir.join("user/config")).unwrap();
        std::fs::write(dir.join("user/config/qt-config.ini"), "[UI]\nMultiplayer\\nickname\\default=true\nMultiplayer\\nickname=Farfaboul\n").unwrap();
        apply(&nand, "Farfaboulette");
        let data = std::fs::read(&dat).unwrap();
        assert_eq!(&data[HEADER + NAME_AT..HEADER + NAME_AT + 11], b"Farfaboule\0");
        let ini = std::fs::read_to_string(dir.join("user/config/qt-config.ini")).unwrap();
        assert!(ini.contains("Multiplayer\\nickname=Farfaboulette") && ini.contains("Multiplayer\\nickname\\default=false"), "{ini}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
