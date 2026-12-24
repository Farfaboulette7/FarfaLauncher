// Captures prises dans une fenêtre inconnue du launcher : le joueur choisit le jeu ou les
// supprime. Rien n'est envoyé avant ce choix.
import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { backend, errorMessage, Game, GameShot } from "../api/backend";
import { Dialog } from "./Dialog";
import { Preview, shotDate } from "./ScreenshotsTab";

/** Rappel affiché dans la bibliothèque tant qu'il reste des captures à classer. */
export function UnsortedShots() {
  const [shots, setShots] = useState<GameShot[]>([]);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const load = () => void backend.shotsUnsorted().then(setShots).catch(() => undefined);
    load();
    const off = [listen("shots-changed", load), listen("capture", load)];
    return () => off.forEach((p) => void p.then((f) => f()));
  }, []);
  if (!shots.length) return null;
  return (
    <>
      <div className="n-notice lib-msg lib-msg--row">
        <span>{shots.length > 1 ? `${shots.length} captures attendent leur jeu.` : "Une capture attend son jeu."}</span>
        <button className="n-btn n-btn--sm" onClick={() => setOpen(true)}>
          Choisir
        </button>
      </div>
      {open && <SortDialog key={shots[0].file} shot={shots[0]} left={shots.length} onClose={() => setOpen(false)} />}
    </>
  );
}

function SortDialog({ shot, left, onClose }: { shot: GameShot; left: number; onClose: () => void }) {
  const [term, setTerm] = useState("");
  const [games, setGames] = useState<Game[]>([]);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (term.trim().length < 2) return setGames([]);
    let alive = true;
    const later = window.setTimeout(() => {
      backend
        .searchGames(term.trim())
        .then((g) => alive && setGames(g.slice(0, 12)))
        .catch((e) => alive && setError(errorMessage(e)));
    }, 250);
    return () => {
      alive = false;
      window.clearTimeout(later);
    };
  }, [term]);
  const run = (job: Promise<unknown>) => void job.catch((e) => setError(errorMessage(e)));

  return (
    <Dialog
      title={left > 1 ? `Captures sans jeu (${left})` : "Capture sans jeu"}
      className="shots-sort"
      onClose={onClose}
      actions={
        <>
          <button className="n-btn" onClick={() => run(backend.shotDelete(null, shot.file))}>
            Supprimer
          </button>
          <button className="n-btn" onClick={onClose}>
            Plus tard
          </button>
        </>
      }
    >
      <Preview url={shot.url} />
      <p className="n-hint">Prise le {shotDate(shot.date)}. Elle reste sur cet ordinateur tant que vous n'avez pas choisi son jeu ; ensuite, tous les joueurs la verront.</p>
      <label className="n-field">
        <span className="n-label">À quel jeu appartient-elle ?</span>
        <input className="n-input" type="search" value={term} placeholder="Nom du jeu" onChange={(e) => setTerm(e.target.value)} />
      </label>
      <ul className="shots-sort-games">
        {games.map((g) => (
          <li key={g.id}>
            <button className="n-btn n-btn--sm" onClick={() => run(backend.shotAssign(shot.file!, g.id, null))}>
              {g.name}
            </button>
          </li>
        ))}
      </ul>
      {error && <p className="n-alert">{error}</p>}
    </Dialog>
  );
}
