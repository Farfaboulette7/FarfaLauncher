// Trophées (src-tauri/src/trophies.rs) : une seule lecture partagée par la bibliothèque, l'onglet
// Trophées, la page d'un jeu et l'écran admin. Relue toutes les 2 min, au « Rafraîchir » et après
// chaque changement.
import { useSyncExternalStore } from "react";
import { listen } from "@tauri-apps/api/event";
import { backend, errorMessage, Trophy, TrophiesView, TrophyAsked, TrophyProgress, TrophyStepState, TrophyValid } from "../api/backend";
import { REFRESH_EVENT } from "../refresh";

const REFRESH_MS = 2 * 60 * 1000;

interface Store {
  view: TrophiesView | null;
  error: string | null;
}

const EMPTY: Store = { view: null, error: null };
let store = EMPTY;
let asked = 0;
let stop: (() => void) | null = null;
const readers = new Set<() => void>();

function publish(next: Store) {
  store = next;
  readers.forEach((r) => r());
}

function reload() {
  // Une réponse plus ancienne arrivée en retard n'écrase pas la dernière.
  const mine = ++asked;
  backend
    .trophiesView()
    .then((view) => {
      if (mine !== asked) return;
      publish({ view, error: null });
      // Le gestionnaire seul a été coupé : la demande gardée repart (sinon : au retour en ligne).
      if (!view.offline && view.waiting.some((w) => !w.error)) backend.shotsSend().catch(() => undefined);
    })
    .catch((e) => mine === asked && publish({ ...store, error: errorMessage(e) }));
}

function subscribe(reader: () => void) {
  readers.add(reader);
  if (!stop) {
    const off = listen("trophies-changed", reload);
    const timer = window.setInterval(reload, REFRESH_MS);
    window.addEventListener(REFRESH_EVENT, reload);
    stop = () => {
      void off.then((f) => f());
      window.clearInterval(timer);
      window.removeEventListener(REFRESH_EVENT, reload);
    };
    reload();
  }
  return () => {
    readers.delete(reader);
    if (readers.size) return;
    stop?.();
    stop = null;
    // Déconnexion : le joueur suivant ne voit pas la progression du précédent.
    asked++;
    store = EMPTY;
  };
}

export function useTrophies(): Store {
  return useSyncExternalStore(subscribe, () => store);
}

/** Où en est le joueur sur une étape. `local` : sa demande n'est pas encore reçue par le serveur. */
export interface MyStep {
  valid?: TrophyValid;
  pending?: TrophyAsked;
  refused?: TrophyAsked;
  /** Capture demandée pas encore envoyée à RomM. */
  file?: string | null;
  local?: { key: string; error: string | null };
}

export function myStep(view: TrophiesView, trophy: Trophy, step: string): MyStep {
  const known: TrophyStepState = view.data?.mine[trophy.id]?.steps[step] ?? {};
  for (const w of view.waiting) {
    const s = w.trophy === trophy.id && w.steps.find((x) => x.step === step);
    if (s) return { ...known, refused: undefined, pending: { ...s, sentAt: 0 }, file: s.file, local: { key: w.key, error: w.error } };
  }
  return known;
}

/** Étapes que le joueur peut encore demander. */
export function openSteps(view: TrophiesView, trophy: Trophy) {
  return trophy.archived ? [] : trophy.steps.filter((s) => !myStep(view, trophy, s.id).valid);
}

/** Adresse d'une capture de RomM, pour `useCachedImage`. */
export function shotUrl(server: string, shot: number | null | undefined): string | null {
  return shot ? `${server}/api/screenshots/${shot}/content` : null;
}

/** Dernière décision (secondes) reçue sur une étape. */
export function decidedAt(s: TrophyStepState): number {
  return Math.max(s.valid?.decidedAt ?? 0, s.refused?.decidedAt ?? 0);
}

export function lastDecision(mine: Record<string, TrophyProgress>): number {
  return Math.max(0, ...Object.values(mine).flatMap((p) => Object.values(p.steps).map(decidedAt)));
}
