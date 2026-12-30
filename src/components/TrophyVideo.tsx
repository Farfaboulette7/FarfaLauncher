// Vidéo d'un trophée (src-tauri/src/videos.rs) : la choisir, suivre son envoi, la regarder.
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { open as openFiles } from "@tauri-apps/plugin-dialog";
import { backend, errorMessage, formatSize, TrophiesView, TrophyVideo } from "../api/backend";
import { LINUX } from "../audioGuard";
import { reloadTrophies } from "../hooks/useTrophies";
import { stepName } from "./TrophyReview";
import "./TrophyVideo.css";

const EXTENSIONS = ["mp4", "mkv", "webm", "mov", "m4v", "avi", "wmv", "flv"];
const POLL_MS = 2000;
const fileName = (path: string) => path.split(/[\\/]/).pop();

/** Vidéo facultative d'une demande. Rien si le serveur ne les accepte pas. */
export function VideoPicker({ view, value, onChange }: { view: TrophiesView; value: string | null; onChange: (path: string | null) => void }) {
  if (!view.data?.videos) return null;
  const pick = async () => {
    const path = await openFiles({ title: "Vidéo à proposer", filters: [{ name: "Vidéos", extensions: EXTENSIONS }] });
    if (path) onChange(path);
  };
  return (
    <div className="n-field">
      <span className="n-label">Vidéo (facultatif)</span>
      {value && <span className="trophy-video-file">{fileName(value)}</span>}
      <div className="shot-picker-actions">
        <button type="button" className="n-btn n-btn--sm" onClick={() => void pick()}>
          {value ? "Changer de vidéo" : "Ajouter une vidéo"}
        </button>
        {value && (
          <button type="button" className="n-link" onClick={() => onChange(null)}>
            Retirer
          </button>
        )}
      </div>
      <span className="n-hint">
        {value
          ? "Dès votre demande, elle part sur la chaîne YouTube des trophées. Elle n'y est pas répertoriée : il faut le lien pour la voir. Laissez le fichier à sa place jusqu'à la fin de l'envoi."
          : "12 heures au plus. La capture reste obligatoire : c'est elle qu'on voit dans le cadre."}
      </span>
    </div>
  );
}

/** Bouton qui ouvre la vidéo dans le launcher. Sous Linux, dans le navigateur : WebKitGTK n'y a pas toujours de quoi lire le son de YouTube, la fenêtre reste noire. */
export function VideoButton({ id, label = "Voir la vidéo" }: { id?: string; label?: string }) {
  const [playing, setPlaying] = useState(false);
  const [error, setError] = useState<string | null>(null);
  if (!id) return null;
  return (
    <div>
      <button className="n-btn n-btn--sm" onClick={() => (LINUX ? void backend.videoOpen(id).catch((e) => setError(errorMessage(e))) : setPlaying(true))}>
        {label}
      </button>
      {error && <p className="n-alert">{error}</p>}
      {playing && <Player id={id} onClose={() => setPlaying(false)} />}
    </div>
  );
}

function Player({ id, onClose }: { id: string; onClose: () => void }) {
  const [page, setPage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    backend
      .videoPage(id)
      .then(setPage)
      .catch((e) => setError(errorMessage(e)));
  }, [id]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  return createPortal(
    <div className="lightbox trophy-player-box" role="dialog" aria-modal="true" aria-label="Vidéo" onClick={(e) => e.target === e.currentTarget && onClose()}>
      {page ? <iframe src={page} title="Vidéo" allow="autoplay; encrypted-media; fullscreen; picture-in-picture" allowFullScreen /> : !error && <span className="n-spinner" />}
      {error && <p className="n-alert">{error}</p>}
      <div className="shot-picker-actions">
        <button className="n-btn n-btn--sm" autoFocus onClick={onClose}>
          Fermer
        </button>
        <button className="n-btn n-btn--sm" onClick={() => backend.videoOpen(id).then(onClose, (e) => setError(errorMessage(e)))}>
          Ouvrir dans le navigateur
        </button>
      </div>
    </div>,
    document.body,
  );
}

/** Vidéos du joueur en route vers YouTube. `trophy` : seulement celles de ce trophée. */
export function VideoUploads({ view, trophy }: { view: TrophiesView; trophy?: string }) {
  const [videos, setVideos] = useState(view.videos);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => setVideos(view.videos), [view.videos]);
  const waiting = videos.length > 0;
  useEffect(() => {
    if (!waiting) return;
    const load = () => backend.trophyVideos().then(setVideos, () => undefined);
    void load(); // la dernière lecture des trophées peut dater de 2 min
    const timer = window.setInterval(load, POLL_MS);
    return () => window.clearInterval(timer);
  }, [waiting]);
  const shown = videos.filter((v) => !trophy || v.trophy === trophy);
  const act = (job: Promise<void>) => {
    setError(null);
    job.then(reloadTrophies, (e) => setError(errorMessage(e)));
  };
  if (!shown.length) return null;
  return (
    <section>
      <h3 className="lib-day-title">Vidéos en cours d'envoi</h3>
      <ul className="trophy-uploads">
        {shown.map((v) => (
          <Upload key={v.key} view={view} video={v} act={act} />
        ))}
      </ul>
      <p className="n-hint">Gardez le launcher ouvert : fermé, l'envoi s'arrête et reprend à la prochaine ouverture. Il se met aussi en pause pendant une partie.</p>
      {error && <p className="n-alert">{error}</p>}
    </section>
  );
}

function Upload({ view, video, act }: { view: TrophiesView; video: TrophyVideo; act: (job: Promise<void>) => void }) {
  const [sure, setSure] = useState(false);
  const trophy = view.data?.trophies.find((t) => t.id === video.trophy);
  const percent = video.size ? Math.floor((video.sent / video.size) * 100) : 0;
  const state = video.error ? `Arrêtée. ${video.error}` : video.video ? "Arrivée, YouTube la prépare" : video.sent ? `${percent} % (${formatSize(video.sent)} sur ${formatSize(video.size)})` : "En attente";
  return (
    <li>
      <span className="trophy-text">
        <span>{[trophy?.title, trophy && stepName(trophy, video.step)].filter(Boolean).join(", ")}</span>
        <span className="n-hint">{fileName(video.path)}</span>
        {!video.error && <progress className="trophy-progress" max={100} value={percent} aria-label="Envoi de la vidéo" />}
        <span className={video.error ? "n-alert" : "trophy-tabular"}>{state}</span>
      </span>
      <span className="shot-picker-actions">
        {video.error && (
          <button className="n-btn n-btn--sm" onClick={() => act(backend.trophyVideoRetry(video.key))}>
            Réessayer
          </button>
        )}
        <button className="n-btn n-btn--sm" disabled={view.offline} onClick={() => (sure ? act(backend.trophyVideoForget(video.key)) : setSure(true))} onBlur={() => setSure(false)}>
          {sure ? "Confirmer l'abandon" : "Abandonner la vidéo"}
        </button>
      </span>
    </li>
  );
}
