// Onglet « Trophées » de l'écran admin (`Fiches.tsx`) : captures à valider, trophées proposés
// par les joueurs, trophées (créer,
// modifier, dupliquer, ranger, archiver) et progression de chaque joueur. Mode d'emploi :
// docs/trophees.md. Le gestionnaire revérifie tout.
import { ReactNode, useCallback, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { listen } from "@tauri-apps/api/event";
import { backend, errorMessage, TrophiesAdmin, Trophy, TrophyProposal, TrophyStepState } from "../api/backend";
import { shotUrl, useTrophies } from "../hooks/useTrophies";
import { Choice } from "./Choice";
import { Dialog } from "./Dialog";
import { PlayerAvatar } from "./FriendsMenu";
import { SubTabs } from "./SubTabs";
import { losses, Draft, NEW, TrophyForm, Versions } from "./TrophyForm";
import { RankTag } from "./TrophyRank";
import { ShotPicker } from "./TrophyRequest";
import { PendingStep, RequestCard, Run, stepName, toInput, toSeconds, trophyDate, useRun } from "./TrophyReview";
import "./Trophies.css";
import "./AdminTrophiesPanel.css";

type Sub = "demandes" | "trophees" | "joueurs";

const authorName = (data: TrophiesAdmin, id: number | null | undefined) => data.players.find((p) => p.id === id)?.username ?? "joueur supprimé";

export function AdminTrophiesPanel() {
  const { view } = useTrophies();
  const server = view?.server ?? "";
  const [data, setData] = useState<TrophiesAdmin | null>(null);
  const [sub, setSub] = useState<Sub>("demandes");
  const load = useCallback(() => backend.trophiesAdmin().then(setData), []);
  const { run, busy, error, setError } = useRun(() => void load().catch(() => undefined));
  useEffect(() => {
    const read = () => void load().catch((e) => setError(errorMessage(e)));
    read();
    const off = listen("trophies-changed", read);
    return () => void off.then((f) => f());
  }, [load, setError]);
  const requests = data ? pendingOf(data) : [];
  const proposals = data?.proposals ?? [];

  return (
    <div className="svc-panel trophy-admin" role="tabpanel">
      <SubTabs
        label="Gestion des trophées"
        value={sub}
        onChange={setSub}
        tabs={[
          { id: "demandes", label: "Demandes", count: requests.length + proposals.length },
          { id: "trophees", label: "Trophées", count: data?.trophies.filter((t) => !t.archived).length },
          { id: "joueurs", label: "Joueurs" },
        ]}
      />
      {error && <p className="n-alert">{error}</p>}
      {!data && !error && <p className="n-hint">Lecture des trophées…</p>}
      {data && sub === "demandes" && <Requests data={data} requests={requests} proposals={proposals} server={server} locked={busy} run={run} />}
      {data && sub === "trophees" && <TrophyList data={data} locked={busy} run={run} />}
      {data && sub === "joueurs" && <Players data={data} server={server} locked={busy} run={run} />}
    </div>
  );
}

// ---------------------------------------------------------------- demandes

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

function Requests({ data, requests, proposals, server, locked, run }: { data: TrophiesAdmin; requests: PendingStep[]; proposals: TrophyProposal[]; server: string; locked: boolean; run: Run }) {
  return (
    <>
      {requests.length + proposals.length === 0 && <p>Aucune demande en attente.</p>}
      <ul className="inbox-list">
        {requests.map((r) => (
          <RequestCard key={`${r.player.id}-${r.asked.key}-${r.step}`} request={r} server={server} locked={locked} run={run} admin />
        ))}
      </ul>
      {proposals.length > 0 && (
        <section>
          <h3 className="n-section-title">Trophées proposés</h3>
          <ul className="inbox-list">
            {proposals.map((p) => (
              <ProposalCard key={p.id} data={data} proposal={p} locked={locked} run={run} />
            ))}
          </ul>
        </section>
      )}
      {data.history.length > 0 && <History data={data} />}
    </>
  );
}

/** Trophée proposé, ou modification demandée par l'auteur : publier, corriger puis publier, refuser. */
function ProposalCard({ data, proposal, locked, run }: { data: TrophiesAdmin; proposal: TrophyProposal; locked: boolean; run: Run }) {
  const [message, setMessage] = useState("");
  /** Formulaire ouvert, avec le trophée comparé à ce moment (aucun : nouveau trophée). */
  const [editing, setEditing] = useState<{ trophy?: Trophy } | null>(null);
  const trophy = proposal.edit ? data.trophies.find((t) => t.id === proposal.trophy) : undefined;
  const author = data.players.find((p) => p.id === proposal.author);
  const lost = losses(data, trophy, proposal.steps);
  const decide = (accept: boolean) => void run(() => backend.trophyProposalDecide(proposal.id, { accept, version: proposal.print, seen: trophy?.print, message }));
  // Le jeu a pu être corrigé depuis par un administrateur : celui du trophée, pas celui de la proposition.
  const text = { ...proposal, ...(trophy && { rom: trophy.rom, game: trophy.game }) };
  if (editing) {
    const moved = trophy?.print !== editing.trophy?.print;
    return (
      <li className="inbox-item">
        <TrophyForm
          draft={{ ...text, id: proposal.trophy }}
          heading={proposal.edit ? "Modifier puis accepter" : "Modifier puis publier"}
          save={proposal.edit ? "Accepter" : "Publier"}
          locked={locked || moved}
          latest={text}
          known={data.trophies}
          warn={(steps) => losses(data, trophy, steps)}
          onSave={(edit, version) => run(() => backend.trophyProposalDecide(proposal.id, { accept: true, version: version ?? "", seen: editing.trophy?.print, message, edit }))}
          onClose={() => setEditing(null)}
        />
        {moved && trophy && editing.trophy && (
          <div className="n-notice trophy-moved" role="alert">
            <p>Le trophée a changé entre-temps. Voici ce qui a changé.</p>
            <Versions before={editing.trophy} after={trophy} labels={["À l'ouverture", "Version actuelle"]} />
            <div className="fiches-toolbar">
              <button className="n-btn n-btn--sm" onClick={() => setEditing({ trophy })}>
                Garder mon texte
              </button>
            </div>
          </div>
        )}
      </li>
    );
  }
  return (
    <li className="inbox-item trophy-text trophy-proposal">
      <div className="inbox-head">
        {author && <PlayerAvatar player={author} />}
        <strong>{author?.username ?? "Joueur supprimé"}</strong>
        <span className="inbox-status">{proposal.edit ? "Modification" : "Nouveau trophée"}</span>
        <span className="n-hint">{trophyDate(proposal.sentAt)}</span>
      </div>
      <p className="n-hint">{trophy?.game ?? proposal.game}</p>
      {trophy ? (
        <Versions before={trophy} after={text} labels={["Version actuelle", "Version demandée"]} />
      ) : (
        <>
          <strong>{proposal.title}</strong>
          {proposal.rank ? <RankTag rank={proposal.rank} word /> : <span className="n-hint">Sans rang</span>}
          {proposal.description && <p className="trophy-full">{proposal.description}</p>}
          {proposal.steps.length > 1 && (
            <ol className="trophy-plain-steps">
              {proposal.steps.map((s, i) => (
                <li key={s.id ?? i}>{s.text}</li>
              ))}
            </ol>
          )}
        </>
      )}
      {lost && <p className="n-alert">{lost}</p>}
      <label className="n-field">
        <span className="n-label">Message au joueur (facultatif)</span>
        <input className="n-input" maxLength={500} value={message} disabled={locked} onChange={(e) => setMessage(e.target.value)} />
      </label>
      <div className="fiches-toolbar">
        <button className="n-btn n-btn--sm" disabled={locked} onClick={() => decide(true)}>
          {proposal.edit ? "Accepter" : "Publier"}
        </button>
        <button className="n-btn n-btn--sm" disabled={locked} onClick={() => setEditing({ trophy })}>
          {proposal.edit ? "Modifier puis accepter" : "Modifier puis publier"}
        </button>
        <button className="n-btn n-btn--sm" disabled={locked} onClick={() => decide(false)}>
          Refuser
        </button>
      </div>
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
          const step = trophy && d.step && stepName(trophy, d.step);
          return (
            <li key={i}>
              <span className="n-hint">{trophyDate(d.at)}</span>
              <span>
                {data.players.find((p) => p.id === d.account)?.username ?? "Compte supprimé"}, {d.title ?? trophy?.title ?? "trophée retiré"}
                {step && ` (${step})`} : {d.action}
                {d.by !== undefined && d.by !== d.account && ` par ${authorName(data, d.by)}`}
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

function TrophyList({ data, locked, run }: { data: TrophiesAdmin; locked: boolean; run: Run }) {
  const [draft, setDraft] = useState<Draft | null>(null);
  const [archived, setArchived] = useState(false);
  const shown = data.trophies.filter((t) => t.archived === archived);
  const count = data.trophies.filter((t) => t.archived).length;
  const edited = data.trophies.find((t) => t.id === draft?.id);
  if (draft)
    return (
      <TrophyForm
        draft={draft}
        heading={draft.id ? "Modifier le trophée" : "Nouveau trophée"}
        locked={locked}
        latest={edited}
        warn={(steps) => losses(data, edited, steps)}
        onSave={(text, seen) => run(() => backend.trophySave(draft.id, { ...text, seen }))}
        onClose={() => setDraft(null)}
      />
    );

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
              <span className="inbox-head">
                <RankTag rank={t.rank} />
                <strong>{t.title}</strong>
              </span>
              <span className="n-hint">
                {!t.rank && "Sans rang. "}
                {t.game}
                {t.steps.length > 1 && `, ${t.steps.length} étapes`}
                {t.author ? `. ${t.origin === "player" ? "Proposé" : "Créé"} par ${authorName(data, t.author)}` : ". Créé par un administrateur"}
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
                onClick={() => setDraft({ ...t, id: null, print: undefined, title: `${t.title} (copie)`, steps: t.steps.map((s) => ({ text: s.text })) })}
              >
                Dupliquer
              </button>
              <button className="n-btn n-btn--sm" disabled={locked} onClick={() => void run(() => backend.trophyArchive(t.id, !archived, true))}>
                {archived ? "Remettre" : "Archiver"}
              </button>
            </div>
          </li>
        ))}
      </ul>
    </>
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
