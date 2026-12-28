import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { play as playSound } from "../sounds";
import {
  AppError,
  GAME_STARTED_EVENT,
  GAME_STOPPED_EVENT,
  GameStopped,
  backend,
  INSTALL_FINISHED_EVENT,
  INSTALL_PROGRESS_EVENT,
  InstallFinished,
  InstalledGame,
  InstallProgress,
  SaveChoice,
  CodChoice,
} from "../api/backend";
import { nextProgress, ShownProgress } from "../progress";

/** Opération en cours sur un jeu installé, qui empêche de le lancer. */
export type BusyKind = "uninstall" | "move";

export interface InstallsState {
  installRoot: string | null;
  installed: Map<number, InstalledGame>;
  progress: Map<number, ShownProgress>;
  /** Dernière erreur d'installation par jeu (effacée au prochain essai). */
  errors: Map<number, AppError>;
  reload: () => Promise<void>;
  start: (romId: number, dest?: string, proton?: string | null, withEmulator?: boolean, emulator?: string | null, recomp?: string | null) => Promise<void>;
  /** Relance la dernière installation demandée pour ce jeu, avec les mêmes choix. */
  retry: (romId: number) => Promise<void>;
  /** Dernier jeu dont l'installation vient de se terminer (un nouvel objet à chaque fois). */
  ready: InstalledGame | null;
  setInstalled: (game: InstalledGame) => void;
  remove: (romId: number) => void;
  /** Désinstallations et déplacements en cours. */
  busy: Map<number, BusyKind>;
  setBusy: (romId: number, kind: BusyKind | null) => void;
  /** Jeux en cours (id → heure de lancement, ms). */
  running: Map<number, number>;
  /** Dernière session terminée par jeu. */
  lastSession: Map<number, GameStopped>;
  play: (romId: number, saveChoice?: SaveChoice, cod?: CodChoice | null, menu?: boolean, program?: string | null) => Promise<string | null>;
}

/** État des installations, tenu à jour par les événements du Rust. */
export function useInstalls(onAuthError: (e: unknown) => Promise<string>): InstallsState {
  const [installRoot, setInstallRoot] = useState<string | null>(null);
  const [installed, setInstalledMap] = useState(new Map<number, InstalledGame>());
  const [progress, setProgress] = useState(new Map<number, ShownProgress>());
  const [errors, setErrors] = useState(new Map<number, AppError>());
  const [running, setRunning] = useState(new Map<number, number>());
  const [lastSession, setLastSession] = useState(new Map<number, GameStopped>());
  const [ready, setReady] = useState<InstalledGame | null>(null);
  const lastStart = useRef(new Map<number, Parameters<InstallsState["start"]>>());
  const [busy, setBusyMap] = useState(new Map<number, BusyKind>());

  const reload = useCallback(async () => {
    const [info, runningIds] = await Promise.all([backend.installInfo(), backend.runningGames()]);
    setRunning((r) => new Map(runningIds.map((id) => [id, r.get(id) ?? Date.now()])));
    setInstallRoot(info.installRoot);
    setInstalledMap(new Map(info.games.map((g) => [g.romId, g])));
    setProgress((p) => {
      const next = new Map(p);
      for (const id of info.active) if (!next.has(id)) next.set(id, nextProgress(undefined, { romId: id, phase: "prepare", done: 0, total: 0 }));
      const queue = info.queue ?? [];
      queue.forEach((q, i) => next.set(q.romId, nextProgress(next.get(q.romId), { romId: q.romId, phase: q.paused ? "paused" : "queued", done: i + 1, total: queue.length })));
      return next;
    });
  }, []);

  useEffect(() => {
    reload();
    const subs = [
      listen<number>(GAME_STARTED_EVENT, ({ payload }) => {
        playSound("LancementGame");
        setRunning((r) => new Map(r).set(payload, Date.now()));
      }),
      listen<GameStopped>(GAME_STOPPED_EVENT, ({ payload }) => {
        setRunning((r) => {
          const next = new Map(r);
          next.delete(payload.romId);
          return next;
        });
        setLastSession((m) => new Map(m).set(payload.romId, payload));
        const game = payload.game;
        if (game) setInstalledMap((m) => new Map(m).set(game.romId, game));
      }),
      listen<InstallProgress>(INSTALL_PROGRESS_EVENT, ({ payload }) =>
        setProgress((p) => new Map(p).set(payload.romId, nextProgress(p.get(payload.romId), payload))),
      ),
      listen<InstallFinished>(INSTALL_FINISHED_EVENT, async ({ payload }) => {
        setProgress((p) => {
          const next = new Map(p);
          next.delete(payload.romId);
          return next;
        });
        if (payload.outcome) {
          const game = payload.outcome.game;
          playSound("DownloadEnd");
          setInstalledMap((m) => new Map(m).set(game.romId, game));
          // Runtime partagé : ses autres jeux ont peut-être changé de version.
          if (game.shared) await reload();
          if (payload.outcome.status === "installed") setReady({ ...game });
        } else if (payload.error && payload.error.code !== "cancelled") {
          await onAuthError(payload.error); // joue aussi le son d'erreur
          const err = payload.error;
          setErrors((m) => new Map(m).set(payload.romId, err));
        }
      }),
    ];
    return () => subs.forEach((s) => s.then((f) => f()));
  }, [reload, onAuthError]);

  const start = useCallback(
    async (romId: number, dest?: string, proton?: string | null, withEmulator = false, emulator?: string | null, recomp?: string | null) => {
      lastStart.current.set(romId, [romId, dest, proton, withEmulator, emulator, recomp]);
      setErrors((m) => {
        const next = new Map(m);
        next.delete(romId);
        return next;
      });
      setProgress((p) => new Map(p).set(romId, nextProgress(undefined, { romId, phase: "prepare", done: 0, total: 0 })));
      try {
        await backend.installGame(romId, dest, proton, withEmulator, emulator, recomp);
      } catch (e) {
        setProgress((p) => {
          const next = new Map(p);
          next.delete(romId);
          return next;
        });
        await onAuthError(e);
        if (typeof e === "object" && e && "code" in e) setErrors((m) => new Map(m).set(romId, e as AppError));
      }
    },
    [onAuthError],
  );

  const retry = useCallback((romId: number) => start(...(lastStart.current.get(romId) ?? [romId])), [start]);

  const setInstalled = useCallback((game: InstalledGame) => setInstalledMap((m) => new Map(m).set(game.romId, game)), []);
  const remove = useCallback(
    (romId: number) =>
      setInstalledMap((m) => {
        const next = new Map(m);
        next.delete(romId);
        return next;
      }),
    [],
  );

  const setBusy = useCallback(
    (romId: number, kind: BusyKind | null) =>
      setBusyMap((m) => {
        const next = new Map(m);
        if (kind) next.set(romId, kind);
        else next.delete(romId);
        return next;
      }),
    [],
  );

  /** Lance le jeu ; renvoie un message d'erreur ou null. */
  const play = useCallback(
    async (romId: number, saveChoice: SaveChoice = "unchanged", cod?: CodChoice | null, menu = false, program: string | null = null): Promise<string | null> => {
      try {
        await backend.playGame(romId, saveChoice, cod, menu, program);
        return null;
      } catch (e) {
        return onAuthError(e);
      }
    },
    [onAuthError],
  );

  return { installRoot, installed, progress, errors, reload, start, retry, ready, setInstalled, remove, busy, setBusy, running, lastSession, play };
}
