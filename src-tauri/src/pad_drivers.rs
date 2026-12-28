//! Pilotes des manettes pour les jeux PC (Windows) : ViGEmBus (manette Xbox virtuelle,
//! virtual_pad.rs) et HidHide (vraie manette cachée au jeu, hidhide.rs). Installés à la demande du
//! joueur, et désinstallables depuis les paramètres.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(not(all(windows, feature = "gui")), allow(dead_code))]
pub enum DriverState {
    Absent,
    /// Installé, mais actif seulement après un redémarrage de l'ordinateur.
    Restart,
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PadDrivers {
    pub vigem: DriverState,
    pub hidhide: DriverState,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Driver {
    Vigem,
    Hidhide,
}

#[cfg(all(windows, feature = "gui"))]
pub use imp::*;

#[cfg(all(windows, feature = "gui"))]
mod imp {
    use std::io::Read;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use sha2::{Digest, Sha256};
    use windows_sys::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ};
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    use super::*;
    use crate::error::{log_err, AppError, AppResult};

    struct Setup {
        url: &'static str,
        /// Empreinte publiée dans le dépôt winget de Microsoft.
        sha256: &'static str,
        /// Début de son nom dans les applications installées de Windows.
        name: &'static str,
    }

    impl Driver {
        fn setup(self) -> Setup {
            match self {
                // Dernière version (projet arrêté en 2023), sans programme de mise à jour.
                Driver::Vigem => Setup {
                    url: "https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe",
                    sha256: "89220a7865076b342892f98865f3499fb7c4cfd673159e89d352c360fd014c6a",
                    name: "ViGEm Bus Driver",
                },
                Driver::Hidhide => Setup {
                    url: "https://github.com/nefarius/HidHide/releases/download/v1.5.230.0/HidHide_1.5.230_x64.exe",
                    sha256: "f4bbbcb82e6258641b887c74bc81c4c5f66e4aa811808dfc304347687b7605f6",
                    name: "HidHide",
                },
            }
        }

        fn state(self, config_dir: &Path) -> DriverState {
            match self {
                Driver::Vigem if crate::virtual_pad::ready() => DriverState::Ready,
                Driver::Vigem => DriverState::Absent,
                Driver::Hidhide if installed(self.setup().name).is_none() => DriverState::Absent,
                Driver::Hidhide if same_boot(config_dir) || !crate::hidhide::ready() => DriverState::Restart,
                Driver::Hidhide => DriverState::Ready,
            }
        }
    }

    pub fn states(config_dir: &Path) -> PadDrivers {
        PadDrivers { vigem: Driver::Vigem.state(config_dir), hidhide: Driver::Hidhide.state(config_dir) }
    }

    /// Heure de démarrage de l'ordinateur au moment où HidHide a été installé : tant que c'est la
    /// même, Windows ne l'a pas encore mis devant les manettes déjà branchées.
    fn boot_note(config_dir: &Path) -> PathBuf {
        config_dir.join("hidhide-installe.txt")
    }

    fn same_boot(config_dir: &Path) -> bool {
        let noted = std::fs::read_to_string(boot_note(config_dir)).ok().and_then(|t| t.trim().parse::<u64>().ok());
        // Heure calculée par Windows à quelques secondes près.
        noted.is_some_and(|n| n.abs_diff(sysinfo::System::boot_time()) < 20)
    }

    /// Installe ce qui manque (Windows demande l'accord du joueur pour chaque pilote).
    pub async fn install(cache: &Path, config_dir: &Path) -> AppResult<()> {
        for driver in [Driver::Vigem, Driver::Hidhide] {
            if driver.state(config_dir) != DriverState::Absent {
                continue;
            }
            let setup = driver.setup();
            // Dossier neuf : l'installateur, lancé en administrateur, ne doit trouver aucune DLL à côté de lui.
            let dir = cache.join(format!("pilote-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).map_err(|e| log_err(AppError::Disk, "pilote de manette", e))?;
            let file = dir.join(setup.url.rsplit('/').next().unwrap_or_default());
            let done = crate::pc::net::download(&crate::pc::net::client(), setup.url, &file, &tokio_util::sync::CancellationToken::new(), |_, _| {}).await.map(drop);
            let done = match done {
                Ok(()) => tokio::task::spawn_blocking(move || run_setup(&file, setup.sha256)).await.unwrap_or(Err(AppError::Internal)),
                Err(e) => Err(e),
            };
            let _ = std::fs::remove_dir_all(&dir);
            done?;
            if driver == Driver::Hidhide {
                crate::safe_file::write_atomic(&boot_note(config_dir), sysinfo::System::boot_time().to_string()).map_err(|e| log_err(AppError::Disk, "pilote de manette", e))?;
            }
            // Le pilote répond quelques instants après la fin de l'installateur.
            let mut tries = 0;
            while driver.state(config_dir) == DriverState::Absent {
                if tries == 20 {
                    return Err(log_err(AppError::PadDriver, "pilote de manette", format!("{} : installateur terminé, pilote muet", setup.name)));
                }
                tries += 1;
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            tracing::info!("pilote de manette installé : {}", setup.name);
        }
        Ok(())
    }

    fn run_setup(setup: &Path, sha256: &str) -> AppResult<()> {
        use std::os::windows::fs::OpenOptionsExt;
        // Gardé ouvert, lecture seule pour les autres : rien ne peut remplacer le fichier entre sa
        // vérification et son lancement en administrateur.
        const FILE_SHARE_READ: u32 = 1;
        let mut file = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(setup).map_err(|e| log_err(AppError::Disk, "pilote de manette", e))?;
        let mut data = Vec::new();
        file.read_to_end(&mut data).map_err(|e| log_err(AppError::Disk, "pilote de manette", e))?;
        let actual: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        if actual != sha256 {
            return Err(log_err(AppError::Integrity, "pilote de manette", format!("empreinte {actual}")));
        }
        let args = ["/exenoui", "/qn", "/norestart"].map(String::from);
        let code = crate::pc::gog::run_installer(setup, &args, true).map_err(|e| log_err(AppError::PadDriver, "pilote de manette", e))?;
        tracing::info!("installateur de pilote terminé (code {code})");
        Ok(())
    }

    /// Retire un pilote par le programme de Windows (qui demande l'accord du joueur). Bloquant.
    pub fn remove(driver: Driver) -> AppResult<()> {
        let fail = |why: String| log_err(AppError::PadDriverKept, "pilote de manette", why);
        // Une manette cachée le resterait dans les réglages du pilote.
        crate::hidhide::release();
        let name = driver.setup().name;
        let product = installed(name).ok_or_else(|| fail(format!("{name} introuvable")))?;
        let msiexec = system_dir().ok_or_else(|| fail("dossier système introuvable".into()))?.join("msiexec.exe");
        let args = ["/x".to_string(), product, "/qn".into(), "/norestart".into()];
        let code = crate::pc::gog::run_installer(&msiexec, &args, true).map_err(|e| fail(e.to_string()))?;
        if installed(name).is_some() {
            return Err(fail(format!("{name} toujours là (code {code})")));
        }
        tracing::info!("pilote de manette désinstallé : {name} (code {code})");
        Ok(())
    }

    /// Dossier système donné par Windows, pas par une variable que le joueur ou un programme peut changer.
    fn system_dir() -> Option<PathBuf> {
        let mut buf = [0u16; 260];
        // SAFETY : tampon de la taille annoncée.
        let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        (len > 0 && len < buf.len()).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len])))
    }

