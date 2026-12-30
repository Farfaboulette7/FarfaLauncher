// Demande de validation d'un trophée : depuis le trophée (`RequestDialog`) ou depuis une capture
// (`ProposeDialog`). Même envoi dans les deux cas (`backend.trophyRequest`).
import { useCallback, useEffect, useState } from "react";
import { open as openFiles } from "@tauri-apps/plugin-dialog";
import { backend, errorMessage, GameShot, TrophiesView, Trophy, TrophyRequestStep } from "../api/backend";
import { useCachedImage } from "../hooks/useCachedImage";
import { myStep, openSteps } from "../hooks/useTrophies";
import { Choice } from "./Choice";
import { Dialog } from "./Dialog";
import { Preview, shotDate } from "./ScreenshotsTab";
import { Lightbox } from "./Lightbox";
import { HelpLink } from "./TrophyHelp";
import { VideoPicker } from "./TrophyVideo";
import "./Trophies.css";

const COMMENT_MAX = 500;
const SHOWN = 12;

const seconds = (s: GameShot) => Math.floor(new Date(s.date).getTime() / 1000);
const asked = (step: string, shot: GameShot, comment: string, video: string | null): TrophyRequestStep => ({ step, shot: shot.id, file: shot.id ? null : shot.file, date: seconds(shot), comment: comment.trim(), video });

/** La capture choisie, en plein écran : pour vérifier que c'est la bonne. */
function ZoomButton({ url }: { url: string | null }) {
  const [zoom, setZoom] = useState(false);
  return (
    <>
      <button type="button" className="n-btn n-btn--sm" disabled={!url} onClick={() => setZoom(true)}>
        Voir l'image
      </button>
      {zoom && url && <Lightbox urls={[url]} index={0} onIndex={() => undefined} onClose={() => setZoom(false)} />}
    </>
  );
}

/** Choix d'une capture du jeu. `mine` : seulement celles du joueur, avec import d'une image. Sinon, celle
 * choisie sur ce PC est envoyée tout de suite : l'administrateur a besoin de son identifiant. */
