// Trophées : l'album souvenir. Un défi réussi porte la photo du moment (une capture de RomM) ;
// sinon, l'icône par défaut. Rien à voir avec l'onglet « Succès » (RetroAchievements).
// - `GameTrophies` : onglet Trophées d'un jeu (celui de la bibliothèque : `TrophiesTab.tsx`) ;
// - `TrophyDialog` : un trophée ouvert (étapes, photos, qui l'a) ;
// - `TrophyNews` : rappel des décisions reçues et des demandes à valider.
// Textes des joueurs et des administrateurs : toujours du texte, jamais du HTML.
import { PointerEvent, ReactNode, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { backend, errorMessage, TrophiesView, Trophy, TrophyDisplay, TrophyObtained, TrophyPlayer, TrophyRank, TrophyReview } from "../api/backend";
import { useCachedImage } from "../hooks/useCachedImage";
import { decidedAt, lastDecision, MyStep, myProposals, myReviews, myStep, offeredTrophies, openSteps, shotUrl, useTrophies } from "../hooks/useTrophies";
import { Dialog } from "./Dialog";
import { PlayerAvatar } from "./FriendsMenu";
import { Lightbox } from "./Lightbox";
import { NewTrophyButton, TrophyFormDialog } from "./TrophyForm";
import { RankTag } from "./TrophyRank";
import { RequestDialog } from "./TrophyRequest";
import { PendingStep, RequestCard, trophyDate, useRun } from "./TrophyReview";
import { VideoButton, VideoUploads } from "./TrophyVideo";
import "./Trophies.css";

/** La coupe en tirets, posés un par un : angles nets, et un vide partout où deux lignes de la coupe se touchent
 *  (`strokeDasharray` les superpose). */
const DASHES =
  "M14 8.9 14 7 15.9 7 M17.6 7 20.7 7 M22.4 7 25.6 7 M27.3 7 30.4 7 M32.1 7 34 7 34 8.9 M34 10.6 34 14.4 M34 16.1 34 18 33 19.6 M32.1 21.1 29.9 24.9 M29 26.4 28 28 24.9 28 M23.1 28 20 28 19 26.4 M18.1 24.9 15.8 21.1 M15 19.6 14 18 14 16.1 M14 14.4 14 10.6 M11.5 10 7 10 7 12.2 M7 13.8 7 16 8.6 17.4 M9.9 18.5 12.7 20.9 M36.5 10 41 10 41 12.2 M41 13.8 41 16 39.4 17.4 M38.1 18.5 35.3 20.9 M24 30.2 24 32.8 M17 36.6 17 35 18.9 35 M20.6 35 23.1 35 M24.9 35 27.4 35 M29.1 35 31 35 31 36.6 M31 38.4 31 40 29.1 40 M27.4 40 24.9 40 M23.1 40 20.6 40 M18.9 40 17 40 17 38.4 M12 43 15.4 43 M17.1 43 20.6 43 M22.3 43 25.7 43 M27.4 43 30.9 43 M32.6 43 36 43 M24 11.8 27.3 16 24 20.9 20.7 16z";

/** Coupe d'un trophée obtenu sans photo, et des titres de sections. `dashed` : la même en tirets, pas encore obtenu. */
export function TrophyIcon({ dashed }: { dashed?: boolean }) {
  return (
    <svg className="trophy-icon" viewBox="0 0 48 48" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.5">
      {dashed ? (
        <path d={DASHES} />
      ) : (
        <>
          <path d="M14 7h20v11l-6 10h-8l-6-10z M14 10H7v6l7 6 M34 10h7v6l-7 6 M24 28v7 M17 35h14v5H17z M12 43h24" />
          <path d="M24 11l4 5-4 6-4-6z" fill="currentColor" stroke="none" />
        </>
      )}
    </svg>
  );
}

const CENTER = { x: 50, y: 50, zoom: 1 };

/** Sur le cadre d'un trophée que le joueur a. Sans photo, la coupe est déjà en grand. */
const WonTag = ({ cup }: { cup: boolean }) => (
  <span className="trophy-tag">
    {cup && <TrophyIcon />}
    Obtenu
  </span>
);

/** Cadre d'un trophée : la photo recadrée, ou l'icône (pas de photo, ou image disparue de RomM). Obtenu : les équerres et
 *  l'étiquette prennent la couleur du rang ; `word` : avec son cri, si la place le permet. */
export function TrophyFrame({ url, crop = CENTER, won, tag = false, rank, word }: { url: string | null; crop?: { x: number; y: number; zoom: number }; won: boolean; tag?: boolean; rank?: TrophyRank | null; word?: boolean }) {
  // La miniature suffit, sauf si on zoome dedans.
  const { src } = useCachedImage(url && (crop.zoom > 1.2 ? url : `${url}#mini`));
  const at = `${crop.x}% ${crop.y}%`;
  return (
    <span className={`trophy-frame${won ? " is-won" : ""}`} data-rank={(won && rank) || undefined}>
      <span className="trophy-photo">
        {src ? <img src={src} alt="" draggable={false} style={{ objectPosition: at, transformOrigin: at, transform: `scale(${crop.zoom})` }} /> : <TrophyIcon dashed={!won} />}
      </span>
      {tag && <WonTag cup={!!src} />}
      <RankTag rank={rank} word={word && won} plain={!won} />
    </span>
  );
}

/** Photo et recadrage montrés pour un trophée obtenu : ceux du joueur, sinon la dernière étape. */
function shownPhoto(o: TrophyObtained): { shot: number | null; crop?: TrophyDisplay } {
  const chosen = o.display && o.steps.find((s) => s.step === o.display!.step && s.shot);
  if (chosen) return { shot: chosen.shot, crop: o.display! };
  return { shot: [...o.steps].reverse().find((s) => s.shot)?.shot ?? null };
}

function ObtainedFrame({ view, obtained, tag, word }: { view: TrophiesView; obtained: TrophyObtained; tag?: boolean; word?: boolean }) {
  const { shot, crop } = shownPhoto(obtained);
  const rank = view.data!.trophies.find((t) => t.id === obtained.trophy)?.rank;
  return <TrophyFrame url={shotUrl(view.server, shot)} crop={crop} won tag={tag} rank={rank} word={word} />;
}

export type Opened = { trophy: string; player?: number } | null;

export const playerOf = (view: TrophiesView, id: number): TrophyPlayer => view.data?.players.find((p) => p.id === id) ?? { id, username: "Joueur supprimé", avatar: false };

/** Le pseudo, au milieu d'une phrase. */
const inline = (view: TrophiesView, id: number): string => view.data?.players.find((p) => p.id === id)?.username ?? "un joueur supprimé";

/** Auteur d'un trophée venu d'un joueur ; sinon rien. */
const proposedBy = (view: TrophiesView, t: Trophy) => (t.origin === "player" && t.author ? `Proposé par ${inline(view, t.author)}` : null);

/** « Obtenu par 2 joueurs sur 6 ». */
function rarity(won: number, accounts?: number): string {
  if (!won) return "Personne ne l'a encore obtenu";
  return `Obtenu par ${won} joueur${won > 1 ? "s" : ""}${accounts ? ` sur ${accounts}` : ""}`;
}

/** Demande à valider, avec son trophée et son joueur. */
export function requestOf(view: TrophiesView, r: TrophyReview): PendingStep[] {
  const trophy = view.data!.trophies.find((t) => t.id === r.trophy);
  return trophy ? [{ player: playerOf(view, r.account), trophy, step: r.step, asked: r, date: r.at ?? r.date, photoOnly: r.at !== null }] : [];
}

/** Message quand il n'y a rien à montrer ; `null` : les trophées sont là. */
export function Status({ view, error }: { view: TrophiesView | null; error: string | null }) {
  if (view?.data) return view.offline ? <p className="n-notice">Serveur injoignable : derniers trophées connus. Vos demandes partiront à son retour.</p> : null;
  if (view) return <p className="lib-empty">Les trophées sont indisponibles : le serveur ne répond pas.</p>;
  if (error) return <p className="n-alert">{error}</p>;
  return (
    <p className="lib-empty">
      <span className="n-spinner" /> Chargement des trophées…
    </p>
  );
}

export function OpenedTrophy({ view, opened, onClose }: { view: TrophiesView; opened: Opened; onClose: () => void }) {
  const trophy = view.data?.trophies.find((t) => t.id === opened?.trophy);
  // Au niveau de la page : dans un onglet, le panneau du jeu la couperait.
  return opened && trophy ? createPortal(<TrophyDialog key={trophy.id} view={view} trophy={trophy} player={opened.player} onClose={onClose} />, document.body) : null;
}

/** Le cadre, le titre et la description. Le reste (dates, qui l'a, où en est la demande) est dans le trophée ouvert. */
export function TrophyCard({ view, trophy, onClick }: { view: TrophiesView; trophy: Trophy; onClick: () => void }) {
  const mine = view.data!.obtained.find((o) => o.trophy === trophy.id && o.account === view.data!.me);
  return (
    <button className="trophy-card" onClick={onClick}>
      {mine ? <ObtainedFrame view={view} obtained={mine} tag word /> : <TrophyFrame url={null} won={false} rank={trophy.rank} />}
      <span className="trophy-text">
        <strong className="trophy-title" title={trophy.title}>
          {trophy.title}
        </strong>
        <span className="trophy-desc">{trophy.description}</span>
      </span>
    </button>
  );
}

/** Petite carte d'un trophée obtenu : la photo, qui l'a (`named`) ou de quel jeu il vient, la date. */
export function WonBy({ view, obtained, trophy, named, onClick }: { view: TrophiesView; obtained: TrophyObtained; trophy: Trophy; named?: boolean; onClick: () => void }) {
  return (
    <button className="trophy-won" onClick={onClick}>
      <ObtainedFrame view={view} obtained={obtained} tag />
      <strong className="trophy-title" title={trophy.title}>
        {trophy.title}
      </strong>
      {named ? (
        <span className="trophy-by">
          <PlayerAvatar player={playerOf(view, obtained.account)} />
          {playerOf(view, obtained.account).username}
        </span>
      ) : (
        <span>{trophy.game}</span>
      )}
      <span className="n-hint trophy-date">{trophyDate(obtained.at)}</span>
    </button>
  );
}

export function TrophyGrid({ view, trophies, open }: { view: TrophiesView; trophies: Trophy[]; open: (o: Opened) => void }) {
  return (
    <ul className="trophy-grid">
      {trophies.map((t) => (
        <li key={t.id}>
          <TrophyCard view={view} trophy={t} onClick={() => open({ trophy: t.id })} />
        </li>
      ))}
    </ul>
  );
}

/** Onglet Trophées d'un jeu : ceux que le joueur a, puis ceux qui lui restent à débloquer. */
export function GameTrophies({ romId, name }: { romId: number; name: string }) {
  const { view, error } = useTrophies();
  const [opened, setOpened] = useState<Opened>(null);
  const won = (t: Trophy) => Number(!!view?.data?.mine[t.id]?.obtained);
  const trophies = offeredTrophies(view)
    .filter((t) => t.rom === romId)
    .sort((a, b) => won(b) - won(a));
  return (
    <div className="trophies">
      <Status view={view} error={error} />
      {view?.data && (
        <>
          {trophies.length === 0 && <p>Aucun trophée sur ce jeu pour l'instant.</p>}
          <div className="fiches-toolbar">
            <NewTrophyButton view={view} game={{ rom: romId, name }} />
          </div>
          {trophies.length > 0 && <TrophyGrid view={view} trophies={trophies} open={setOpened} />}
        </>
      )}
      {view && <OpenedTrophy view={view} opened={opened} onClose={() => setOpened(null)} />}
    </div>
  );
}

// ---------------------------------------------------------------- trophée ouvert

const STATES: Record<string, string> = { valid: "Validée", pending: "Pré-validé", refused: "Refusée" };

/** Album d'un trophée : ma progression, ou les photos d'un autre joueur qui l'a. */
function TrophyDialog({ view, trophy, player, onClose }: { view: TrophiesView; trophy: Trophy; player?: number; onClose: () => void }) {
  const me = view.data!.me;
  const [who, setWho] = useState(player ?? me);
  const [asking, setAsking] = useState(false);
  const [framing, setFraming] = useState(false);
  const [zoomed, setZoomed] = useState<string | null>(null);
  const [editing, setEditing] = useState(false);
  const [archiving, setArchiving] = useState(false);
  const { run, busy, error, setError } = useRun();
  const admin = view.data!.admin;
  // Un administrateur gère tout ; un joueur, seulement les trophées qu'il a créés.
  const manages = admin || view.data!.created.includes(trophy.id);
  const requests = manages ? view.data!.toReview.filter((r) => r.trophy === trophy.id).flatMap((r) => requestOf(view, r)) : [];
  const edit = myProposals(view).find((p) => p.trophy === trophy.id);
  const locked = busy || view.offline;
  const restorable = admin || trophy.archivedBy !== "admin";
  const winners = view.data!.obtained.filter((o) => o.trophy === trophy.id);
  const obtained = winners.find((o) => o.account === who);
  const single = trophy.steps.length === 1;
  const mine = who === me;

  const steps = trophy.steps.map((s) => {
    const own: MyStep = mine ? myStep(view, trophy, s.id) : {};
    const won = obtained?.steps.find((x) => x.step === s.id);
    const url = shotUrl(view.server, won?.shot ?? own.valid?.shot);
    const newUrl = own.pending ? (own.file ? `capture:${own.file}` : shotUrl(view.server, own.pending.shot)) : null;
    return { ...s, own, video: won?.video ?? own.valid?.video, at: won?.at ?? own.valid?.at, comment: own.valid?.comment, by: own.valid?.by && inline(view, own.valid.by), refusedBy: own.refused?.by && inline(view, own.refused.by), url, newUrl };
  });
  const urls = steps.flatMap((s) => [s.url, s.newUrl]).filter((u): u is string => !!u);
  const errors = view.waiting.filter((w) => mine && w.trophy === trophy.id && w.error);
  const canAsk = mine && (!!obtained || openSteps(view, trophy).length > 0);

  return (
    <Dialog
      title={trophy.title}
      className="trophy-dialog"
      onClose={onClose}
      actions={
        <>
          {manages && !trophy.archived && (
            <button className="n-btn" onClick={() => setEditing(true)}>
              Modifier
            </button>
          )}
          {manages && (!trophy.archived || restorable) && (
            <button className="n-btn" disabled={locked} onClick={() => (trophy.archived ? void run(() => backend.trophyArchive(trophy.id, false, admin)) : setArchiving(true))}>
              {trophy.archived ? "Remettre en service" : "Archiver"}
            </button>
          )}
          {mine && obtained?.steps.some((s) => s.shot) && (
            <button className="n-btn" disabled={view.offline} onClick={() => setFraming(true)}>
              Régler le cadre
            </button>
          )}
          {canAsk && (
            <button className="n-btn" onClick={() => setAsking(true)}>
              {obtained ? (!obtained.steps.some((s) => s.shot) ? "Ajouter une photo" : single ? "Changer la photo" : "Changer une photo") : "Demander la validation"}
            </button>
          )}
          <button className="n-btn" onClick={onClose}>
            Fermer
          </button>
        </>
      }
    >
      <div className="trophy-head">
        {!obtained ? (
          <TrophyFrame url={null} won={false} rank={trophy.rank} />
        ) : single && steps[0].url ? (
          <AlbumPhoto url={steps[0].url} label="Voir la photo en grand" onClick={setZoomed} frame={<ObtainedFrame view={view} obtained={obtained} word />} />
        ) : (
          <ObtainedFrame view={view} obtained={obtained} word />
        )}
        <div className="trophy-text">
          <p className="n-hint">{trophy.game}</p>
          {trophy.description && <p className="trophy-full">{trophy.description}</p>}
          {obtained && (
            <p>
              {mine ? "Obtenu" : `Obtenu par ${playerOf(view, who).username}`} le {trophyDate(obtained.at)}
              {single && steps[0].by && `, validé par ${steps[0].by}`}
            </p>
          )}
          <p className="n-hint">{rarity(winners.length, view.data!.accounts)}</p>
          {proposedBy(view, trophy) && <p className="n-hint">{proposedBy(view, trophy)}</p>}
          {trophy.archived && <p className="n-hint">Ce trophée n'est plus proposé.{manages && !restorable && " Un administrateur l'a archivé : lui seul peut le remettre."}</p>}
        </div>
      </div>

      {edit && !trophy.archived && (
        <p className="n-notice">
          {edit.local?.error ? `Modification non envoyée. ${edit.local.error}` : edit.status === "refused" ? `Modification refusée. ${edit.message || ""}` : "Modification en attente : tout le monde voit encore cette version."}
        </p>
      )}
      {manages && view.offline && <p className="n-hint">Valider, refuser et archiver demandent une connexion au serveur.</p>}
      {requests.length > 0 && (
        <section className="trophy-admin">
          <h3 className="n-section-title">À valider</h3>
          <ul className="inbox-list">
            {requests.map((r) => (
              <RequestCard key={`${r.player.id}-${r.asked.key}-${r.step}`} request={r} server={view.server} locked={locked} run={run} admin={admin} />
            ))}
          </ul>
        </section>
      )}

      {errors.map((w) => (
        <div key={w.key} className="n-alert trophy-unsent">
          <span>Demande non envoyée. {w.error}</span>
          <button className="n-link" onClick={() => backend.trophyRequestForget(w.key).catch((e) => setError(errorMessage(e)))}>
            Oublier cette demande
          </button>
        </div>
      ))}

      {mine && <VideoUploads view={view} trophy={trophy.id} />}

      <ol className="trophy-album">
        {steps.map((s) => (
          <StepRow key={s.id} step={s} single={single} onOpen={setZoomed} />
        ))}
      </ol>

      {winners.length > 0 && (
        <section>
          <h3 className="n-section-title">Obtenu par</h3>
          <div className="trophy-players">
            {winners.map((w) => (
              <button key={w.account} className="n-btn n-btn--sm trophy-player" aria-pressed={w.account === who} onClick={() => setWho(w.account === who ? me : w.account)}>
                <PlayerAvatar player={playerOf(view, w.account)} />
                {playerOf(view, w.account).username}
              </button>
            ))}
          </div>
        </section>
      )}
      {error && <p className="n-alert">{error}</p>}

      {createPortal(
        <>
          {asking && <RequestDialog view={view} trophy={trophy} onClose={() => setAsking(false)} />}
          {editing && <TrophyFormDialog view={view} trophy={trophy} onClose={() => setEditing(false)} />}
          {archiving && (
            <Dialog
              title="Archiver le trophée"
              onClose={() => setArchiving(false)}
              actions={
                <>
                  <button className="n-btn" onClick={() => setArchiving(false)}>
                    Annuler
                  </button>
                  <button
                    className="n-btn"
                    disabled={locked}
                    onClick={() => {
                      setArchiving(false);
                      void run(() => backend.trophyArchive(trophy.id, true, admin));
                    }}
                  >
                    Archiver
                  </button>
                </>
              }
            >
              <p>« {trophy.title} » ne sera plus proposé. Ceux qui l'ont le gardent, et vous pourrez le remettre en service.</p>
            </Dialog>
          )}
          {framing && obtained && <FrameDialog view={view} trophy={trophy} obtained={obtained} onClose={() => setFraming(false)} />}
        </>,
        document.body,
      )}
      {zoomed && <Lightbox urls={urls} index={Math.max(0, urls.indexOf(zoomed))} onIndex={(i) => setZoomed(urls[i])} onClose={() => setZoomed(null)} />}
    </Dialog>
  );
}

interface AlbumStep {
  text: string;
  own: MyStep;
  at?: number;
  comment?: string;
  video?: string;
  /** Qui a validé, qui a refusé (le joueur ouvert, c'est soi). */
  by?: string | number;
  refusedBy?: string | number;
  url: string | null;
  newUrl: string | null;
}

function StepRow({ step, single, onOpen }: { step: AlbumStep; single: boolean; onOpen: (url: string) => void }) {
  const { own } = step;
  const state = own.pending ? "pending" : own.refused ? "refused" : step.at ? "valid" : null;
  const asked = own.pending ?? own.refused;
  // Une seule étape : l'en-tête montre déjà la photo et la date.
  if (single && !asked && !step.comment && !step.video && !own.valid?.message) return null;
  return (
    <li>
      {!single && <span className={`trophy-mark${step.at ? " is-done" : ""}`} aria-hidden="true" />}
      <div className="trophy-text">
        {!single && <span>{step.text}</span>}
        {state && state !== "valid" && (
          <span>
            <span className={`inbox-status is-${state === "refused" ? "error" : "wait"}`}>{step.at ? `Nouvelle photo ${state === "refused" ? "refusée" : "en attente"}` : STATES[state]}</span>
            {own.local && !own.local.error && <span className="n-hint"> Elle partira au retour du serveur.</span>}
          </span>
        )}
        {step.at && !single && <span className="n-hint">{trophyDate(step.at)}{step.by && `, validée par ${step.by}`}</span>}
        {(step.comment || (!step.at && asked?.comment)) && <p className="trophy-comment">{step.comment || asked?.comment}</p>}
        {(own.refused?.message || own.valid?.message) && <p className="trophy-comment">Réponse : {own.refused?.message || own.valid?.message}</p>}
        <VideoButton id={step.video} />
        <VideoButton id={own.pending?.video} label={step.video ? "Voir la nouvelle vidéo" : "Voir la vidéo"} />
        {step.refusedBy && <p className="n-hint">Refusée par {step.refusedBy}</p>}
      </div>
      {step.url && !(single && step.at) && <AlbumPhoto url={step.url} label="Voir la photo en grand" onClick={onOpen} />}
      {step.newUrl && <AlbumPhoto url={step.newUrl} label="Voir la photo en attente" onClick={onOpen} />}
    </li>
  );
}

/** Photo d'une étape, dans son cadre s'il est donné ; disparue de RomM : le cadre seul, sans erreur. */
function AlbumPhoto({ url, label, onClick, frame }: { url: string; label: string; onClick: (url: string) => void; frame?: ReactNode }) {
  const { src } = useCachedImage(url);
  if (!src) return frame ?? null;
  return (
    <button className="trophy-print" aria-label={label} onClick={() => onClick(url)}>
      {frame ?? <img src={src} alt="" />}
    </button>
  );
}

/** Choix de la photo du cadre, puis sa position et son zoom : boutons (manette) ou glisser. */
function FrameDialog({ view, trophy, obtained, onClose }: { view: TrophiesView; trophy: Trophy; obtained: TrophyObtained; onClose: () => void }) {
  const photos = obtained.steps.filter((s) => s.shot);
  const [crop, setCrop] = useState<TrophyDisplay>(() =>
    obtained.display && photos.some((p) => p.step === obtained.display!.step) ? obtained.display : { step: photos[photos.length - 1].step, ...CENTER },
  );
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const drag = useRef<{ x: number; y: number } | null>(null);
  const shot = photos.find((p) => p.step === crop.step)?.shot;
  const within = (v: number, min: number, max: number) => Math.min(max, Math.max(min, v));
  const move = (dx: number, dy: number, dz = 0) => setCrop((c) => ({ ...c, x: within(c.x + dx, 0, 100), y: within(c.y + dy, 0, 100), zoom: within(c.zoom + dz, 1, 4) }));
  const onMove = (e: PointerEvent<HTMLDivElement>) => {
    if (!drag.current) return;
    const { width, height } = e.currentTarget.getBoundingClientRect();
    move(((drag.current.x - e.clientX) / width) * 100, ((drag.current.y - e.clientY) / height) * 100);
    drag.current = { x: e.clientX, y: e.clientY };
  };
  const save = () => {
    setBusy(true);
    backend
      .trophyDisplay(trophy.id, crop)
      .then(onClose)
      .catch((e) => {
        setError(errorMessage(e));
        setBusy(false);
      });
  };
  const MOVES: [string, string, number, number, number][] = [
    ["←", "Vers la gauche", -10, 0, 0],
    ["→", "Vers la droite", 10, 0, 0],
    ["↑", "Vers le haut", 0, -10, 0],
    ["↓", "Vers le bas", 0, 10, 0],
    ["+", "Agrandir", 0, 0, 0.25],
    ["−", "Réduire", 0, 0, -0.25],
  ];

  return (
    <Dialog
      title="Régler le cadre"
      className="trophy-framing"
      onClose={onClose}
      actions={
        <>
          <button className="n-btn" onClick={onClose}>
            Annuler
          </button>
          <button className="n-btn" disabled={busy} onClick={save}>
            Enregistrer
          </button>
        </>
      }
    >
      <div
        className="trophy-stage"
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId);
          drag.current = { x: e.clientX, y: e.clientY };
        }}
        onPointerMove={onMove}
        onPointerUp={() => (drag.current = null)}
        onPointerCancel={() => (drag.current = null)}
      >
        <TrophyFrame url={shotUrl(view.server, shot)} crop={crop} won />
      </div>
      <div className="trophy-moves" role="group" aria-label="Position et zoom">
        {MOVES.map(([sign, label, dx, dy, dz]) => (
          <button key={label} className="n-btn n-icon-btn" title={label} aria-label={label} onClick={() => move(dx, dy, dz)}>
            {sign}
          </button>
        ))}
        <button className="n-btn n-btn--sm" onClick={() => setCrop({ step: crop.step, ...CENTER })}>
          Recentrer
        </button>
      </div>
      {photos.length > 1 && (
        <fieldset className="trophy-choice">
          <legend className="n-label">Photo</legend>
          <ul className="choice-list">
            {photos.map((p) => (
              <li key={p.step}>
                <label>
                  <input type="radio" name="photo" checked={p.step === crop.step} onChange={() => setCrop({ step: p.step, ...CENTER })} />
                  {trophy.steps.find((s) => s.id === p.step)?.text}
                </label>
              </li>
            ))}
          </ul>
        </fieldset>
      )}
      {error && <p className="n-alert">{error}</p>}
    </Dialog>
  );
}