    /// Code produit (`{…}`) d'un pilote de Nefarius parmi les applications installées. Cette partie
    /// du registre n'est modifiable que par un administrateur.
    fn installed(name: &str) -> Option<String> {
        const ROOT: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let text = |key: HKEY, sub: &str, value: &str| {
            let mut buf = [0u16; 256];
            let mut size = std::mem::size_of_val(&buf) as u32;
            // SAFETY : clé ouverte, chaînes terminées par un zéro, tampon de la taille annoncée.
            let status = unsafe { RegGetValueW(key, wide(sub).as_ptr(), wide(value).as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut size) };
            (status == 0).then(|| String::from_utf16_lossy(&buf).split('\0').next().unwrap_or_default().to_string()).unwrap_or_default()
        };
        let mut root: HKEY = std::ptr::null_mut();
        // SAFETY : chemin terminé par un zéro, clé refermée plus bas.
        if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, wide(ROOT).as_ptr(), 0, KEY_READ, &mut root) } != 0 {
            return None;
        }
        let found = (0..).map_while(|i| {
            let mut buf = [0u16; 256];
            let mut len = buf.len() as u32;
            // SAFETY : clé ouverte, tampon de la taille annoncée ; 0 tant qu'il reste une clé.
            let status = unsafe { RegEnumKeyExW(root, i, buf.as_mut_ptr(), &mut len, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
            (status == 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
        });
        let product = found
            .filter(|k| k.starts_with('{') && uuid::Uuid::parse_str(k).is_ok())
            .find(|k| text(root, k, "DisplayName").starts_with(name) && text(root, k, "Publisher").starts_with("Nefarius"));
        // SAFETY : clé ouverte ci-dessus.
        unsafe { RegCloseKey(root) };
        product
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Pilotes de ce PC (cargo test -- --ignored pad_drivers_here --nocapture).
        #[test]
        #[ignore]
        fn pad_drivers_here() {
            let dir = std::env::temp_dir();
            println!("{:?}, ViGEmBus {:?}, HidHide {:?}", states(&dir), installed("ViGEm Bus Driver"), installed("HidHide"));
            assert_eq!(installed("Pilote imaginaire"), None);
        }

        #[test]
        fn system_dir_holds_msiexec() {
            assert!(system_dir().unwrap().join("msiexec.exe").is_file());
        }

        #[test]
        fn restart_needed_until_next_boot() {
            let dir = std::env::temp_dir().join(format!("farfa-boot-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            assert!(!same_boot(&dir));
            std::fs::write(boot_note(&dir), sysinfo::System::boot_time().to_string()).unwrap();
            assert!(same_boot(&dir));
            std::fs::write(boot_note(&dir), (sysinfo::System::boot_time() - 3600).to_string()).unwrap();
            assert!(!same_boot(&dir));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