export function ShotPicker({ romId, mine, value, onChange }: { romId: number; mine: boolean; value: string | null; onChange: (shot: GameShot) => void }) {
  const [shots, setShots] = useState<GameShot[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [all, setAll] = useState(false);
  const load = useCallback(
    () =>
      backend.shotsList(romId).then((l) => {
        const list = l.shots.filter((s) => !mine || s.mine);
        setShots(list);
        return list;
      }),
    [romId, mine],
  );
  useEffect(() => {
    load().catch((e) => setError(errorMessage(e)));
  }, [load]);

  async function add() {
    const path = await openFiles({ title: "Image à importer", filters: [{ name: "Images", extensions: ["jpg", "jpeg", "png", "webp"] }] });
    if (!path) return;
    setBusy(true);
    setError(null);
    try {
      const [image] = await backend.shotsImport([path]);
      if (!image.shot?.file) throw image.error ?? new Error();
      const key = await backend.shotAssign(image.shot.file, romId, null);
      const list = await load();
      onChange(list.find((s) => s.file === key) ?? { ...image.shot, file: key, url: `capture:${key}` });
    } catch (e) {
      setError(errorMessage(e));
    }
    setBusy(false);
  }

  async function choose(shot: GameShot) {
    if (mine || !shot.file) return onChange(shot);
    setBusy(true);
    setError(null);
    try {
      const id = await backend.shotPublish(shot.file);
      const list = await load();
      onChange(list.find((s) => s.id === id) ?? { ...shot, id, file: null });
    } catch (e) {
      setError(errorMessage(e));
    }
    setBusy(false);
  }

  const shown = all ? shots : shots?.slice(0, SHOWN);
  return (
    <div className="shot-picker">
      {!shots && !error && <span className="n-spinner" />}
      {shots?.length === 0 && <p className="n-hint">{mine ? "Vous n'avez pas encore de capture sur ce jeu." : "Aucune capture sur ce jeu."}</p>}
      <ul>
        {shown?.map((s) => (
          <li key={s.file ?? s.id}>
            <PickThumb shot={s} chosen={s.url === value} disabled={busy} onClick={() => void choose(s)} />
          </li>
        ))}
      </ul>
      <div className="shot-picker-actions">
        {shots && !all && shots.length > SHOWN && (
          <button type="button" className="n-link" onClick={() => setAll(true)}>
            Voir les {shots.length} captures
          </button>
        )}
        {mine && (
          <button type="button" className="n-btn n-btn--sm" disabled={busy} onClick={() => void add()}>
            {busy ? "Préparation…" : "Importer une image"}
          </button>
        )}
        {!!shots?.length && <ZoomButton url={value} />}
      </div>
      {!mine && shots?.some((s) => s.file) && <p className="n-hint">{busy ? "Envoi au serveur…" : "Une de vos captures, une fois choisie, va sur le serveur, visible par tous les joueurs."}</p>}
      {error && <p className="n-alert">{error}</p>}
    </div>
  );
}

function PickThumb({ shot, chosen, disabled, onClick }: { shot: GameShot; chosen: boolean; disabled: boolean; onClick: () => void }) {
  const { src } = useCachedImage(`${shot.url}#mini`);
  return (
    <button type="button" className="shot-pick" aria-pressed={chosen} disabled={disabled} aria-label={`Capture de ${shot.username ?? "vous"}, ${shotDate(shot.date)}`} onClick={onClick}>
      {src ? <img src={src} alt="" /> : <span className="n-spinner" />}
    </button>
  );
}

/** `trophy` : dit qui lira le commentaire. */
function Comment({ trophy, value, onChange }: { trophy?: Trophy; value: string; onChange: (v: string) => void }) {
  return (
    <label className="n-field">
      <span className="n-label">Commentaire (facultatif)</span>
      <textarea className="n-input" rows={2} maxLength={COMMENT_MAX} value={value} onChange={(e) => onChange(e.target.value)} />
      <span className="n-hint">{trophy?.origin === "player" ? "Lu seulement par vous, l'auteur du trophée et les administrateurs." : "Lu seulement par vous et les administrateurs."}</span>
    </label>
  );
}

/** Étapes à demander, chacune avec sa capture. Trophée déjà obtenu : changement de photo. */
export function RequestDialog({ view, trophy, onClose }: { view: TrophiesView; trophy: Trophy; onClose: () => void }) {
  const obtained = !!view.data?.mine[trophy.id]?.obtained;
  const steps = obtained ? trophy.steps : openSteps(view, trophy);
  const single = trophy.steps.length === 1;
  const [checked, setChecked] = useState<string[]>(steps.length === 1 ? [steps[0].id] : []);
  const [shots, setShots] = useState<Record<string, GameShot>>({});
  const [comments, setComments] = useState<Record<string, string>>({});
  const [videos, setVideos] = useState<Record<string, string | null>>({});
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const missing = checked.filter((id) => !shots[id]).length;

  function send() {
    setBusy(true);
    backend
      .trophyRequest(trophy.id, checked.map((id) => asked(id, shots[id], comments[id] ?? "", videos[id] ?? null)))
      .then(onClose)
      .catch((e) => {
        setError(errorMessage(e));
        setBusy(false);
      });
  }

  return (
    <Dialog
      title={obtained ? `${trophy.title} : nouvelle photo` : trophy.title}
      className="trophy-request"
      onClose={onClose}
      actions={
        <>
          <button className="n-btn" onClick={onClose}>
            Annuler
          </button>
          <button className="n-btn" disabled={busy || !checked.length || missing > 0} onClick={send}>
            Demander la validation
          </button>
        </>
      }
    >
      <p>
        {obtained
          ? "La nouvelle photo doit être validée. L'ancienne reste affichée en attendant."
          : single
            ? "Choisissez la capture qui montre votre réussite."
            : "Cochez ce que vous avez réussi, avec une capture pour chaque étape."}{" "}
        Les captures choisies vont sur le serveur, visibles par tous les joueurs.
      </p>
      <ul className="trophy-steps">
        {steps.map((s) => {
          const on = checked.includes(s.id);
          return (
            <li key={s.id} className="trophy-ask">
              {!single && (
                <label className="n-check">
                  <input type="checkbox" checked={on} onChange={() => setChecked(on ? checked.filter((c) => c !== s.id) : [...checked, s.id])} />
                  <span>{s.text}</span>
                </label>
              )}
              {on && (
                <>
                  {myStep(view, trophy, s.id).pending && <p className="n-notice">Une demande attend déjà : celle-ci la remplacera.</p>}
                  <ShotPicker romId={trophy.rom} mine value={shots[s.id]?.url ?? null} onChange={(shot) => setShots((all) => ({ ...all, [s.id]: shot }))} />
                  <VideoPicker view={view} value={videos[s.id] ?? null} onChange={(path) => setVideos((all) => ({ ...all, [s.id]: path }))} />
                  <Comment trophy={trophy} value={comments[s.id] ?? ""} onChange={(v) => setComments({ ...comments, [s.id]: v })} />
                </>
              )}
            </li>
          );
        })}
      </ul>
      {missing > 0 && <p className="n-hint">{missing > 1 ? `Il manque ${missing} captures.` : "Il manque une capture."}</p>}
      {error && <p className="n-alert">{error}</p>}
      <HelpLink at={obtained ? "photo" : "obtenir"} />
    </Dialog>
  );
}

/** « Proposer pour un trophée » : la capture est déjà choisie, reste le trophée et l'étape. */
export function ProposeDialog({ view, romId, shot, onClose }: { view: TrophiesView; romId: number; shot: GameShot; onClose: () => void }) {
  const trophies = (view.data?.trophies ?? []).filter((t) => t.rom === romId && openSteps(view, t).length > 0);
  const [trophyId, setTrophyId] = useState(trophies.length === 1 ? trophies[0].id : null);
  const [stepId, setStepId] = useState<string | null>(null);
  const [comment, setComment] = useState("");
  const [video, setVideo] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [sent, setSent] = useState(false);
  const trophy = trophies.find((t) => t.id === trophyId);
  const steps = trophy ? openSteps(view, trophy) : [];
  const step = steps.length === 1 ? steps[0].id : stepId;
  const waiting = !!trophy && !!step && !!myStep(view, trophy, step).pending;

  function send() {
    if (!trophy || !step) return;
    setBusy(true);
    backend
      .trophyRequest(trophy.id, [asked(step, shot, comment, video)])
      .then(() => setSent(true))
      .catch((e) => {
        setError(errorMessage(e));
        setBusy(false);
      });
  }

  if (sent) {
    return (
      <Dialog
        title="Demande enregistrée"
        onClose={onClose}
        actions={
          <button className="n-btn" onClick={onClose}>
            Fermer
          </button>
        }
      >
        <p>Vous la retrouverez dans l'onglet Trophées, partie « Mes trophées », avec la réponse.</p>
      </Dialog>
    );
  }
  return (
    <Dialog
      title="Proposer pour un trophée"
      className="trophy-request"
      onClose={onClose}
      actions={
        <>
          <button className="n-btn" onClick={onClose}>
            Annuler
          </button>
          <button className="n-btn" disabled={busy || !step} onClick={send}>
            {waiting ? "Remplacer la demande" : "Demander la validation"}
          </button>
        </>
      }
    >
      <Preview url={shot.url} />
      {shot.file && <p className="n-hint">Elle ira sur le serveur, visible par tous les joueurs.</p>}
      <div className="shot-picker-actions">
        <ZoomButton url={shot.url} />
      </div>
      {trophies.length > 1 ? (
        <Choice
          value={trophyId ?? ""}
          placeholder="Choisir le trophée"
          options={trophies.map((t) => ({ value: t.id, label: t.title }))}
          onChange={(v) => {
            setTrophyId(v);
            setStepId(null);
          }}
        />
      ) : (
        <p>{trophy?.title}</p>
      )}
      {trophy && trophy.steps.length > 1 && (
        <fieldset className="trophy-choice">
          <legend className="n-label">Étape</legend>
          <ul className="choice-list">
            {steps.map((s) => (
              <li key={s.id}>
                <label>
                  <input type="radio" name="step" checked={s.id === step} onChange={() => setStepId(s.id)} />
                  {s.text}
                </label>
              </li>
            ))}
          </ul>
        </fieldset>
      )}
      {waiting && <p className="n-notice">Une demande attend déjà : cette photo remplacera l'autre.</p>}
      <VideoPicker view={view} value={video} onChange={setVideo} />
      <Comment trophy={trophy} value={comment} onChange={setComment} />
      {error && <p className="n-alert">{error}</p>}
      <HelpLink at="obtenir" />
    </Dialog>
  );
}
