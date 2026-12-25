// Réglages d'affichage appliqués sur <html> : fond animé (désactivable dans
// les Paramètres) et effets allégés sous Linux, où le moteur web (WebKitGTK)
// peine sur les flous plein écran.
import { getCurrentWebview } from "@tauri-apps/api/webview";

const MOTION_KEY = "farfa.backdrop.motion";

export function backdropMotion(): boolean {
  try {
    return localStorage.getItem(MOTION_KEY) !== "off";
  } catch {
    return true;
  }
}

export function setBackdropMotion(on: boolean) {
  try {
    localStorage.setItem(MOTION_KEY, on ? "on" : "off");
  } catch {
    // préférence non mémorisée : sans gravité
  }
  document.documentElement.classList.toggle("no-backdrop-motion", !on);
}

// Animations réduites (Paramètres) : tout s'affiche d'un coup, sauf ce qui montre une attente.
const LOW_MOTION_KEY = "farfa.motion.low";

export function lowMotion(): boolean {
  try {
    return localStorage.getItem(LOW_MOTION_KEY) === "on";
  } catch {
    return false;
  }
}

export function setLowMotion(on: boolean) {
  try {
    localStorage.setItem(LOW_MOTION_KEY, on ? "on" : "off");
  } catch {
    // préférence non mémorisée : sans gravité
  }
  document.documentElement.classList.toggle("motion-low", on);
}

// Taille de l'interface (Paramètres), pour un écran lointain comme une télé : zoom du moteur web,
// donc tout grandit ensemble (textes, jaquettes, boutons). Fenêtre principale seulement.
const SCALE_KEY = "farfa.scale";
export const SCALES = [
  { value: "1", label: "Normale" },
  { value: "1.25", label: "Grande" },
  { value: "1.6", label: "Télé" },
];
/** Place minimale de l'interface (taille minimale de la fenêtre, tauri.conf.json) : le zoom s'y arrête. */
const MIN_W = 960;
const MIN_H = 600;
/** Zoom posé ; gardé pour la session, car recharger la page ne le remet pas à 1. */
const ZOOM_NOW = "farfa.zoom";

export function uiScale(): string {
  try {
    return SCALES.find((s) => s.value === localStorage.getItem(SCALE_KEY))?.value ?? "1";
  } catch {
    return "1";
  }
}

function applyScale() {
  const now = Number(sessionStorage.getItem(ZOOM_NOW)) || 1;
  const room = Math.min((window.innerWidth * now) / MIN_W, (window.innerHeight * now) / MIN_H);
  const zoom = Math.max(1, Math.min(Number(uiScale()), room));
  if (Math.abs(zoom - now) < 0.01) return;
  sessionStorage.setItem(ZOOM_NOW, String(zoom));
  getCurrentWebview()
    .setZoom(zoom)
    .catch((e) => {
      sessionStorage.setItem(ZOOM_NOW, String(now));
      console.warn("taille de l'interface", e);
    });
}

export function setUiScale(value: string) {
  try {
    localStorage.setItem(SCALE_KEY, value);
  } catch {
    // préférence non mémorisée : sans gravité
  }
  applyScale();
}

/** Fenêtre principale, au démarrage : la taille choisie, revue quand la fenêtre change de taille. */
export function startUiScale() {
  applyScale();
  window.addEventListener("resize", applyScale);
}

// Thème clair (par défaut) ou sombre : icône en haut à droite (ThemeButton).
// Le mode sombre pose data-theme="dark" sur <html> (palette dans theme/nier.css) ;
// le mode clair n'y met rien.
const THEME_KEY = "farfa.theme";
const THEME_EVENT = "farfa-theme";
export type Theme = "light" | "dark";

export function theme(): Theme {
  try {
    return localStorage.getItem(THEME_KEY) === "dark" ? "dark" : "light";
  } catch {
    return "light";
  }
}

function applyTheme(t: Theme) {
  const root = document.documentElement;
  if (t === "dark") root.dataset.theme = "dark";
  else delete root.dataset.theme;
}

export function setTheme(t: Theme) {
  try {
    localStorage.setItem(THEME_KEY, t);
  } catch {
    // préférence non mémorisée : sans gravité
  }
  applyTheme(t);
  window.dispatchEvent(new Event(THEME_EVENT));
}

/** Prévient quand le thème change (dans cette fenêtre ou dans une autre). */
export function subscribeTheme(fn: () => void): () => void {
  window.addEventListener(THEME_EVENT, fn);
  return () => window.removeEventListener(THEME_EVENT, fn);
}

/** À appeler au démarrage. */
export function applyDisplaySettings() {
  const root = document.documentElement;
  applyTheme(theme());
  // Autre fenêtre du launcher (menu en jeu) : même stockage, le thème suit.
  window.addEventListener("storage", (e) => {
    if (e.key !== THEME_KEY) return;
    applyTheme(theme());
    window.dispatchEvent(new Event(THEME_EVENT));
  });
  root.classList.toggle("no-backdrop-motion", !backdropMotion());
  root.classList.toggle("motion-low", lowMotion());
  root.classList.toggle("fx-lite", /Linux/.test(navigator.userAgent) && !/Android/.test(navigator.userAgent));
}
