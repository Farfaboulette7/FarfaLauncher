// « … est prêt » : message discret en bas de l'écran quand une installation se termine et que le
// joueur est ailleurs que sur la page de ce jeu. Il s'en va tout seul.
import { useEffect, useState } from "react";
import { InstalledGame } from "../api/backend";
import { ghostOnExit } from "../exit";

/** Assez long pour être lu et atteint à la manette. */
const SHOWN_MS = 12_000;

export function ReadyToast({ ready, name, seen, hidden, onPlay }: { ready: InstalledGame | null; name: string; seen: boolean; hidden: boolean; onPlay: (romId: number) => void }) {
  const [closed, setClosed] = useState<InstalledGame | null>(null);
  // Page du jeu ouverte : le moment « Prêt » y a déjà tout dit.
  useEffect(() => {
    if (seen) setClosed(ready);
  }, [seen, ready]);
  const shown = ready !== null && ready !== closed && !seen && !hidden;
  useEffect(() => {
    if (!shown) return;
    const timer = window.setTimeout(() => setClosed(ready), SHOWN_MS);
    return () => window.clearTimeout(timer);
  }, [shown, ready]);
  if (!shown) return null;
  return (
    <div className="ready-toast" role="status" ref={ghostOnExit}>
      <span className="ready-toast-text">
        <strong>{name}</strong> est prêt
      </span>
      <button
        className="n-btn n-btn--sm"
        onClick={() => {
          setClosed(ready);
          onPlay(ready.romId);
        }}
      >
        Jouer
      </button>
      <button className="n-link" onClick={() => setClosed(ready)}>
        Fermer
      </button>
    </div>
  );
}
