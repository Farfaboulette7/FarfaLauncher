//! Captures d'écran : photo de la fenêtre active, à quel jeu elle appartient, enregistrement.
//!
//! Le rangement et l'envoi à RomM sont dans `shots.rs`, partagé avec le Steam Deck.

use std::path::Path;

use image::RgbImage;
use tauri::{AppHandle, Emitter, Manager};
use time::OffsetDateTime;

use crate::error::{AppError, AppResult, LockOrRecover};
use crate::pictures::write_jpeg;
use crate::shots;
use crate::state::AppState;

/// Évènement envoyé à l'interface après chaque essai de capture (`Taken`).
pub const EVENT: &str = "capture";
/// Photo d'une fenêtre, encore en mémoire et telle que le système l'a donnée : la convertir
/// prend du temps, et le menu en jeu doit s'ouvrir tout de suite.
pub struct Shot {
    /// 4 octets par point.
    data: Vec<u8>,
    width: u32,
    height: u32,
    /// Octets par ligne.
    stride: u32,
    /// Place du rouge, du vert et du bleu dans un point.
    order: [usize; 3],
    /// Processus de la fenêtre, s'il est connu.
    pid: Option<u32>,
}

impl Shot {
    /// Image en couleurs. `None` : données incomplètes.
    fn image(&self) -> Option<RgbImage> {
        let (w, h, stride) = (self.width as usize, self.height as usize, self.stride as usize);
        if w == 0 || h == 0 || stride < w * 4 || self.data.len() < stride * h {
            return None;
        }
        let mut out = Vec::with_capacity(w * h * 3);
        for row in self.data.chunks_exact(stride).take(h) {
            for px in row[..w * 4].chunks_exact(4) {
                out.extend(self.order.map(|i| px[i]));
            }
        }
        RgbImage::from_raw(self.width, self.height, out)
    }
}

/// Résultat d'une capture, pour l'interface.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    /// Jeu reconnu ; `None` : le joueur choisira.
    pub rom_id: Option<i64>,
    pub error: Option<AppError>,
}

/// Photographie la fenêtre active. `ask` : demander au joueur l'autorisation qui manque (Mac).
pub fn active_window(ask: bool) -> AppResult<Shot> {
    let started = std::time::Instant::now();
    let shot = system::active_window(ask)?;
    tracing::info!("capture de {}x{} en {} ms", shot.width, shot.height, started.elapsed().as_millis());
    Ok(shot)
}

/// Image entièrement noire : certains jeux en plein écran exclusif ne se laissent pas photographier.
fn is_black(image: &RgbImage) -> bool {
    image.as_raw().iter().step_by(997).all(|&v| v < 8)
}

/// Jeu en cours à qui appartient la fenêtre photographiée.
fn game_of(state: &AppState, shot: &Shot) -> Option<i64> {
    let pid = shot.pid?;
    state.playing.lock_or_recover().iter().find(|(_, p)| p.control.owns(pid)).map(|(id, _)| *id)
}

/// Range la photo sur son jeu, ou dans les captures à classer.
fn save(config_dir: &Path, rom_id: Option<i64>, image: RgbImage) -> AppResult<String> {
    if is_black(&image) {
        return Err(AppError::CaptureBlack);
    }
    write_jpeg(config_dir, &rom_id.map_or(shots::UNSORTED.into(), |id| id.to_string()), &shots::new_name(OffsetDateTime::now_utc()), image)
}

/// Enregistre une photo et prévient l'interface (son, message). Bloquant.
pub fn keep(app: &AppHandle, shot: Shot) -> AppResult<()> {
    let state = app.state::<AppState>();
    let rom_id = game_of(&state, &shot);
    let result = shot.image().ok_or(AppError::CaptureFailed).and_then(|image| save(&state.config_dir, rom_id, image));
    if result.is_ok() {
        tracing::info!("capture enregistrée (jeu : {rom_id:?})");
        if rom_id.is_some() {
            crate::commands::shots::send_later(app);
        }
    }
    let error = result.err();
    let _ = app.emit(EVENT, Taken { rom_id, error: error.clone() });
    error.map_or(Ok(()), Err)
}

