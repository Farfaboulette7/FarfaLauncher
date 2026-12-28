//! Manette Xbox virtuelle pour les jeux PC (Windows).
//!
//! Beaucoup de jeux PC ne lisent que les manettes Xbox (XInput). Pendant une partie, chaque autre
//! manette (PlayStation, Nintendo, générique) est recopiée dans une manette Xbox 360 virtuelle,
//! avec les touches choisies dans la page « Contrôles » (famille `pc`, buttons.rs). La lecture se
//! fait sur le fil des manettes (gamepad.rs).
//!
//! Il faut le pilote ViGEmBus, installé une fois par le joueur (pad_drivers.rs). Sans lui, le jeu se
//! lance comme avant. La vraie manette est cachée au jeu par HidHide (hidhide.rs) ; sans HidHide, un
//! jeu qui la lit aussi verrait chaque appui en double : le joueur coupe alors la traduction pour ce
//! jeu (`controls::set_virtual`).
//!
//! Sous Linux, rien à faire : Proton présente déjà ces manettes aux jeux comme des manettes Xbox.

use std::collections::BTreeMap;

use crate::gamepad::PadInfo;

/// Famille de boutons des jeux PC (buttons.rs).
pub const LAYOUT: &str = "pc";

/// État d'une manette Xbox 360 (mêmes champs et mêmes sens que XInput).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Report {
    pub buttons: u16,
    pub lt: u8,
    pub rt: u8,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
}

/// Bits XInput des boutons de la famille `pc`.
const BITS: [(&str, u16); 15] = [
    ("d-up", 0x0001),
    ("d-down", 0x0002),
    ("d-left", 0x0004),
    ("d-right", 0x0008),
    ("start", 0x0010),
    ("back", 0x0020),
    ("ls", 0x0040),
    ("rs", 0x0080),
    ("lb", 0x0100),
    ("rb", 0x0200),
    ("guide", 0x0400),
    ("a", 0x1000),
    ("b", 0x2000),
    ("x", 0x4000),
    ("y", 0x8000),
];

/// Un jeu reçoit-il cette manette par la manette virtuelle ? Les manettes Xbox (la virtuelle
/// comprise) sont déjà lues par les jeux.
pub fn eligible(pad: &PadInfo) -> bool {
    pad.layout != "xbox" && pad.xinput.is_none()
}

/// Variable d'un jeu fait avec SDL : manettes à ne pas lire. Sans elle, il lirait la vraie manette
/// en plus de la virtuelle ; un vieux SDL (Iconoclasts) y voit même des appuis au hasard, car il
/// ne connaît pas le format d'une Switch Pro en USB.
pub const SDL_IGNORE: &str = "SDL_GAMECONTROLLER_IGNORE_DEVICES";

pub fn sdl_id(pad: &PadInfo) -> String {
    format!("0x{:04x}/0x{:04x}", pad.vendor, pad.product)
}

/// Source de chaque bouton : celle du joueur, sinon celle par défaut.
pub fn sources(mine: &BTreeMap<String, String>) -> BTreeMap<&'static str, String> {
    crate::buttons::buttons_of(LAYOUT).into_iter().map(|b| (b.id, mine.get(b.id).map_or(b.pad, String::as_str).to_string())).collect()
}

/// État de la manette virtuelle. `read` : valeur (0 à 1) d'une source (`south`, `lt`, `lx-`…).
pub fn translate(sources: &BTreeMap<&'static str, String>, read: impl Fn(&str) -> f32) -> Report {
    let value = |id: &str| sources.get(id).map_or(0.0, |s| read(s)).clamp(0.0, 1.0);
    let axis = |plus: &str, minus: &str| ((value(plus) - value(minus)) * 32767.0).round() as i16;
    Report {
        buttons: BITS.iter().filter(|(id, _)| value(id) > 0.5).fold(0, |all, (_, bit)| all | bit),
        lt: (value("lt") * 255.0).round() as u8,
        rt: (value("rt") * 255.0).round() as u8,
        // XInput : vers le haut = positif.
        lx: axis("right", "left"),
        ly: axis("up", "down"),
        rx: axis("r-right", "r-left"),
        ry: axis("r-up", "r-down"),
    }
}

