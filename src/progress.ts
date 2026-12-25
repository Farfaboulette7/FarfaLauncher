// Progression d'une installation telle que l'écran la montre : les évènements du Rust ne donnent
// que la phase en cours, on y ajoute l'étape atteinte et ce qui était affiché avant une pause.
import type { InstallPhase, InstallProgress } from "./api/backend";

export interface ShownProgress extends InstallProgress {
  /** Étape en cours, à partir de 1 : on change d'étape en passant de « télécharger » à « installer », et retour. */
  step: number;
  /** En attente ou en pause : dernière progression réelle, pour garder la barre à sa place. */
  last?: InstallProgress;
}

const DOWNLOADING: InstallPhase[] = ["prepare", "proton", "download", "verify"];

export function nextProgress(prev: ShownProgress | undefined, p: InstallProgress): ShownProgress {
  const waiting = (phase: InstallPhase) => phase === "queued" || phase === "paused";
  const active = prev && waiting(prev.phase) ? prev.last : prev;
  if (waiting(p.phase)) return { ...p, step: prev?.step ?? 1, last: active };
  const loads = DOWNLOADING.includes(p.phase);
  if (!prev || !active) return { ...p, step: loads ? 1 : 2 };
  return { ...p, step: prev.step + (DOWNLOADING.includes(active.phase) === loads ? 0 : 1) };
}

/** Part faite de la phase en cours (0 à 100) ; `null` : inconnue. En pause, celle d'avant la pause. */
export function percent(p: ShownProgress): number | null {
  const real = p.phase === "queued" || p.phase === "paused" ? p.last : p;
  return real && real.total > 0 ? Math.min(100, Math.max(0, (real.done / real.total) * 100)) : null;
}
