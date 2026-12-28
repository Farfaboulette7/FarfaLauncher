//! Vraie manette cachée au jeu PC pendant la partie (Windows), avec le pilote HidHide.
//!
//! La manette Xbox virtuelle (virtual_pad.rs) s'ajoute à la vraie. Un jeu qui lit aussi la vraie
//! reçoit chaque appui en double, ou des appuis au hasard (Blasphemous avec une Switch Pro en USB).
//!
//! HidHide garde une liste de périphériques cachés, une liste de programmes qui les voient quand
//! même, et un interrupteur général. Ces listes survivent au launcher et servent aussi à d'autres
//! programmes : on n'y ajoute que le nécessaire, et on retire seulement ce qu'on a ajouté. Ce qui
//! est ajouté est d'abord noté dans `manettes-cachees.json` ; après un plantage, [`init`] le retire.
//!
//! La manette doit être cachée avant que le jeu l'ouvre, et sans qu'un autre programme la lise en
//! Raw Input : sinon Windows continue de la donner à tous. D'où l'arrêt de la mesure de fréquence.

use std::fs::File;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, VOLUME_NAME_NT};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::error::LockOrRecover;

/// Numéros des commandes du pilote : lecture ; l'écriture est le numéro suivant.
const APPS: u32 = 2048;
const DEVICES: u32 = 2050;
const ACTIVE: u32 = 2052;
const INVERSE: u32 = 2054;

/// Ce que le launcher a changé, à remettre après la partie.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Hidden {
    devices: Vec<String>,
    apps: Vec<String>,
    /// L'interrupteur général était coupé.
    switched_on: bool,
}

static RECORD: OnceLock<PathBuf> = OnceLock::new();
static HIDDEN: Mutex<Option<Hidden>> = Mutex::new(None);

struct Control(File);