#[cfg(all(windows, feature = "gui"))]
pub use driver::*;

#[cfg(all(windows, feature = "gui"))]
mod driver {
    use std::sync::atomic::{AtomicU16, Ordering};
    use std::sync::{Arc, Mutex};

    use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};

    use super::*;
    use crate::error::LockOrRecover;

    /// Un jeu XInput ne voit que quatre manettes.
    const MAX_PADS: usize = 4;

    struct Slot {
        /// Manette recopiée (`PadInfo::key`), et son numéro SDL tant qu'elle est branchée.
        key: String,
        guid: String,
        id: Option<u32>,
        target: Xbox360Wired<Client>,
        /// Dernier état accepté par le pilote.
        sent: Option<Report>,
        /// Vibration demandée par le jeu (moteur lourd, moteur léger), et la dernière transmise.
        rumble: Arc<AtomicU16>,
        rumbled: u16,
    }

    struct Session {
        sources: BTreeMap<&'static str, String>,
        slots: Vec<Slot>,
    }

    /// `Some` : un jeu PC lancé reçoit les manettes traduites.
    static SESSION: Mutex<Option<Session>> = Mutex::new(None);

    /// Le pilote est-il installé ?
    pub fn ready() -> bool {
        Client::connect().is_ok()
    }

    pub fn active() -> bool {
        SESSION.lock_or_recover().is_some()
    }

    fn plug(key: &str, guid: &str) -> Result<Slot, vigem_client::Error> {
        let mut target = Xbox360Wired::new(Client::connect()?, TargetId::XBOX360_WIRED);
        target.plugin()?;
        target.wait_ready()?;
        let rumble = Arc::new(AtomicU16::new(0));
        let asked = rumble.clone();
        // Ce fil s'arrête quand la manette virtuelle est retirée.
        target.request_notification()?.spawn_thread(move |_, n| asked.store(u16::from_be_bytes([n.large_motor, n.small_motor]), Ordering::Relaxed));
        Ok(Slot { key: key.into(), guid: guid.into(), id: None, target, sent: None, rumble, rumbled: 0 })
    }

    /// Avant le lancement : une manette virtuelle par manette à traduire, déjà là quand le jeu
    /// cherche les siennes. Bloquant (le temps que Windows les reconnaisse). Rend les vraies
    /// manettes recopiées, telles que les attend [`SDL_IGNORE`].
    pub fn prepare(mine: &BTreeMap<String, String>, pads: &[PadInfo]) -> String {
        if !ready() {
            if pads.iter().any(eligible) {
                tracing::warn!("manette Xbox virtuelle : pilote ViGEmBus absent, le jeu lira les manettes lui-même");
            }
            return String::new();
        }
        let mut guard = SESSION.lock_or_recover();
        let session = guard.get_or_insert_with(|| Session { sources: BTreeMap::new(), slots: Vec::new() });
        session.sources = sources(mine);
        let copied: Vec<String> = pads.iter().filter(|p| eligible(p) && session.add(p).is_some()).map(sdl_id).collect();
        drop(guard);
        let paths: Vec<String> = pads.iter().filter(|p| eligible(p)).filter_map(|p| p.path.clone()).collect();
        crate::hidhide::hide(&paths);
        copied.join(",")
    }

    impl Session {
        fn add(&mut self, pad: &PadInfo) -> Option<&mut Slot> {
            // La même manette, sinon une du même modèle qui a perdu la sienne (autre prise).
            let known = self.slots.iter().position(|s| s.key == pad.key).or_else(|| self.slots.iter().position(|s| s.id.is_none() && s.guid == pad.guid && s.sent.is_some()));
            let at = match known {
                Some(at) => at,
                None if self.slots.len() < MAX_PADS => match plug(&pad.key, &pad.guid) {
                    Ok(slot) => {
                        tracing::info!("manette Xbox virtuelle pour « {} »", pad.name);
                        self.slots.push(slot);
                        self.slots.len() - 1
                    }
                    Err(e) => {
                        tracing::warn!("manette Xbox virtuelle refusée pour « {} » : {e:?}", pad.name);
                        return None;
                    }
                },
                None => return None,
            };
            self.slots[at].key = pad.key.clone();
            Some(&mut self.slots[at])
        }
    }

    /// Manette ouverte pendant la partie (numéro SDL `id`), dès le début ou branchée après.
    pub fn attach(id: u32, pad: &PadInfo) {
        if !eligible(pad) {
            return;
        }
        if let Some(slot) = SESSION.lock_or_recover().as_mut().and_then(|s| s.add(pad)) {
            slot.id = Some(id);
            crate::hidhide::hide(pad.path.as_slice());
        }
    }

    /// Manette débranchée : la virtuelle reste, au repos, pour son retour.
    pub fn detach(id: u32) {
        if let Some(slot) = SESSION.lock_or_recover().as_mut().and_then(|s| s.slots.iter_mut().find(|s| s.id == Some(id))) {
            slot.id = None;
            slot.submit(Report::default());
        }
    }

    /// Recopie une manette ; rend la vibration à lui transmettre si elle a changé (moteur
    /// lourd, moteur léger). `idle` : au repos (menu en jeu ouvert).
    pub fn update(id: u32, idle: bool, read: impl Fn(&str) -> f32) -> Option<(u8, u8)> {
        let mut guard = SESSION.lock_or_recover();
        let session = guard.as_mut()?;
        let slot = session.slots.iter_mut().find(|s| s.id == Some(id))?;
        slot.submit(if idle { Report::default() } else { translate(&session.sources, read) });
        let asked = slot.rumble.load(Ordering::Relaxed);
        if asked == slot.rumbled {
            return None;
        }
        slot.rumbled = asked;
        let [large, small] = asked.to_be_bytes();
        Some((large, small))
    }

    impl Slot {
        fn submit(&mut self, r: Report) {
            if self.sent == Some(r) {
                return;
            }
            let state = XGamepad { buttons: XButtons { raw: r.buttons }, left_trigger: r.lt, right_trigger: r.rt, thumb_lx: r.lx, thumb_ly: r.ly, thumb_rx: r.rx, thumb_ry: r.ry };
            // Refusé tant que Windows n'a pas fini de la brancher : renvoyé au tour suivant.
            if self.target.update(&state).is_ok() {
                self.sent = Some(r);
            }
        }
    }

    /// Fin de partie, ou lancement raté : manettes virtuelles retirées (sauf si un autre jeu tourne).
    pub fn stop() {
        if !crate::gamepad::in_game() {
            SESSION.lock_or_recover().take();
            crate::hidhide::release();
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::time::Duration;

        #[link(name = "xinput9_1_0")]
        extern "system" {
            fn XInputGetState(index: u32, state: *mut [u8; 16]) -> u32;
            fn XInputSetState(index: u32, motors: *const [u16; 2]) -> u32;
        }

        /// Ce qu'un jeu lit : boutons, gâchettes et sticks, avec le vrai pilote
        /// (cargo test -- --ignored virtual_pad_seen_by_games --nocapture).
        #[test]
        #[ignore]
        fn virtual_pad_seen_by_games() {
            assert!(ready(), "pilote ViGEmBus absent");
            let pad = crate::gamepad::tests::info("PS5 Controller", "playstation");
            let before: Vec<u32> = (0..4).filter(|i| unsafe { XInputGetState(*i, &mut [0; 16]) } == 0).collect();
            let mine = BTreeMap::from([("a".to_string(), "east".to_string()), ("b".to_string(), "south".to_string())]);
            prepare(&mine, std::slice::from_ref(&pad));
            attach(7, &pad);
            let held = |s: &str| match s {
                "east" => 1.0,
                "rt" => 0.5,
                "ly-" => 1.0,
                _ => 0.0,
            };
            for _ in 0..30 {
                update(7, false, held);
                std::thread::sleep(Duration::from_millis(100));
            }
            let index = (0..4).find(|i| !before.contains(i) && unsafe { XInputGetState(*i, &mut [0; 16]) } == 0).expect("manette virtuelle vue par XInput");
            let mut s = [0u8; 16];
            unsafe { XInputGetState(index, &mut s) };
            println!("XInput {index} : {s:?}");
            assert_eq!(u16::from_le_bytes([s[4], s[5]]), 0x1000, "Rond → A");
            assert_eq!(s[7], 128, "gâchette droite à moitié");
            assert_eq!(i16::from_le_bytes([s[10], s[11]]), 32767, "stick gauche vers le haut");
            // Vibration demandée par le jeu.
            unsafe { XInputSetState(index, &[0xffff, 0x8000]) };
            let rumble = (0..30).find_map(|_| {
                std::thread::sleep(Duration::from_millis(50));
                update(7, false, held)
            });
            println!("vibration : {rumble:?}");
            assert_eq!(rumble.map(|r| r.0), Some(255));
            // Menu en jeu : au repos. Puis retrait.
            update(7, true, held);
            std::thread::sleep(Duration::from_millis(100));
            unsafe { XInputGetState(index, &mut s) };
            assert_eq!(&s[4..], &[0; 12]);
            stop();
            std::thread::sleep(Duration::from_secs(2));
            assert_ne!(unsafe { XInputGetState(index, &mut s) }, 0, "manette virtuelle retirée");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_changed_buttons() {
        let held = |on: &'static [(&'static str, f32)]| move |s: &str| on.iter().find(|(k, _)| *k == s).map_or(0.0, |(_, v)| *v);
        let plain = sources(&BTreeMap::new());
        // Chaque bouton de la page a sa place dans la manette virtuelle.
        for b in crate::buttons::buttons_of(LAYOUT) {
            assert_ne!(translate(&plain, |s| if s == b.pad { 1.0 } else { 0.0 }), Report::default(), "{}", b.id);
        }
        assert_eq!(translate(&plain, held(&[("south", 1.0), ("up", 1.0)])).buttons, 0x1001);
        let r = translate(&plain, held(&[("lt", 0.5), ("lx-", 1.0), ("ly-", 0.5), ("ry+", 1.0)]));
        assert_eq!((r.lt, r.rt, r.lx, r.ly, r.rx, r.ry), (128, 0, -32767, 16384, 0, -32767));
        // Rond et Croix échangés, gâchette sur un bouton, bouton sur une gâchette, stick sur la croix.
        let mine = [("a", "east"), ("b", "south"), ("rb", "rt"), ("rt", "rb"), ("up", "up")].map(|(k, v)| (k.to_string(), v.to_string()));
        let changed = sources(&mine.into());
        assert_eq!(translate(&changed, held(&[("east", 1.0)])).buttons, 0x1000);
        let r = translate(&changed, held(&[("rt", 0.9), ("rb", 1.0), ("up", 1.0)]));
        assert_eq!((r.buttons, r.rt, r.ly), (0x0200 | 0x0001, 255, 32767));
    }

    #[test]
    fn only_other_pads_are_translated() {
        let pad = |layout| crate::gamepad::tests::info("Manette", layout);
        assert!(eligible(&pad("playstation")) && eligible(&pad("nintendo")) && eligible(&pad("generic")));
        assert_eq!(sdl_id(&PadInfo { vendor: 0x57e, product: 0x2009, ..pad("nintendo") }), "0x057e/0x2009");
        assert!(!eligible(&pad("xbox")));
        assert!(!eligible(&PadInfo { xinput: Some(1), ..pad("generic") }));
    }
}
