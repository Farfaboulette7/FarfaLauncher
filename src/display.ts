// Réglages d'affichage appliqués sur <html> : fond animé (désactivable dans
// les Paramètres) et effets allégés sous Linux, où le moteur web (WebKitGTK)
// peine sur les flous plein écran.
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
  root.classList.toggle("fx-lite", /Linux/.test(navigator.userAgent) && !/Android/.test(navigator.userAgent));
}