/// Raccourci de capture : photographie et enregistre, sans bloquer le fil des raccourcis.
pub fn take(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || match active_window(true) {
        Ok(shot) => {
            let _ = keep(&app, shot);
        }
        Err(e) => {
            let _ = app.emit(EVENT, Taken { rom_id: None, error: Some(e) });
        }
    });
}

#[cfg(target_os = "linux")]
mod system {
    //! KDE : KWin donne directement l'image de la fenêtre active, sous X11 (jeux Proton) comme
    //! sous Wayland. S'il refuse, on passe par Spectacle, l'outil de capture de KDE.

    use std::collections::HashMap;
    use std::io::Read;
    use std::time::Duration;

    use zbus::zvariant::{Fd, OwnedValue, Value};

    use super::Shot;
    use crate::error::{log_err, AppError, AppResult};

    pub fn active_window(_ask: bool) -> AppResult<Shot> {
        kwin().or_else(|e| {
            tracing::warn!("capture par KWin impossible ({e}) : essai avec Spectacle");
            spectacle()
        })
    }

    fn kwin() -> Result<Shot, Box<dyn std::error::Error>> {
        let bus = zbus::blocking::Connection::session()?;
        let (mut reader, writer) = std::io::pipe()?;
        // Lu pendant que KWin écrit : l'image est bien plus grande que le tube.
        let pixels = std::thread::spawn(move || {
            let mut data = Vec::new();
            reader.read_to_end(&mut data).map(|_| data)
        });
        // Écran agrandi (125 %, 200 %…) : les vrais points, pas l'image réduite.
        let options: HashMap<&str, Value> = HashMap::from([("native-resolution", true.into())]);
        let reply = bus.call_method(
            Some("org.kde.KWin"),
            "/org/kde/KWin/ScreenShot2",
            Some("org.kde.KWin.ScreenShot2"),
            "CaptureActiveWindow",
            &(options, Fd::from(&writer)),
        );
        // Fermé de notre côté, même en cas de refus : sinon la lecture n'en finirait pas.
        drop(writer);
        let meta: HashMap<String, OwnedValue> = reply?.body().deserialize()?;
        let data = pixels.join().map_err(|_| "lecture interrompue")??;
        let number = |key: &str| -> Result<u32, String> { meta.get(key).and_then(|v| u32::try_from(v).ok()).ok_or_else(|| format!("{key} absent")) };
        // `QImage::Format` 4 à 6 : bleu, vert, rouge ; 16 à 18 : rouge, vert, bleu.
        let order = match number("format")? {
            4..=6 => [2, 1, 0],
            16..=18 => [0, 1, 2],
            f => return Err(format!("format d'image inconnu : {f}").into()),
        };
        let pid = meta.get("windowId").and_then(|v| <&str>::try_from(v).ok()).and_then(|id| window_pid(&bus, id));
        Ok(Shot { data, width: number("width")?, height: number("height")?, stride: number("stride")?, order, pid })
    }

    /// Processus d'une fenêtre, demandé à KWin.
    fn window_pid(bus: &zbus::blocking::Connection, id: &str) -> Option<u32> {
        let reply = bus.call_method(Some("org.kde.KWin"), "/KWin", Some("org.kde.KWin"), "getWindowInfo", &(id,)).ok()?;
        let info: HashMap<String, OwnedValue> = reply.body().deserialize().ok()?;
        i32::try_from(info.get("pid")?).ok()?.try_into().ok()
    }