impl Control {
    /// Le pilote n'accepte qu'un programme à la fois : quelques essais s'il est occupé.
    fn open() -> io::Result<Self> {
        let mut tries = 0;
        loop {
            match std::fs::OpenOptions::new().read(true).share_mode(0).open(r"\\.\HidHide") {
                Ok(f) => return Ok(Self(f)),
                Err(e) if tries == 10 || e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) => return Err(e),
                Err(_) => tries += 1,
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn call(&self, command: u32, input: &[u8], output: &mut [u8]) -> io::Result<usize> {
        // CTL_CODE(32769, command, METHOD_BUFFERED, FILE_READ_DATA)
        let code = (32769 << 16) | (1 << 14) | (command << 2);
        let mut done = 0u32;
        // SAFETY : tampons et tailles valides pendant l'appel, qui est synchrone.
        let ok = unsafe {
            DeviceIoControl(self.0.as_raw_handle(), code, input.as_ptr().cast(), input.len() as u32, output.as_mut_ptr().cast(), output.len() as u32, &mut done, std::ptr::null_mut())
        };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(done as usize) }
    }

    fn flag(&self, command: u32) -> io::Result<bool> {
        let mut out = [0u8];
        self.call(command, &[], &mut out)?;
        Ok(out[0] != 0)
    }

    fn set_flag(&self, command: u32, on: bool) -> io::Result<()> {
        self.call(command + 1, &[on as u8], &mut []).map(drop)
    }

    fn list(&self, command: u32) -> io::Result<Vec<String>> {
        // Sans tampon, le pilote répond la taille qu'il faut.
        let mut out = vec![0u8; self.call(command, &[], &mut [])?];
        let len = self.call(command, &[], &mut out)?;
        Ok(from_multi_sz(&out[..len.min(out.len())]))
    }

    fn set_list(&self, command: u32, list: &[String]) -> io::Result<()> {
        self.call(command + 1, &to_multi_sz(list), &mut []).map(drop)
    }

    /// Ceux de `wanted` qui ne sont pas dans la liste.
    fn missing(&self, command: u32, wanted: &[String]) -> io::Result<Vec<String>> {
        let list = self.list(command)?;
        Ok(wanted.iter().filter(|w| !has(&list, w)).cloned().collect())
    }

    fn add(&self, command: u32, new: &[String]) -> io::Result<()> {
        if new.is_empty() {
            return Ok(());
        }
        self.set_list(command, &[self.list(command)?, new.to_vec()].concat())
    }

    fn remove(&self, command: u32, ours: &[String]) -> io::Result<()> {
        let list = self.list(command)?;
        let kept: Vec<String> = list.iter().filter(|d| !has(ours, d)).cloned().collect();
        if kept.len() == list.len() { Ok(()) } else { self.set_list(command, &kept) }
    }
}

fn has(list: &[String], item: &str) -> bool {
    list.iter().any(|l| l.eq_ignore_ascii_case(item))
}

/// Textes UTF-16 terminés chacun par un zéro, puis un zéro de fin.
fn to_multi_sz(list: &[String]) -> Vec<u8> {
    let units = list.iter().flat_map(|s| s.encode_utf16().chain([0])).chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

fn from_multi_sz(bytes: &[u8]) -> Vec<String> {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    units.split(|&u| u == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

/// `\\?\HID#VID_057E&PID_2009&MI_00#7&39…#{4d1e…}` (chemin donné par SDL) →
/// `HID\VID_057E&PID_2009&MI_00\7&39…` (nom du périphérique attendu par HidHide).
fn device_of(path: &str) -> Option<String> {
    let path = path.to_ascii_uppercase();
    let (device, _) = path.strip_prefix(r"\\?\")?.rsplit_once("#{")?;
    let device = device.replace('#', r"\");
    device.starts_with(r"HID\").then_some(device)
}

/// Chemin d'un programme comme le voit un pilote : `\Device\HarddiskVolume3\…`.
fn nt_path(exe: &Path) -> io::Result<String> {
    let file = File::open(exe)?;
    let mut buf = vec![0u16; 1024];
    // SAFETY : fichier ouvert, tampon de la taille annoncée.
    let len = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, VOLUME_NAME_NT) } as usize;
    if len == 0 || len >= buf.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(String::from_utf16_lossy(&buf[..len]))
}

/// Au démarrage : rend les manettes restées cachées si le launcher s'est arrêté en pleine partie.
pub fn init(config_dir: &Path) {
    let record = RECORD.get_or_init(|| config_dir.join("manettes-cachees.json"));
    let Ok(text) = std::fs::read(record) else { return };
    match serde_json::from_slice(&text) {
        Ok(left) => {
            *HIDDEN.lock_or_recover() = Some(left);
            release();
        }
        Err(e) => {
            tracing::error!("manettes cachées : note illisible ({e})");
            crate::safe_file::set_aside(record, "illisible");
        }
    }
}

/// Le pilote répond-il ? (Pas avant le redémarrage qui suit son installation.)
pub fn ready() -> bool {
    Control::open().is_ok()
}

/// Cache ces manettes (chemins de `PadInfo::path`) aux autres programmes. Sans HidHide, ne fait rien.
pub fn hide(paths: &[String]) {
    let devices: Vec<String> = paths.iter().filter_map(|p| device_of(p)).collect();
    let mut hidden = HIDDEN.lock_or_recover();
    if devices.iter().all(|d| hidden.as_ref().is_some_and(|h| has(&h.devices, d))) {
        return;
    }
    let Some(record) = RECORD.get() else { return };
    let control = match Control::open() {
        Ok(c) => c,
        Err(e) => return tracing::info!("vraie manette non cachée, HidHide absent ou occupé ({e})"),
    };
    crate::pad_rate::pause();
    match hide_with(&control, record, &devices, &mut hidden) {
        Ok(()) => tracing::info!("manette cachée aux autres programmes : {}", devices.join(", ")),
        Err(e) => tracing::warn!("vraie manette non cachée : {e}"),
    }
}

fn hide_with(control: &Control, record: &Path, devices: &[String], hidden: &mut Option<Hidden>) -> io::Result<()> {
    if control.flag(INVERSE)? {
        // Réglage inversé par le joueur : la liste des programmes devient celle des exclus.
        return Err(io::Error::other("HidHide est en mode inversé"));
    }
    // Le launcher doit continuer de lire la manette ; Steam aussi, pour ne pas la perdre.
    let mut apps = vec![nt_path(&std::env::current_exe()?)?];
    apps.extend(crate::steam::steam_root().and_then(|s| nt_path(&s.join("steam.exe")).ok()));
    let (new_apps, new_devices) = (control.missing(APPS, &apps)?, control.missing(DEVICES, devices)?);
    let mut next = hidden.clone().unwrap_or_default();
    next.apps.extend(new_apps.iter().cloned());
    next.devices.extend(new_devices.iter().cloned());
    let switch = !control.flag(ACTIVE)?;
    next.switched_on |= switch;
    // Noté avant d'agir : un plantage ensuite se répare au prochain démarrage.
    crate::safe_file::write_atomic(record, serde_json::to_vec(&next)?)?;
    *hidden = Some(next);
    control.add(APPS, &new_apps)?;
    control.add(DEVICES, &new_devices)?;
    if switch {
        control.set_flag(ACTIVE, true)?;
    }
    Ok(())
}

/// Rend les manettes cachées par [`hide`]. En cas d'échec, la note reste pour le prochain essai.
pub fn release() {
    let mut hidden = HIDDEN.lock_or_recover();
    crate::pad_rate::resume();
    let (Some(h), Some(record)) = (hidden.as_ref(), RECORD.get()) else { return };
    let done = match Control::open() {
        // Pilote désinstallé : plus rien n'est caché.
        Err(e) if e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) => Ok(()),
        Err(e) => Err(e),
        Ok(control) => release_with(&control, h),
    };
    match done {
        Ok(()) => {
            tracing::info!("manette rendue : {}", h.devices.join(", "));
            let _ = std::fs::remove_file(record);
            *hidden = None;
        }
        Err(e) => tracing::error!("manette encore cachée, nouvel essai au prochain démarrage : {e}"),
    }
}

fn release_with(control: &Control, h: &Hidden) -> io::Result<()> {
    control.remove(DEVICES, &h.devices)?;
    control.remove(APPS, &h.apps)?;
    if h.switched_on {
        control.set_flag(ACTIVE, false)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_names() {
        assert_eq!(device_of(r"\\?\HID#VID_057E&PID_2009&MI_00#7&3915388c&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}").as_deref(), Some(r"HID\VID_057E&PID_2009&MI_00\7&3915388C&0&0000"));
        // Bluetooth : des accolades aussi au milieu.
        assert_eq!(device_of(r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#9&1a&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}").as_deref(), Some(r"HID\{00001124-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&0CE6\9&1A&0&0000"));
        assert_eq!(device_of("XInput#0"), None);
        assert_eq!(device_of(""), None);
    }

    #[test]
    fn lists() {
        let l = vec![r"HID\A".to_string(), "é".to_string()];
        assert_eq!(from_multi_sz(&to_multi_sz(&l)), l);
        assert_eq!(to_multi_sz(&[]), [0, 0]);
        assert!(from_multi_sz(&[0, 0]).is_empty());
    }

    /// Avec le vrai pilote et une manette imaginaire : ajoutée, puis tout remis à l'identique, même
    /// après un plantage (cargo test -- --ignored hidhide_leaves_no_trace --nocapture).
    #[test]
    #[ignore]
    fn hidhide_leaves_no_trace() {
        let dir = std::env::temp_dir().join(format!("farfa-hidhide-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = || {
            let c = Control::open().unwrap();
            (c.list(DEVICES).unwrap(), c.flag(ACTIVE).unwrap(), c.list(APPS).unwrap())
        };
        let before = state();
        init(&dir);
        let pad = r"\\?\HID#VID_FFFF&PID_FFFF#1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}".to_string();
        for crash in [false, true] {
            hide(&[pad.clone()]);
            let during = state();
            println!("programmes autorisés : {:?}", during.2);
            assert!(during.1 && has(&during.0, r"HID\VID_FFFF&PID_FFFF\1&0&0000"), "{during:?}");
            assert!(dir.join("manettes-cachees.json").exists());
            if crash {
                *HIDDEN.lock_or_recover() = None;
                init(&dir);
            } else {
                release();
            }
            assert_eq!(state(), before);
            assert!(!dir.join("manettes-cachees.json").exists());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