// ---------------------------------------------------------------- nouvelles

/** Dernière décision vue par un compte sur ce PC (secondes). */
const seenKey = (view: TrophiesView) => `farfa.trophiesSeen|${view.server}|${view.data!.me}`;

/** Dernière réponse reçue (secondes). */
const lastAnswer = (view: TrophiesView) => Math.max(lastDecision(view.data!.mine), ...(view.data!.proposals ?? []).map((p) => p.decidedAt ?? 0), ...view.data!.lost.map((l) => l.at));
/** Dernier événement (secondes) dont le joueur peut être prévenu. */
const lastNews = (view: TrophiesView) => Math.max(lastAnswer(view), ...myReviews(view).map((r) => r.sentAt));

interface News {
  text: string;
  /** Trophée à ouvrir ; sinon, « Mes créations ». */
  trophy?: string;
}

/** Ce qui est arrivé depuis `seen` : demandes à valider d'abord, puis les réponses reçues. */
function newsSince(view: TrophiesView, seen: number): News[] {
  const { mine, trophies, lost, proposals = [], me } = view.data!;
  const titleOf = (id: string) => trophies.find((t) => t.id === id)?.title ?? "";
  const reviews = myReviews(view)
    .filter((r) => r.sentAt > seen && r.account !== me)
    .map((r) => `${playerOf(view, r.account).username} a proposé une ${r.at === null ? "capture" : "nouvelle photo"} pour votre trophée « ${titleOf(r.trophy)} »`);
  const decisions = trophies.flatMap((t) => {
    const p = mine[t.id];
    const recent = Object.values(p?.steps ?? {}).filter((s) => decidedAt(s) > seen);
    if (!recent.length) return [];
    const text = p.obtained && p.obtained.since > seen ? "Trophée obtenu" : recent.some((s) => s.refused) ? "Demande refusée" : p.obtained ? "Photo validée" : "Étape validée";
    return [{ trophy: t.id, text: `${text} : ${t.title}` }];
  });
  const answers = proposals
    .filter((p) => p.status !== "pending" && (p.decidedAt ?? 0) > seen && p.by !== me)
    .map((p) => {
      if (p.status === "refused") return { text: `${p.edit ? "Modification refusée" : "Proposition refusée"} : ${p.title}` };
      return { text: `${p.edit ? "Modification acceptée" : "Votre trophée est publié"} : ${titleOf(p.trophy ?? "") || p.title}`, trophy: p.trophy ?? undefined };
    });
  const gone = [...new Map(lost.filter((l) => l.at > seen).map((l) => [l.trophy, l.title]))].map(([id, title]) => ({ text: `Le défi « ${titleOf(id) || title} » a changé, une étape que vous aviez demandée a disparu`, trophy: id }));
  return [...[...new Set(reviews)].map((text) => ({ text })), ...decisions, ...answers, ...gone];
}