    fn spectacle() -> AppResult<Shot> {
        // Dossier de la session, fermé aux autres comptes du PC (`/tmp` ne l'est pas).
        let dir = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, Into::into);
        let file = dir.join(format!("farfa-{}.png", uuid::Uuid::new_v4()));
        let mut cmd = std::process::Command::new("spectacle");
        cmd.args(["-b", "-n", "-a", "-o"]).arg(&file);
        crate::external::use_system_env(&mut cmd);
        cmd.status().map_err(|e| log_err(AppError::CaptureUnsupported, "Spectacle", e))?;
        // Spectacle peut rendre la main un peu avant d'avoir fini d'écrire.
        let mut image = image::open(&file);
        for _ in 0..40 {
            if image.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            image = image::open(&file);
        }
        let _ = std::fs::remove_file(&file);
        let image = image.map_err(|e| log_err(AppError::CaptureFailed, "image de Spectacle", e))?;
        let image = image.into_rgba8();
        let (width, height) = image.dimensions();
        Ok(Shot { data: image.into_raw(), width, height, stride: width * 4, order: [0, 1, 2], pid: None })
    }
}

#[cfg(windows)]
mod system {
    //! Windows Graphics Capture : l'image de la seule fenêtre active, telle que la carte
    //! graphique la compose. Rien d'autre du bureau n'y entre, même posé par-dessus.

    use std::time::{Duration, Instant};

    use windows::core::{factory, Interface};
    use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
    use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
    use windows::Graphics::DirectX::DirectXPixelFormat;
    use windows::Win32::Foundation::{HMODULE, HWND};
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;
    use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
    use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    use super::Shot;
    use crate::error::{log_err, AppError, AppResult};

    /// Attente maximale de la première image.
    const WAIT: Duration = Duration::from_millis(800);

    pub fn active_window(_ask: bool) -> AppResult<Shot> {
        // SAFETY : appel sans argument ; une fenêtre fermée entre-temps donne une erreur plus loin.
        let window = unsafe { GetForegroundWindow() };
        if window.is_null() {
            return Err(AppError::CaptureFailed);
        }
        let mut pid = 0;
        // SAFETY : `pid` vit pendant l'appel.
        unsafe { GetWindowThreadProcessId(window, &mut pid) };
        let mut shot = grab(HWND(window as _)).map_err(|e| log_err(AppError::CaptureFailed, "capture de la fenêtre", e))?;
        shot.pid = (pid != 0).then_some(pid);
        Ok(shot)
    }

    fn grab(window: HWND) -> windows::core::Result<Shot> {
        // SAFETY : objets COM comptés par référence ; la texture n'est lue qu'entre Map et Unmap,
        // dans les limites données par sa description.
        unsafe {
            let (mut device, mut context) = (None::<ID3D11Device>, None::<ID3D11DeviceContext>);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            let failed = || windows::core::Error::from(windows::Win32::Foundation::E_FAIL);
            let (device, context) = (device.ok_or_else(failed)?, context.ok_or_else(failed)?);
            let direct3d: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()?;
            let item: GraphicsCaptureItem = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(window)?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&direct3d, DirectXPixelFormat::B8G8R8A8UIntNormalized, 1, item.Size()?)?;
            let session = pool.CreateCaptureSession(&item)?;
            // Sans curseur, ni bordure jaune (Windows 11 ; Windows 10 la montre un instant).
            let _ = session.SetIsCursorCaptureEnabled(false);
            let _ = session.SetIsBorderRequired(false);
            session.StartCapture()?;
            let started = Instant::now();
            let frame = loop {
                match pool.TryGetNextFrame() {
                    Ok(frame) => break frame,
                    Err(e) if started.elapsed() > WAIT => return Err(e),
                    Err(_) => std::thread::sleep(Duration::from_millis(2)),
                }
            };
            let texture: ID3D11Texture2D = frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            // Copie lisible par le processeur.
            (desc.Usage, desc.BindFlags, desc.MiscFlags, desc.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, 0, D3D11_CPU_ACCESS_READ.0 as u32);
            let mut copy = None;
            device.CreateTexture2D(&desc, None, Some(&mut copy))?;
            let copy = copy.ok_or_else(failed)?;
            context.CopyResource(&copy, &texture);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let data = std::slice::from_raw_parts(map.pData as *const u8, map.RowPitch as usize * desc.Height as usize).to_vec();
            context.Unmap(&copy, 0);
            let _ = (session.Close(), pool.Close());
            Ok(Shot { data, width: desc.Width, height: desc.Height, stride: map.RowPitch, order: [2, 1, 0], pid: None })
        }
    }

    // Photo d'une vraie fenêtre : à lancer à la main, dans une session ouverte.
    #[cfg(test)]
    #[test]
    #[ignore = "demande un bureau Windows ouvert"]
    fn grabs_the_active_window() {
        let shot = active_window(true).unwrap();
        let image = shot.image().unwrap();
        println!("{}x{} pid {:?}", shot.width, shot.height, shot.pid);
        image.save(std::env::temp_dir().join("farfa-essai.jpg")).unwrap();
    }
}

