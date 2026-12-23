// Colonne du menu en jeu (fenêtre « ingame », voir src-tauri/src/ingame.rs) :
// en haut la durée de la partie, l'heure et le jeu ; en dessous les actions,
// pilotées à la manette, au clavier ou à la souris (seule cette fenêtre les reçoit tant
// qu'elle est ouverte).
import { type MouseEvent, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { errorMessage, GAMEPAD_EVENT, PadEvent, PadLayout } from "../api/backend";
import { confirmButtons, padLabel } from "../padLayouts";
import "./Overlay.css";

interface MenuInfo {
  romId: number;
  name: string;
  platform: string | null;
  sessionMs: number;
  quitting: boolean;
}

type Action = "resume" | "shot" | "quit";
const ACTIONS: { id: Action; label: string }[] = [
  { id: "resume", label: "Reprendre" },
  { id: "shot", label: "Prendre un screenshot" },
  { id: "quit", label: "Quitter le jeu" },
];

/** « 12:04 » ou « 1:02:09 ». */
function duration(ms: number): string {
  const s = Math.floor(ms / 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  const h = Math.floor(s / 3600);
  return h > 0 ? `${h}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}` : `${Math.floor(s / 60)}:${two(s % 60)}`;
}

export function Overlay() {
  const [menu, setMenu] = useState<(MenuInfo & { at: number }) | null>(null);
  const [selected, setSelected] = useState(0);
  const [now, setNow] = useState(() => new Date());
  const [layout, setLayout] = useState<PadLayout>("xbox");
  const [failed, setFailed] = useState<string | null>(null);
  /** Photo déjà enregistrée : il n'y en a qu'une par ouverture du menu. */
  const [shotSaved, setShotSaved] = useState(false);
  /** Photo demandée : un second appui, même avant la réponse, ne la redemande pas. */
  const shotAsked = useRef(false);
  /** Dernière place de la souris. Immobile là où le menu s'ouvre, elle ne choisit rien. */
  const mouse = useRef("");
  const stickDir = useRef(0);

  useEffect(() => {
    const show = (info: MenuInfo | null) => {
      setMenu((m) => (info ? { ...info, at: m && m.romId === info.romId && info.quitting ? m.at : Date.now() } : null));
      if (info && !info.quitting) {
        setSelected(0);
        setShotSaved(false);
        shotAsked.current = false;
        mouse.current = "";
        setFailed(null);
      }
    };
    invoke<MenuInfo | null>("ingame_state").then(show).catch(() => undefined);
    const off = listen<MenuInfo | null>("ingame-menu", ({ payload }) => show(payload));
    const tick = window.setInterval(() => setNow(new Date()), 1000);
    return () => {
      off.then((f) => f());
      window.clearInterval(tick);
    };
  }, []);

  const run = (action: Action) => {
    if (!menu || menu.quitting) return;
    if (action === "shot" && shotAsked.current) return;
    setFailed(null);
    if (action === "resume") invoke("ingame_resume").catch(() => setFailed("Impossible de reprendre le jeu."));
    else if (action === "shot") {
      shotAsked.current = true;
      invoke("ingame_shot").then(() => setShotSaved(true)).catch((e) => setFailed(errorMessage(e)));
    } else invoke("quit_game", { romId: menu.romId }).catch(() => setFailed("Impossible de fermer le jeu."));
  };

  // Manette : haut/bas pour choisir, validation pour agir, retour ou Start pour reprendre.
  const state = useRef({ menu, selected, layout, run });
  state.current = { menu, selected, layout, run };
  /** Retenu tout de suite : une validation très rapide n'attend pas le prochain affichage. */
  const select = (i: number) => {
    state.current.selected = i;
    setSelected(i);
  };
  const hover = (e: MouseEvent, i: number) => {
    const at = `${e.screenX},${e.screenY}`;
    if (mouse.current && mouse.current !== at) select(i);
    mouse.current = at;
  };
  useEffect(() => {
    const move = (step: number) => select((state.current.selected + step + ACTIONS.length) % ACTIONS.length);
    const off = listen<PadEvent>(GAMEPAD_EVENT, ({ payload: e }) => {
      const { menu, selected, layout, run } = state.current;
      if (e.kind === "layout") {
        setLayout(e.layout);
        return;
      }
      if (!menu || menu.quitting) return;
      if (e.kind === "axis" && e.axis === "ly") {
        const dir = e.value > 0.6 ? 1 : e.value < -0.6 ? -1 : Math.abs(e.value) < 0.4 ? 0 : stickDir.current;
        if (dir !== stickDir.current && dir !== 0) move(dir);
        stickDir.current = dir;
        return;
      }
      if (e.kind !== "button" || !e.pressed) return;
      const { confirm, back } = confirmButtons(layout);
      if (e.button === "up") move(-1);
      else if (e.button === "down") move(1);
      else if (e.button === confirm) run(ACTIONS[selected].id);
      else if (e.button === back || e.button === "start") run("resume");
    });
    // Entrée et Échap agissent au relâchement : sinon le jeu reprendrait la main touche enfoncée,
    // et la recevrait à son tour.
    let held = "";
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "ArrowUp") move(-1);
      else if (e.key === "ArrowDown") move(1);
      else if (e.key === "Enter" || e.key === "Escape") held = e.key;
      else return;
      e.preventDefault();
    };
    const onKeyUp = (e: KeyboardEvent) => {
      if (e.key !== held) return;
      held = "";
      const { selected, run } = state.current;
      run(e.key === "Enter" ? ACTIONS[selected].id : "resume");
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", onKeyUp);
    return () => {
      off.then((f) => f());
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("keyup", onKeyUp);
    };
  }, []);

  if (!menu) return null;
  const session = menu.sessionMs + (now.getTime() - menu.at);
  const { confirm, back } = confirmButtons(layout);

  return (
    <div className="igo" key={menu.at}>
      <header className="igo-head">
        <p className="igo-session">{duration(session)}</p>
        <p className="igo-label">Partie en cours</p>
        <p className="igo-clock">
          {now.toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" })}
          <span> · {now.toLocaleDateString("fr-FR", { weekday: "long", day: "numeric", month: "long" })}</span>
        </p>
        <div className="n-rule igo-rule" />
        <h1 className="igo-name">{menu.name}</h1>
        {menu.platform && <p className="igo-platform">{menu.platform}</p>}
      </header>

      {menu.quitting ? (
        <p className="igo-quitting">
          <span className="n-spinner" /> Fermeture du jeu…
        </p>
      ) : (
        <ul className="igo-actions">
          {ACTIONS.map((a, i) => (
            <li key={a.id}>
              <button className={`igo-action${i === selected ? " igo-action--on" : ""}`} onMouseMove={(e) => hover(e, i)} onFocus={() => select(i)} onClick={() => run(a.id)}>
                {a.id === "shot" && shotSaved ? "Screenshot enregistré" : a.label}
              </button>
            </li>
          ))}
        </ul>
      )}

      {failed && <p className="n-alert" role="alert">{failed}</p>}
      {!menu.quitting && (
        <footer className="igo-hints">
          <span>
            <kbd>{padLabel(layout, confirm)}</kbd> Valider
          </span>
          <span>
            <kbd>{padLabel(layout, back)}</kbd> Reprendre
          </span>
        </footer>
      )}
    </div>
  );
}
