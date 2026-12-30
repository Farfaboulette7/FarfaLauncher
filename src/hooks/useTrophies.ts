// Trophées (src-tauri/src/trophies.rs) : une seule lecture partagée par la bibliothèque, l'onglet
// Trophées, la page d'un jeu et l'écran admin. Relue toutes les 2 min, au « Rafraîchir » et après
// chaque changement.
import { useSyncExternalStore } from "react";
import { listen } from "@tauri-apps/api/event";
import { backend, errorMessage, Trophy, TrophiesView, TrophyAsked, TrophyProposal, TrophyProgress, TrophyStepState, TrophyValid } from "../api/backend";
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

/** Champs absents d'un ancien gestionnaire, ou des dernières données gardées avant la 1.5.2. */
const OLDER = { admin: false, created: [], toReview: [], reviewed: [], lost: [] };

export function reloadTrophies() {
  // Une réponse plus ancienne arrivée en retard n'écrase pas la dernière.
  const mine = ++asked;
  backend
    .trophiesView()
    .then((view) => {
      if (mine !== asked) return;
      publish({ view: { ...view, data: view.data && { ...OLDER, ...view.data } }, error: null });
      // Le gestionnaire seul a été coupé : la demande gardée repart (sinon : au retour en ligne).
      if (!view.offline && [...view.waiting, ...view.waitingProposals].some((w) => !w.error)) backend.shotsSend().catch(() => undefined);
    })
    .catch((e) => mine === asked && publish({ ...store, error: errorMessage(e) }));
}

function subscribe(reader: () => void) {
  readers.add(reader);
  if (!stop) {
    const off = listen("trophies-changed", reloadTrophies);
    const timer = window.setInterval(reloadTrophies, REFRESH_MS);
    window.addEventListener(REFRESH_EVENT, reloadTrophies);
    stop = () => {
      void off.then((f) => f());
      window.clearInterval(timer);
      window.removeEventListener(REFRESH_EVENT, reloadTrophies);
    };
    reloadTrophies();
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

/** Trophées proposés au joueur, de tous les jeux. Archivé : seulement s'il l'a ou l'avait commencé. */
export function offeredTrophies(view: TrophiesView | null): Trophy[] {
  const data = view?.data;
  return data ? data.trophies.filter((t) => !t.archived || data.mine[t.id]) : [];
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
    if (s) return { ...known, refused: undefined, pending: { ...s, video: undefined, videoComing: !!s.video, sentAt: 0 }, file: s.file, local: { key: w.key, error: w.error } };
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

/** Demandes qui attendent la réponse de ce compte sur ses créations : la pastille. */
export function myReviews(view: TrophiesView | null) {
  const data = view?.data;
  return data ? data.toReview.filter((r) => data.created.includes(r.trophy)) : [];
}

/** Proposition du joueur en attente ou refusée. `local` : pas encore reçue par le serveur ; `sent` : une version y est déjà. */
export type MyProposal = Pick<TrophyProposal, "id" | "trophy" | "rom" | "game" | "title" | "description" | "steps" | "rank" | "status" | "message" | "by" | "seen"> & {
  sent: boolean;
  local?: { error: string | null };
};

export function myProposals(view: TrophiesView): MyProposal[] {
  const sent = (view.data?.proposals ?? []).filter((p) => p.status !== "published");
  const local = view.waitingProposals.map((p) => ({ ...p, status: "pending" as const, sent: sent.some((s) => s.id === p.id), local: { error: p.error } }));
  return [...local, ...sent.filter((s) => !local.some((l) => l.id === s.id)).map((s) => ({ ...s, sent: true }))];
}
