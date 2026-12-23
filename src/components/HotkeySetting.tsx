// Raccourcis clavier globaux (src-tauri/src/hotkeys.rs) : affichage et changement. Les mêmes
// réglages servent dans l'onglet Screenshots d'un jeu et dans les Paramètres.
import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { backend, errorMessage, Hotkey } from "../api/backend";
import "./HotkeySetting.css";

export type HotkeyAction = "capture" | "menu";

/** « Ctrl+Shift+F7 » → « Ctrl + Maj + F7 ». */
export function hotkeyLabel(keys: string): string {
  return keys.split("+").map((k) => ({ Shift: "Maj", Meta: "Windows" })[k] ?? k).join(" + ");
}

/** Combinaison pressée ; `null` tant qu'il manque la touche finale ; `""` si elle ne convient pas. */
export function hotkeyOf(e: KeyboardEvent): string | null {
  if (["Control", "Shift", "Alt", "Meta", "AltGraph"].includes(e.key)) return null;
  const key = /^F([1-9]|1\d|2[0-4])$/.test(e.key) ? e.key : /^[a-z]$/i.test(e.key) ? e.key.toUpperCase() : null;
  if (!key) return "";
  return [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Meta", key].filter(Boolean).join("+");
}

/** Raccourcis en service, relus à chaque changement. */
export function useHotkeys(): Record<HotkeyAction, Hotkey> | null {
  const [keys, setKeys] = useState<Record<HotkeyAction, Hotkey> | null>(null);
  useEffect(() => {
    const load = () => void backend.hotkeysActive().then(([capture, menu]) => setKeys({ capture, menu })).catch(() => undefined);
    load();
    const off = listen("hotkeys", load);
    return () => void off.then((f) => f());
  }, []);
  return keys;
}

/** Raccourci voulu déjà pris au démarrage : lequel sert à la place. `null` : tout va bien. */
export function hotkeyNotice(action: HotkeyAction, h: Hotkey): string | null {
  if (h.status !== "ready" || h.keys === h.wanted) return null;
  const use = action === "capture" ? "la capture" : "le menu en jeu";
  return h.keys
    ? `${hotkeyLabel(h.wanted)} est déjà pris par un autre logiciel : ${use} utilise ${hotkeyLabel(h.keys)}.`
    : `Aucun raccourci n'est disponible pour ${use} : choisissez-en un.`;
}

/** Réglages en train d'attendre une combinaison : tant qu'il y en a un, les raccourcis ne font rien. */
let editors = 0;
function countEditors(change: 1 | -1) {
  editors += change;
  void backend.hotkeyEditing(editors > 0);
}

/** Touche seule, ou lettre majuscule : le joueur s'en sert pour écrire ou pour jouer. */
const isAlone = (keys: string) => /^(Shift\+)?[A-Z]$|^F\d+$/.test(keys);

export function HotkeySetting({ action, label }: { action: HotkeyAction; label: string }) {
  const hotkey = useHotkeys()?.[action];
  const [editing, setEditing] = useState(false);
  /** Touche seule, à confirmer. */
  const [alone, setAlone] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);

  function apply(keys: string | null) {
    setEditing(false);
    setAlone(null);
    setMessage(null);
    backend.hotkeySet(action, keys).catch((e) => setMessage(errorMessage(e)));
  }

  useEffect(() => {
    if (!editing) return;
    const chosen = (keys: string) => {
      if (!isAlone(keys)) return apply(keys);
      setEditing(false);
      setAlone(keys);
    };
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.key === "Escape") return setEditing(false);
      const keys = hotkeyOf(e);
      if (keys) chosen(keys);
      else if (keys === "") setMessage("Choisissez une lettre ou une touche F1 à F24, avec Ctrl, Alt ou Maj.");
    };
    const cancel = () => setEditing(false);
    // Les raccourcis en service n'arrivent pas à la page : le launcher les signale ici.
    countEditors(1);
    const off = listen<string>("hotkey-pressed", ({ payload }) => chosen(payload));
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("blur", cancel);
    return () => {
      countEditors(-1);
      void off.then((f) => f());
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("blur", cancel);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editing]);

  if (!hotkey) return null;
  if (hotkey.status === "unsupported") {
    return <p className="n-hint">{label} : pas de raccourci clavier sur ce bureau (il faut KDE sous Linux).</p>;
  }
  const notice = hotkeyNotice(action, hotkey);
  return (
    <div className="hotkey">
      <div className="hotkey-line">
        <span>
          {label} : <strong>{editing ? "appuyez sur la nouvelle combinaison" : hotkey.keys ? hotkeyLabel(hotkey.keys) : "aucun raccourci"}</strong>
        </span>
        <button
          className="n-btn n-btn--sm"
          onClick={() => {
            setMessage(null);
            setAlone(null);
            setEditing(!editing);
          }}
        >
          {editing ? "Annuler" : "Modifier"}
        </button>
        {!editing && hotkey.wanted !== hotkey.default && (
          <button className="n-link" onClick={() => apply(null)}>
            Remettre {hotkeyLabel(hotkey.default)}
          </button>
        )}
      </div>
      {editing && <p className="n-hint">Échap pour annuler. Si rien ne se passe, la combinaison est déjà prise par un autre logiciel.</p>}
      {alone && (
        <div className="hotkey-line" role="alert">
          <span>{hotkeyLabel(alone)} seul risque de vous gêner : il ne servira plus à autre chose, même en jeu.</span>
          <button className="n-btn n-btn--sm" onClick={() => apply(alone)}>
            Garder {hotkeyLabel(alone)}
          </button>
          <button
            className="n-btn n-btn--sm"
            onClick={() => {
              setAlone(null);
              setEditing(true);
            }}
          >
            En choisir une autre
          </button>
        </div>
      )}
      {message && <p className="n-alert" role="alert">{message}</p>}
      {!message && !editing && notice && <p className="n-notice">{notice}</p>}
    </div>
  );
}
