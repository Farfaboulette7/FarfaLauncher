// Demande d'un joueur à valider ou refuser : écran admin, « Mes créations » et trophée ouvert.
import { useRef, useState } from "react";
import { backend, errorMessage, Trophy, TrophyAsked, TrophyPlayer } from "../api/backend";
import { reloadTrophies, shotUrl } from "../hooks/useTrophies";
import { PlayerAvatar } from "./FriendsMenu";
import { Lightbox } from "./Lightbox";
import { localInput, Thumb } from "./ScreenshotsTab";
import { VideoButton } from "./TrophyVideo";
import "./ReportsInbox.css";
import "./Fiches.css";
import "./Trophies.css";
import "./AdminTrophiesPanel.css";

/** Lance une action ; l'erreur s'affiche en haut. Vrai si elle a réussi. */
export type Run = (job: () => Promise<unknown>) => Promise<boolean>;

/** `onFail` : relit ce qui est montré (demande remplacée entre-temps…). */
export function useRun(onFail: () => void = reloadTrophies) {
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const fail = useRef(onFail);
  fail.current = onFail;
  const run: Run = async (job) => {
    setBusy(true);
    setError(null);
    try {
      await job();
      return true;
    } catch (e) {
      setError(errorMessage(e));
      fail.current();
      return false;
    } finally {
      setBusy(false);
    }
  };
  return { run, busy, error, setError };
}

export function trophyDate(secs: number): string {
  return new Date(secs * 1000).toLocaleDateString("fr-FR", { day: "numeric", month: "long", year: "numeric" });
}

export const toInput = (secs: number) => localInput(new Date(secs * 1000).toISOString());
export const toSeconds = (local: string) => Math.floor(new Date(local).getTime() / 1000);
/** Nom d'une étape ; vide pour un trophée d'une seule étape. */
export const stepName = (t: Trophy, step: string) => (t.steps.length > 1 ? (t.steps.find((s) => s.id === step)?.text ?? "Étape retirée") : "");

export interface PendingStep {
  player: TrophyPlayer;
  trophy: Trophy;
  step: string;
  asked: TrophyAsked;
  /** Date de réussite proposée. Nouvelle photo d'une étape validée : la date déjà validée. */
  date: number;
  /** Étape déjà validée : le joueur propose une autre photo. */
  photoOnly: boolean;
}

/** `admin` : peut corriger la date ; l'auteur, non. */
export function RequestCard({ request, server, locked, run, admin }: { request: PendingStep; server: string; locked: boolean; run: Run; admin: boolean }) {
  const { player, trophy, step, asked, photoOnly } = request;
  const [message, setMessage] = useState("");
  const [date, setDate] = useState(toInput(request.date));
  const [zoom, setZoom] = useState(false);
  const url = shotUrl(server, asked.shot) ?? "";
  const decide = (accept: boolean) =>
    void run(() =>
      backend.trophyDecide(
        trophy.id,
        {
          account: player.id,
          step,
          key: asked.key ?? "",
          shot: asked.shot,
          accept,
          message,
          date: date === toInput(request.date) ? request.date : toSeconds(date),
        },
        admin,
      ),
    );
  return (
    <li className="inbox-item trophy-decide">
      <Thumb url={url} label={`Photo de ${player.username}`} onClick={() => setZoom(true)} />
      <div className="trophy-text">
        <div className="inbox-head">
          <PlayerAvatar player={player} />
          <strong>{player.username}</strong>
          {photoOnly && <span className="inbox-status">Nouvelle photo</span>}
        </div>
        <p>
          {trophy.title}
          {trophy.game && <span className="n-hint"> {trophy.game}</span>}
        </p>
        {stepName(trophy, step) && <p>Étape : {stepName(trophy, step)}</p>}
        {(trophy.updatedAt ?? 0) > asked.sentAt && <p className="n-notice">Le défi a changé depuis cette demande.</p>}
        {asked.comment && <p className="trophy-comment">{asked.comment}</p>}
        <VideoButton id={asked.video} />
        {asked.videoComing && <p className="n-notice">Une vidéo est encore en cours d'envoi. Si vous validez maintenant, elle s'ajoutera au trophée sans que vous l'ayez vue.</p>}
        {!admin && <p className="n-hint">Réussi le {trophyDate(request.date)}</p>}
        <div className="trophy-decide-fields">
          {admin && (
            <label className="n-field">
              <span className="n-label">Réussi le</span>
              <input className="n-input" type="datetime-local" value={date} disabled={locked} onChange={(e) => setDate(e.target.value)} />
            </label>
          )}
          <label className="n-field">
            <span className="n-label">Message au joueur (facultatif)</span>
            <input className="n-input" maxLength={500} value={message} disabled={locked} onChange={(e) => setMessage(e.target.value)} />
          </label>
        </div>
        <div className="fiches-toolbar">
          <button className="n-btn n-btn--sm" disabled={locked || !date} onClick={() => decide(true)}>
            Valider
          </button>
          <button className="n-btn n-btn--sm" disabled={locked || !date} onClick={() => decide(false)}>
            Refuser
          </button>
        </div>
      </div>
      {zoom && <Lightbox urls={[url]} index={0} onIndex={() => undefined} onClose={() => setZoom(false)} />}
    </li>
  );
}
