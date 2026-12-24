// Onglet « Trophées » de l'écran admin (`Fiches.tsx`) : demandes à valider, trophées (créer,
// modifier, dupliquer, ranger, archiver) et progression de chaque joueur. Mode d'emploi :
// docs/trophees.md. Le gestionnaire revérifie tout ; hors de la maison, lecture seulement.
import { ReactNode, useCallback, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { listen } from "@tauri-apps/api/event";
import { backend, errorMessage, Game, TrophiesAdmin, Trophy, TrophyAsked, TrophyStepState } from "../api/backend";
import { shotUrl, useTrophies } from "../hooks/useTrophies";
import { Choice } from "./Choice";
import { Dialog } from "./Dialog";
import { PlayerAvatar } from "./FriendsMenu";
import { Lightbox } from "./Lightbox";
import { localInput, Thumb } from "./ScreenshotsTab";
import { SubTabs } from "./SubTabs";
import { trophyDate } from "./Trophies";
import { ShotPicker } from "./TrophyRequest";
import "./Trophies.css";
import "./AdminTrophiesPanel.css";

type Sub = "demandes" | "trophees" | "joueurs";
type Player = TrophiesAdmin["players"][number];
/** Lance une action, puis relit tout ; l'erreur s'affiche en haut. Vrai si elle a réussi. */
type Run = (job: () => Promise<unknown>) => Promise<boolean>;

const toInput = (secs: number) => localInput(new Date(secs * 1000).toISOString());
const toSeconds = (local: string) => Math.floor(new Date(local).getTime() / 1000);
/** Nom d'une étape ; vide pour un trophée d'une seule étape. */
const stepName = (t: Trophy, step: string) => (t.steps.length > 1 ? (t.steps.find((s) => s.id === step)?.text ?? "Étape retirée") : "");

export function AdminTrophiesPanel() {
  const { view } = useTrophies();
  const server = view?.server ?? "";
  const [data, setData] = useState<TrophiesAdmin | null>(null);
  const [sub, setSub] = useState<Sub>("demandes");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const load = useCallback(() => backend.trophiesAdmin().then(setData), []);
  useEffect(() => {
    const read = () => void load().catch((e) => setError(errorMessage(e)));
    read();
    const off = listen("trophies-changed", read);
    return () => void off.then((f) => f());
  }, [load]);
  const run: Run = async (job) => {
    setBusy(true);
    setError(null);
    try {
      await job();
      return true;
    } catch (e) {
      setError(errorMessage(e));
      // Demande remplacée entre-temps… : la liste montrée n'est plus à jour.
      void load().catch(() => undefined);
      return false;
    } finally {
      setBusy(false);
    }
  };
  const requests = data ? pendingOf(data) : [];

  return (
    <div className="svc-panel trophy-admin" role="tabpanel">
      <SubTabs
        label="Gestion des trophées"
        value={sub}
        onChange={setSub}
        tabs={[
          { id: "demandes", label: "Demandes", count: requests.length },
          { id: "trophees", label: "Trophées", count: data?.trophies.filter((t) => !t.archived).length },
          { id: "joueurs", label: "Joueurs" },
        ]}
      />
      {error && <p className="n-alert">{error}</p>}
      {!data && !error && <p className="n-hint">Lecture des trophées…</p>}
      {data && !data.modification && (
        <p className="n-notice fiches-away">Modification possible seulement depuis la maison (adresse vue : {data.adresse}). Vous pouvez tout consulter.</p>
      )}
      {/* Hors de la maison ou pendant un envoi : tous les boutons d'action sont désactivés. */}
      {data && sub === "demandes" && <Requests data={data} requests={requests} server={server} locked={busy || !data.modification} run={run} />}
      {data && sub === "trophees" && <TrophyList data={data} locked={busy || !data.modification} run={run} />}
      {data && sub === "joueurs" && <Players data={data} server={server} locked={busy || !data.modification} run={run} />}
    </div>
  );
}

// ---------------------------------------------------------------- demandes

interface PendingStep {
  player: Player;
  trophy: Trophy;
  step: string;
  asked: TrophyAsked;
  /** Date de réussite proposée. Nouvelle photo d'une étape validée : la date déjà validée. */
  date: number;
  /** Étape déjà validée : le joueur propose une autre photo. */
  photoOnly: boolean;
}

/** Étapes en attente, la plus ancienne demande d'abord. */
function pendingOf(data: TrophiesAdmin): PendingStep[] {
  return data.players
    .flatMap((player) =>
      data.trophies.flatMap((trophy) =>
        trophy.steps.flatMap((s) => {
          const state: TrophyStepState = player.progress[trophy.id]?.steps[s.id] ?? {};
          return state.pending ? [{ player, trophy, step: s.id, asked: state.pending, date: state.valid?.at ?? state.pending.date, photoOnly: !!state.valid }] : [];
        }),
      ),
    )
    .sort((a, b) => a.asked.sentAt - b.asked.sentAt);
}

function Requests({ data, requests, server, locked, run }: { data: TrophiesAdmin; requests: PendingStep[]; server: string; locked: boolean; run: Run }) {
  return (
    <>
      {requests.length === 0 && <p>Aucune demande en attente.</p>}
      <ul className="inbox-list">
        {requests.map((r) => (
          <RequestCard key={`${r.player.id}-${r.asked.key}-${r.step}`} request={r} server={server} locked={locked} run={run} />
        ))}
      </ul>
      {data.history.length > 0 && <History data={data} />}
    </>
  );
}

function RequestCard({ request, server, locked, run }: { request: PendingStep; server: string; locked: boolean; run: Run }) {
  const { player, trophy, step, asked, photoOnly } = request;
  const [message, setMessage] = useState("");
  const [date, setDate] = useState(toInput(request.date));
  const [zoom, setZoom] = useState(false);
  const url = shotUrl(server, asked.shot) ?? "";
  const decide = (accept: boolean) =>
    void run(() =>
      backend.trophyDecide(trophy.id, {
        account: player.id,
        step,
        key: asked.key ?? "",
        shot: asked.shot,
        accept,
        message,
        date: date === toInput(request.date) ? request.date : toSeconds(date),
      }),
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
        {asked.comment && <p className="trophy-comment">{asked.comment}</p>}
        <div className="trophy-decide-fields">
          <label className="n-field">
            <span className="n-label">Réussi le</span>
            <input className="n-input" type="datetime-local" value={date} disabled={locked} onChange={(e) => setDate(e.target.value)} />
          </label>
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

function History({ data }: { data: TrophiesAdmin }) {
  const [all, setAll] = useState(false);
  const rows = all ? data.history : data.history.slice(0, 10);
  return (
    <section>
      <h3 className="n-section-title">Décisions</h3>
      <ul className="trophy-history">
        {rows.map((d, i) => {
          const trophy = data.trophies.find((t) => t.id === d.trophy);
          const step = trophy && stepName(trophy, d.step);
          return (
            <li key={i}>
              <span className="n-hint">{trophyDate(d.at)}</span>
              <span>
                {data.players.find((p) => p.id === d.account)?.username ?? "Compte supprimé"}, {trophy?.title ?? "trophée retiré"}
                {step && ` (${step})`} : {d.action}
                {d.message && `. « ${d.message} »`}
              </span>
            </li>
          );
        })}
      </ul>
      {!all && data.history.length > rows.length && (
        <button className="n-link" onClick={() => setAll(true)}>
          Voir les {data.history.length} décisions
        </button>
      )}
    </section>
  );
}

// ---------------------------------------------------------------- trophées

interface Draft {
  /** `null` : nouveau trophée. */
  id: string | null;
  rom: number | null;
  game: string;
  title: string;
  description: string;
  steps: { id?: string; text: string }[];
}

const NEW: Draft = { id: null, rom: null, game: "", title: "", description: "", steps: [{ text: "" }] };

function TrophyList({ data, locked, run }: { data: TrophiesAdmin; locked: boolean; run: Run }) {
  const [draft, setDraft] = useState<Draft | null>(null);
  const [archived, setArchived] = useState(false);
  const shown = data.trophies.filter((t) => t.archived === archived);
  const count = data.trophies.filter((t) => t.archived).length;
  if (draft) return <TrophyForm draft={draft} locked={locked} run={run} onClose={() => setDraft(null)} />;

  /** Échange avec le voisin montré ; les archivés gardent leur place. */
  function move(index: number, by: number) {
    const ids = data.trophies.map((t) => t.id);
    const [a, b] = [ids.indexOf(shown[index].id), ids.indexOf(shown[index + by].id)];
    [ids[a], ids[b]] = [ids[b], ids[a]];
    void run(() => backend.trophiesOrder(ids));
  }

  return (
    <>
      <div className="fiches-toolbar">
        <button className="n-btn n-btn--sm" disabled={locked} onClick={() => setDraft(NEW)}>
          Nouveau trophée
        </button>
        {(count > 0 || archived) && (
          <button className="n-btn n-btn--sm" aria-pressed={archived} onClick={() => setArchived(!archived)}>
            Archivés ({count})
          </button>
        )}
      </div>
      {shown.length === 0 && <p>{archived ? "Aucun trophée archivé." : "Aucun trophée. Créez le premier défi."}</p>}
      <ul className="inbox-list">
        {shown.map((t, i) => (
          <li key={t.id} className="inbox-item trophy-line">
            <div className="trophy-text">
              <strong>{t.title}</strong>
              <span className="n-hint">
                {t.game}
                {t.steps.length > 1 && `, ${t.steps.length} étapes`}
              </span>
            </div>
            <div className="trophy-line-actions">
              {!archived && (
                <>
                  <button className="n-btn n-icon-btn" title="Monter" aria-label={`Monter ${t.title}`} disabled={locked || i === 0} onClick={() => move(i, -1)}>
                    ↑
                  </button>
                  <button className="n-btn n-icon-btn" title="Descendre" aria-label={`Descendre ${t.title}`} disabled={locked || i === shown.length - 1} onClick={() => move(i, 1)}>
                    ↓
                  </button>
                  <button className="n-btn n-btn--sm" disabled={locked} onClick={() => setDraft({ ...t })}>
                    Modifier
                  </button>
                </>
              )}
              <button
                className="n-btn n-btn--sm"
                disabled={locked}
                // Sans identifiants : les validations restent sur l'original.
                onClick={() => setDraft({ ...t, id: null, title: `${t.title} (copie)`, steps: t.steps.map((s) => ({ text: s.text })) })}
              >
                Dupliquer
              </button>
              <button className="n-btn n-btn--sm" disabled={locked} onClick={() => void run(() => backend.trophyArchive(t.id, !archived))}>
                {archived ? "Remettre" : "Archiver"}
              </button>
            </div>
          </li>
        ))}
      </ul>
    </>
  );
}

function TrophyForm({ draft, locked, run, onClose }: { draft: Draft; locked: boolean; run: Run; onClose: () => void }) {
  const [form, setForm] = useState(draft);
  const single = form.steps.length === 1;
  const ready = form.rom !== null && form.title.trim() && (single || form.steps.every((s) => s.text.trim()));
  const setSteps = (steps: Draft["steps"]) => setForm({ ...form, steps });
  async function save() {
    const { id, rom, game, title, description, steps } = form;
    if (rom !== null && (await run(() => backend.trophySave(id, { rom, game, title, description, steps })))) onClose();
  }
  return (
    <div className="fiches-form">
      <h3 className="n-section-title">{draft.id ? "Modifier le trophée" : "Nouveau trophée"}</h3>
      <GamePicker rom={form.rom} name={form.game} onChange={(rom, game) => setForm({ ...form, rom, game })} />
      <label className="n-field">
        <span className="n-label">Titre</span>
        <input className="n-input" maxLength={100} value={form.title} onChange={(e) => setForm({ ...form, title: e.target.value })} />
      </label>
      <label className="n-field">
        <span className="n-label">Description</span>
        <textarea className="n-input" rows={3} maxLength={1000} value={form.description} onChange={(e) => setForm({ ...form, description: e.target.value })} />
      </label>
      {!single && (
        <fieldset className="trophy-choice">
          <legend className="n-label">Étapes</legend>
          <ol className="trophy-form-steps">
            {form.steps.map((s, i) => (
              <li key={s.id ?? `n${i}`}>
                <input className="n-input" aria-label={`Étape ${i + 1}`} maxLength={200} value={s.text} onChange={(e) => setSteps(form.steps.map((x, n) => (n === i ? { ...x, text: e.target.value } : x)))} />
                <button className="n-link" onClick={() => setSteps(form.steps.filter((_, n) => n !== i))}>
                  Retirer
                </button>
              </li>
            ))}
          </ol>
          {draft.id && <p className="n-hint">Une étape retirée disparaît aussi des albums. Ceux qui ont le trophée le gardent.</p>}
        </fieldset>
      )}
      <div className="fiches-toolbar">
        <button className="n-btn n-btn--sm" disabled={form.steps.length >= 30} onClick={() => setSteps([...form.steps, { text: "" }])}>
          {single ? "Découper en étapes" : "Ajouter une étape"}
        </button>
      </div>
      <div className="fiches-toolbar">
        <button className="n-btn" disabled={locked || !ready} onClick={() => void save()}>
          Enregistrer
        </button>
        <button className="n-btn" onClick={onClose}>
          Annuler
        </button>
      </div>
    </div>
  );
}

function GamePicker({ rom, name, onChange }: { rom: number | null; name: string; onChange: (rom: number | null, name: string) => void }) {
  const [term, setTerm] = useState("");
  const [games, setGames] = useState<Game[]>([]);
  useEffect(() => {
    if (term.trim().length < 2) return setGames([]);
    let alive = true;
    const later = window.setTimeout(() => {
      backend
        .searchGames(term.trim())
        .then((g) => alive && setGames(g.slice(0, 12)))
        .catch(() => alive && setGames([]));
    }, 250);
    return () => {
      alive = false;
      window.clearTimeout(later);
    };
  }, [term]);
  if (rom !== null)
    return (
      <div className="n-field">
        <span className="n-label">Jeu</span>
        <div className="fiches-toolbar trophy-picked">
          <strong>{name}</strong>
          <button className="n-link" onClick={() => onChange(null, "")}>
            Changer de jeu
          </button>
        </div>
      </div>
    );
  return (
    <div className="n-field">
      <label className="n-field">
        <span className="n-label">Jeu</span>
        <input className="n-input" type="search" value={term} placeholder="Nom du jeu" onChange={(e) => setTerm(e.target.value)} />
      </label>
      <div className="fiches-toolbar">
        {games.map((g) => (
          <button key={g.id} className="n-btn n-btn--sm" onClick={() => onChange(g.id, g.name)}>
            {g.name}
          </button>
        ))}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- joueurs

interface Grant {
  trophy: Trophy;
  step: string;
  accounts: number[];
  shot: number | null;
  at: number;
  /** Correction d'une validation : le joueur et l'étape sont fixés. */
  fixed: boolean;
}

function Players({ data, server, locked, run }: { data: TrophiesAdmin; server: string; locked: boolean; run: Run }) {
  const [id, setId] = useState<number | null>(data.players[0]?.id ?? null);
  const [grant, setGrant] = useState<Grant | null>(null);
  const [cancel, setCancel] = useState<{ trophy: Trophy; step: string } | null>(null);
  const player = data.players.find((p) => p.id === id);
  const trophies = data.trophies.filter((t) => !t.archived || player?.progress[t.id]);
  const now = Math.floor(Date.now() / 1000);
  const first = data.trophies.find((t) => !t.archived);
  return (
    <>
      <div className="fiches-toolbar trophy-who">
        <Choice value={String(id ?? "")} placeholder="Joueur" options={data.players.map((p) => ({ value: String(p.id), label: p.username }))} onChange={(v) => setId(Number(v))} />
        <button
          className="n-btn n-btn--sm"
          disabled={locked || !first}
          onClick={() => first && setGrant({ trophy: first, step: first.steps[0].id, accounts: [], shot: null, at: now, fixed: false })}
        >
          Accorder à plusieurs joueurs
        </button>
      </div>
      {player && (
        <p className="n-hint">
          {trophies.filter((t) => player.progress[t.id]?.obtained).length} obtenus sur {trophies.length}
        </p>
      )}
      <ul className="inbox-list">
        {player &&
          trophies.map((t) => {
            const progress = player.progress[t.id];
            return (
              <li key={t.id} className="inbox-item">
                <div className="inbox-head">
                  <strong>{t.title}</strong>
                  {progress?.obtained && <span className="inbox-status is-done">Obtenu</span>}
                  <span className="n-hint">{t.game}</span>
                </div>
                <ul className="trophy-player-steps">
                  {t.steps.map((s) => (
                    <PlayerStep
                      key={s.id}
                      name={stepName(t, s.id)}
                      state={progress?.steps[s.id] ?? {}}
                      locked={locked}
                      onGrant={(valid) => setGrant({ trophy: t, step: s.id, accounts: [player.id], shot: valid?.shot ?? null, at: valid?.at ?? now, fixed: true })}
                      onCancel={() => setCancel({ trophy: t, step: s.id })}
                    />
                  ))}
                </ul>
              </li>
            );
          })}
      </ul>
      {createPortal(
        <>
          {grant && <GrantDialog data={data} server={server} grant={grant} run={run} onClose={() => setGrant(null)} />}
          {cancel && player && (
            <Dialog
              title="Annuler la validation"
              onClose={() => setCancel(null)}
              actions={
                <>
                  <button className="n-btn" onClick={() => setCancel(null)}>
                    Garder
                  </button>
                  <button
                    className="n-btn"
                    disabled={locked}
                    onClick={() => {
                      setCancel(null);
                      void run(() => backend.trophyCancel(cancel.trophy.id, player.id, cancel.step));
                    }}
                  >
                    Annuler la validation
                  </button>
                </>
              }
            >
              <p>
                {player.username} n'aura plus « {cancel.trophy.title} » tant que {cancel.trophy.steps.length > 1 ? "cette étape ne sera" : "le défi ne sera"} pas validé de nouveau. Son commentaire et le lien vers sa photo sont effacés, pas la capture.
              </p>
            </Dialog>
          )}
        </>,
        document.body,
      )}
    </>
  );
}

function PlayerStep({ name, state, locked, onGrant, onCancel }: { name: string; state: TrophyStepState; locked: boolean; onGrant: (valid?: { shot: number | null; at: number }) => void; onCancel: () => void }) {
  const { valid, pending, refused } = state;
  const text: ReactNode = valid ? `Validée le ${trophyDate(valid.at)}${valid.shot ? "" : ", sans photo"}` : pending ? "En attente" : refused ? "Refusée" : "Pas encore demandée";
  return (
    <li>
      <span className={`trophy-mark${valid ? " is-done" : ""}`} aria-hidden="true" />
      <span className="trophy-text">
        {name && <span>{name}</span>}
        <span className="n-hint">
          {text}
          {valid && pending && ". Nouvelle photo en attente"}
        </span>
      </span>
      <button className="n-link" disabled={locked} onClick={() => onGrant(valid)}>
        {valid ? "Changer la date ou la photo" : "Accorder"}
      </button>
      {valid && (
        <button className="n-link" disabled={locked} onClick={onCancel}>
          Annuler la validation
        </button>
      )}
    </li>
  );
}

/** Accorde une étape à un ou plusieurs joueurs (même photo de groupe, ou sans photo), ou corrige
 *  la date et la photo d'une validation. */
function GrantDialog({ data, server, grant, run, onClose }: { data: TrophiesAdmin; server: string; grant: Grant; run: Run; onClose: () => void }) {
  const [form, setForm] = useState(grant);
  const [date, setDate] = useState(toInput(grant.at));
  const [failed, setFailed] = useState(false);
  const { trophy, shot } = form;
  // À plusieurs : ceux qui ont déjà l'étape gardent leur photo (elle se corrige joueur par joueur).
  const done = data.players.filter((p) => !grant.fixed && p.progress[trophy.id]?.steps[form.step]?.valid).map((p) => p.id);
  const accounts = form.accounts.filter((id) => !done.includes(id));
  const toggle = (id: number) => setForm({ ...form, accounts: accounts.includes(id) ? accounts.filter((a) => a !== id) : [...accounts, id] });
  async function save() {
    // Date non touchée : gardée à la seconde près.
    const at = date === toInput(grant.at) ? grant.at : toSeconds(date);
    if (await run(() => backend.trophyGrant(trophy.id, { accounts, step: form.step, shot, date: at }))) onClose();
    else setFailed(true);
  }
  return (
    <Dialog
      title={grant.fixed ? trophy.title : "Accorder à plusieurs joueurs"}
      className="trophy-request trophy-admin"
      onClose={onClose}
      actions={
        <>
          <button className="n-btn" onClick={onClose}>
            Annuler
          </button>
          <button className="n-btn" disabled={!accounts.length || !date} onClick={() => void save()}>
            Enregistrer
          </button>
        </>
      }
    >
      {!grant.fixed && (
        <>
          <div className="n-field">
            <span className="n-label">Trophée</span>
            <Choice
              value={trophy.id}
              placeholder="Trophée"
              options={data.trophies.filter((t) => !t.archived).map((t) => ({ value: t.id, label: t.title }))}
              onChange={(id) => {
                const next = data.trophies.find((t) => t.id === id);
                // La photo choisie était celle d'un autre jeu.
                if (next) setForm({ ...form, trophy: next, step: next.steps[0].id, shot: next.rom === trophy.rom ? shot : null });
              }}
            />
          </div>
          {trophy.steps.length > 1 && (
            <div className="n-field">
              <span className="n-label">Étape</span>
              <Choice value={form.step} placeholder="Étape" options={trophy.steps.map((s) => ({ value: s.id, label: s.text }))} onChange={(step) => setForm({ ...form, step })} />
            </div>
          )}
          <fieldset className="trophy-choice">
            <legend className="n-label">Joueurs</legend>
            <div className="trophy-checks">
              {data.players.map((p) => (
                <label key={p.id} className="n-check">
                  <input type="checkbox" checked={accounts.includes(p.id)} disabled={done.includes(p.id)} onChange={() => toggle(p.id)} />
                  <span>
                    {p.username}
                    {done.includes(p.id) && <span className="n-hint"> déjà validé</span>}
                  </span>
                </label>
              ))}
            </div>
          </fieldset>
        </>
      )}
      {grant.fixed && stepName(trophy, form.step) && <p>{stepName(trophy, form.step)}</p>}
      <label className="n-field">
        <span className="n-label">Réussi le</span>
        <input className="n-input" type="datetime-local" value={date} max={toInput(Math.floor(Date.now() / 1000))} onChange={(e) => setDate(e.target.value)} />
      </label>
      <div className="n-field">
        <span className="n-label">Photo</span>
        <label className="n-check">
          <input type="checkbox" checked={!shot} onChange={() => setForm({ ...form, shot: null })} />
          <span>Sans photo : l'icône par défaut</span>
        </label>
        <ShotPicker key={trophy.rom} romId={trophy.rom} mine={false} value={shotUrl(server, shot)} onChange={(s) => setForm({ ...form, shot: s.id })} />
      </div>
      {failed && <p className="n-alert">L'enregistrement a échoué : le message est en haut de l'onglet Trophées.</p>}
    </Dialog>
  );
}