/** Rappel en haut de la bibliothèque : demande à valider, trophée obtenu, réponse reçue… */
export function TrophyNews({ onCreations }: { onCreations: () => void }) {
  const { view } = useTrophies();
  const [seen, setSeen] = useState<number | null>(null);
  const [opened, setOpened] = useState<Opened>(null);
  const key = view?.data ? seenKey(view) : null;
  useEffect(() => {
    if (!key || !view?.data) return;
    const stored = localStorage.getItem(key);
    // Première fois sur ce PC : les réponses passées ne sont pas des nouvelles, les demandes à valider si.
    const start = stored === null ? lastAnswer(view) : Number(stored);
    if (stored === null) localStorage.setItem(key, String(start));
    setSeen(start);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  if (!view?.data || !key || seen === null) return null;
  const news = newsSince(view, seen);
  const close = () => {
    const last = Math.max(seen, lastNews(view));
    localStorage.setItem(key, String(last));
    setSeen(last);
  };
  return (
    <>
      {news.length > 0 && (
        <div className="n-notice lib-msg lib-msg--row" role="status">
          <span>{news.map((n) => n.text).join(". ")}.</span>
          <button
            className="n-btn n-btn--sm"
            onClick={() => {
              if (news[0].trophy) setOpened({ trophy: news[0].trophy });
              else onCreations();
              close();
            }}
          >
            Voir
          </button>
          <button className="n-btn n-btn--sm" onClick={close}>
            Fermer
          </button>
        </div>
      )}
      <OpenedTrophy view={view} opened={opened} onClose={() => setOpened(null)} />
    </>
  );
}
