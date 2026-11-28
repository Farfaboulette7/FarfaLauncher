import { useEffect, useState } from "react";
import { setTheme, subscribeTheme, theme } from "../display";

/** Bascule mode clair / mode sombre : bouton-icône, le choix est retenu (display.ts). */
export function ThemeButton() {
  const [current, setCurrent] = useState(theme);
  useEffect(() => subscribeTheme(() => setCurrent(theme())), []);
  const dark = current === "dark";
  const label = dark ? "Passer en mode clair" : "Passer en mode sombre";
  return (
    <button className="n-btn n-icon-btn" title={label} aria-label={label} onClick={() => setTheme(dark ? "light" : "dark")}>
      <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
        {dark ? (
          // Soleil : on repasse au jour.
          <g fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="square">
            <rect x="8.5" y="8.5" width="7" height="7" />
            <path d="M12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M5.3 18.7l2.1-2.1M16.6 7.4l2.1-2.1" />
          </g>
        ) : (
          // Croissant : on passe à la nuit.
          <path d="M19.5 14.5A8 8 0 0 1 9.5 4.5a8 8 0 1 0 10 10z" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinejoin="round" />
        )}
      </svg>
    </button>
  );
}