#[cfg(target_os = "macos")]
mod system {
    //! `screencapture`, l'outil de macOS, sur la seule fenêtre active. macOS demande au joueur
    //! son autorisation, et la redemande parfois après une mise à jour du launcher.

    use super::Shot;
    use crate::error::{log_err, AppError, AppResult};

    pub fn active_window(ask: bool) -> AppResult<Shot> {
        if !crate::mac::capture_allowed(ask) {
            return Err(AppError::CapturePermission);
        }
        let (window, pid) = crate::mac::front_window().ok_or(AppError::CaptureFailed)?;
        let file = std::env::temp_dir().join(format!("farfa-{}.png", uuid::Uuid::new_v4()));
        // -x : sans son ; -o : sans l'ombre ; -l : cette fenêtre.
        let run = std::process::Command::new("/usr/sbin/screencapture").args(["-x", "-o", &format!("-l{window}")]).arg(&file).status();
        let image = image::open(&file);
        let _ = std::fs::remove_file(&file);
        run.map_err(|e| log_err(AppError::CaptureFailed, "screencapture", e))?;
        let image = image.map_err(|e| log_err(AppError::CaptureFailed, "image de screencapture", e))?.into_rgba8();
        let (width, height) = image.dimensions();
        Ok(Shot { data: image.into_raw(), width, height, stride: width * 4, order: [0, 1, 2], pid: Some(pid) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp() -> PathBuf {
        std::env::temp_dir().join(format!("farfa-captures-{}", uuid::Uuid::new_v4()))
    }

    // Une image noire est refusée avec son explication, et rien n'est écrit.
    #[test]
    fn black_image_is_refused() {
        let dir = temp();
        assert!(matches!(save(&dir, Some(1), RgbImage::new(640, 360)), Err(AppError::CaptureBlack)));
        assert!(!dir.exists());
    }

    // Jeu connu : son dossier ; fenêtre inconnue : « a-classer » ; image trop grande réduite.
    #[test]
    fn saved_by_game_and_resized() {
        let dir = temp();
        let a = save(&dir, Some(42), RgbImage::from_pixel(3840, 2160, image::Rgb([200, 40, 90]))).unwrap();
        let b = save(&dir, None, RgbImage::from_pixel(800, 600, image::Rgb([9, 9, 9]))).unwrap();
        assert!(a.starts_with("42/") && b.starts_with("a-classer/"));
        let size = |key: &str| image::image_dimensions(shots::local_file(&dir, key).unwrap()).unwrap();
        assert_eq!((size(&a), size(&b)), ((2560, 1440), (800, 600)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    // Couleurs dans le bon ordre, fin de ligne ignorée, données tronquées refusées.
    #[test]
    fn raw_pixels_to_image() {
        let shot = |order, height| Shot { data: vec![1, 2, 3, 255, 0, 0, 0, 0], width: 1, height, stride: 8, order, pid: None };
        assert_eq!(shot([0, 1, 2], 1).image().unwrap().into_raw(), [1, 2, 3]);
        assert_eq!(shot([2, 1, 0], 1).image().unwrap().into_raw(), [3, 2, 1]);
        assert!(shot([0, 1, 2], 2).image().is_none());
    }
}
