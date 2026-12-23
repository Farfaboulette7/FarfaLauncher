//! Mac : fenêtre active, autorisation de capture et raccourcis globaux, par les bibliothèques
//! du système (CoreGraphics, Carbon, AppKit), sans dépendance de plus.

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{mpsc, OnceLock};
use std::time::Duration;

use tauri::AppHandle;

type Ref = *const c_void;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFDictionaryGetValue(dict: Ref, key: Ref) -> Ref;
    fn CFNumberGetValue(number: Ref, kind: isize, value: *mut c_void) -> u8;
    fn CFRelease(object: Ref);
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    static kCGWindowNumber: Ref;
    static kCGWindowOwnerPID: Ref;
    static kCGWindowLayer: Ref;
    fn CGWindowListCopyWindowInfo(options: u32, relative_to: u32) -> Ref;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct HotKeyId {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventType {
    class: u32,
    kind: u32,
}

type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(target: *mut c_void, handler: Handler, count: usize, types: *const EventType, data: *mut c_void, out: *mut *mut c_void) -> i32;
    fn GetEventParameter(event: *mut c_void, name: u32, kind: u32, actual: *mut u32, size: usize, actual_size: *mut usize, out: *mut c_void) -> i32;
    fn RegisterEventHotKey(key: u32, mods: u32, id: HotKeyId, target: *mut c_void, options: u32, out: *mut *mut c_void) -> i32;
    fn UnregisterEventHotKey(hotkey: *mut c_void) -> i32;
}

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

#[link(name = "objc")]
extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend();
}

/// macOS autorise la capture de l'écran. Sinon, si `ask`, il pose la question au joueur (une seule
/// fois, puis seulement dans les Réglages Système).
pub fn capture_allowed(ask: bool) -> bool {
    // SAFETY : appels sans argument.
    unsafe { CGPreflightScreenCaptureAccess() || ask && CGRequestScreenCaptureAccess() }
}

/// Fenêtre ordinaire la plus en avant : son numéro et son processus.
pub fn front_window() -> Option<(u32, u32)> {
    /// Fenêtres à l'écran, sans celles du bureau.
    const ON_SCREEN: u32 = 1 | 16;
    const SINT32: isize = 3;
    // SAFETY : la liste est gardée jusqu'à CFRelease ; ses éléments lui appartiennent.
    unsafe {
        let list = CGWindowListCopyWindowInfo(ON_SCREEN, 0);
        if list.is_null() {
            return None;
        }
        let number = |window: Ref, key: Ref| -> Option<i32> {
            let value = CFDictionaryGetValue(window, key);
            let mut out = 0i32;
            (!value.is_null() && CFNumberGetValue(value, SINT32, (&raw mut out).cast()) != 0).then_some(out)
        };
        // De l'avant vers l'arrière ; niveau 0 : ni barre des menus, ni Dock, ni notre menu en jeu.
        let found = (0..CFArrayGetCount(list)).map(|i| CFArrayGetValueAtIndex(list, i)).find(|w| number(*w, kCGWindowLayer) == Some(0));
        let found = found.and_then(|w| Some((number(w, kCGWindowNumber)? as u32, number(w, kCGWindowOwnerPID)? as u32)));
        CFRelease(list);
        found
    }
}

/// Remet un programme au premier plan.
pub fn activate(pid: u32) {
    // SAFETY : NSRunningApplication s'utilise depuis tous les fils ; nil accepté par les messages.
    unsafe {
        let find: extern "C" fn(*mut c_void, *mut c_void, i32) -> *mut c_void = std::mem::transmute(objc_msgSend as *const c_void);
        let act: extern "C" fn(*mut c_void, *mut c_void, usize) -> bool = std::mem::transmute(objc_msgSend as *const c_void);
        let app = find(objc_getClass(c"NSRunningApplication".as_ptr()), sel_registerName(c"runningApplicationWithProcessIdentifier:".as_ptr()), pid as i32);
        act(app, sel_registerName(c"activateWithOptions:".as_ptr()), 2);
    }
}

static APP: OnceLock<AppHandle> = OnceLock::new();
/// Raccourcis posés, par numéro (1 ou 2).
static KEYS: [AtomicPtr<c_void>; 2] = [AtomicPtr::new(std::ptr::null_mut()), AtomicPtr::new(std::ptr::null_mut())];
const SIGNATURE: u32 = u32::from_be_bytes(*b"FaRF");

/// Exécute sur le fil principal (exigé par Carbon) et attend la réponse.
fn on_main(job: impl FnOnce() -> bool + Send + 'static) -> bool {
    let (reply, answer) = mpsc::channel();
    let Some(app) = APP.get() else { return false };
    app.run_on_main_thread(move || drop(reply.send(job()))).is_ok() && answer.recv_timeout(Duration::from_secs(5)).unwrap_or(false)
}

/// Pose le raccourci `id` (1 ou 2) à la place du précédent ; faux si macOS le refuse.
pub fn register(id: u32, key: u32, mods: u32) -> bool {
    on_main(move || {
        let slot = &KEYS[id as usize - 1];
        let old = slot.swap(std::ptr::null_mut(), Ordering::SeqCst);
        let mut new = std::ptr::null_mut();
        // SAFETY : fil principal ; `old` vient de RegisterEventHotKey. Dernière option : exclusif.
        let status = unsafe {
            if !old.is_null() {
                UnregisterEventHotKey(old);
            }
            RegisterEventHotKey(key, mods, HotKeyId { signature: SIGNATURE, id }, GetApplicationEventTarget(), 1, &mut new)
        };
        slot.store(new, Ordering::SeqCst);
        status == 0
    })
}

/// Reçoit les raccourcis pressés (un seul évènement par appui, même maintenu).
extern "C" fn on_hotkey(_next: *mut c_void, event: *mut c_void, _data: *mut c_void) -> i32 {
    let mut hotkey = HotKeyId::default();
    // SAFETY : `hotkey` a la taille annoncée.
    let status = unsafe {
        GetEventParameter(event, u32::from_be_bytes(*b"----"), u32::from_be_bytes(*b"hkid"), std::ptr::null_mut(), size_of::<HotKeyId>(), std::ptr::null_mut(), (&raw mut hotkey).cast())
    };
    if let (0, SIGNATURE, Some(app)) = (status, hotkey.signature, APP.get()) {
        // Hors du fil principal : la capture prend un instant.
        std::thread::spawn(move || crate::hotkeys::pressed_id(app, hotkey.id));
    }
    0
}

/// Commence à écouter les raccourcis.
pub fn listen(app: &AppHandle) -> bool {
    let _ = APP.set(app.clone());
    on_main(|| {
        // Clavier, raccourci pressé.
        let kind = EventType { class: u32::from_be_bytes(*b"keyb"), kind: 5 };
        // SAFETY : `kind` est copié ; `on_hotkey` vit aussi longtemps que le programme.
        unsafe { InstallEventHandler(GetApplicationEventTarget(), on_hotkey, 1, &kind, std::ptr::null_mut(), std::ptr::null_mut()) == 0 }
    })
}
