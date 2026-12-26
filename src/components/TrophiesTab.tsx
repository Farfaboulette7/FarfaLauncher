// Onglet Trophées de la bibliothèque, en sous-onglets : tous les défis, les joueurs et leurs trophées,
// les miens, mes créations (demandes à valider, propositions), et l'aide. La recherche porte sur le sous-onglet
// ouvert.
import { useRef, useState } from "react";
import { backend, TrophiesView, Trophy, TrophyObtained } from "../api/backend";
import { useReveal } from "../reveal";
import { MyProposal, myProposals, myReviews, myStep, shotUrl, useTrophies } from "../hooks/useTrophies";
import { PlayerAvatar } from "./FriendsMenu";
import { SubTabs } from "./SubTabs";
import { nameOf, Opened, OpenedTrophy, playerOf, requestOf, shownPhoto, Status, TrophyCard, TrophyFrame, WonBy } from "./Trophies";
import { HelpInvite, TrophyHelp } from "./TrophyHelp";
import { NewTrophyButton, TrophyFormDialog } from "./TrophyForm";
import { RequestCard, stepName, trophyDate, useRun } from "./TrophyReview";

const RECENT = 6;
/** Photos d'un joueur montrées d'abord dans « Chez les autres ». */
const PAGE = 48;

const SUBS = ["tous", "autres", "miens", "creations", "aide"] as const;
export type TrophySub = (typeof SUBS)[number];

interface Page {
  view: TrophiesView;
  /** Recherche, en minuscules ; vide : tout. */
  query: string;
  open: (o: Opened) => void;
}

const found = (query: string, ...texts: string[]) => !query || texts.join(" ").toLocaleLowerCase("fr").includes(query);

/** `onSlide` : fait partir la page affichée (1 : vers la droite), puis en change. */
export function TrophiesTab({ query, sub, onSub, onSlide }: { query: string; sub: TrophySub; onSub: (sub: TrophySub) => void; onSlide: (dir: number, next: () => void) => void }) {
  const { view, error } = useTrophies();
  const [opened, setOpened] = useState<Opened>(null);
  /** Joueur ouvert dans « Chez les autres ». */
  const [player, setPlayer] = useState<number | null>(null);
  const last = useRef<number | null>(null); // au retour, le clavier reprend sur ce joueur
  const content = useRef<HTMLDivElement>(null);
  const pageKey = `${sub}:${player}`;
  useReveal(content, [pageKey], { skipFirst: true });
  function changeSub(to: TrophySub) {
    if (to === sub) return;
    onSlide(SUBS.indexOf(to) < SUBS.indexOf(sub) ? 1 : -1, () => {
      last.current = null;
      setPlayer(null);
      onSub(to);
    });
  }
  function openPlayer(id: number | null) {
    onSlide(id === null ? 1 : -1, () => {
      if (id !== null) last.current = id;
      setPlayer(id);
    });
  }
  const page = view?.data && { view, query, open: setOpened };
  return (
    <div className="trophies">
      <SubTabs
        label="Trophées"
        value={sub}
        onChange={changeSub}
        tabs={[
          { id: "tous", label: "Tous" },
          { id: "autres", label: "Chez les autres" },
          { id: "miens", label: "Mes trophées" },
          { id: "creations", label: "Mes créations", alert: myReviews(view).length },
          { id: "aide", label: "Comment ça marche" },
        ]}
      />
      {sub !== "aide" && <HelpInvite onOpen={() => changeSub("aide")} />}
      <div className="trophy-page" key={pageKey} ref={content}>
        {sub === "aide" && <TrophyHelp />}
        {sub !== "aide" && <Status view={view} error={error} />}
        {page && sub === "tous" && <All {...page} />}
        {page && sub === "autres" && <Others {...page} player={player} last={last.current} onPlayer={openPlayer} />}
        {page && sub === "miens" && <Mine {...page} />}
        {page && sub === "creations" && <Creations {...page} />}
      </div>
      {view && <OpenedTrophy view={view} opened={opened} onClose={() => setOpened(null)} />}
    </div>
  );
}

function Cards({ view, trophies, open }: { view: TrophiesView; trophies: Trophy[]; open: Page["open"] }) {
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

// ---------------------------------------------------------------- tous

function All({ view, query, open }: Page) {
  const data = view.data!;
  // Archivé : seulement chez ceux qui l'ont ou l'avaient commencé (et dans « Derniers obtenus »).
  const trophies = data.trophies.filter((t) => found(query, t.title, t.game) && (!t.archived || data.mine[t.id]));
  // Par jeu, dans l'ordre des trophées choisi par l'administrateur.
  const games = new Map<number, Trophy[]>();
  for (const t of trophies) games.set(t.rom, [...(games.get(t.rom) ?? []), t]);
  // Obtenu ensemble (même photo de groupe, même jour) : une seule carte, avec tous les noms.
  const recent: TrophyObtained[][] = [];
  for (const o of query ? [] : data.obtained) {
    if (!data.trophies.some((t) => t.id === o.trophy)) continue;
    const group = recent.find(([g]) => g.trophy === o.trophy && g.at === o.at && shownPhoto(g).shot === shownPhoto(o).shot);
    if (group) group.push(o);
    else if (recent.length < RECENT) recent.push([o]);
  }
  return (
    <>
      {trophies.length === 0 && <p className="lib-empty">{query ? "Aucun trophée ne correspond." : "Aucun trophée pour l'instant. Lancez le premier défi dans « Mes créations »."}</p>}
      {recent.length > 0 && (
        <section>
          <h3 className="lib-day-title">Derniers obtenus</h3>
          <ul className="trophy-strip">
            {recent.map((group) => {
              const o = group.find((g) => g.account === data.me) ?? group[0];
              const t = data.trophies.find((x) => x.id === o.trophy);
              return (
                t && (
                  <li key={`${o.trophy}-${o.account}`}>
                    <WonBy view={view} obtained={o} title={t.title} names={group.map((g) => nameOf(view, g.account))} onClick={() => open({ trophy: t.id, player: o.account })} />
                  </li>
                )
              );
            })}
          </ul>
        </section>
      )}
      {[...games].map(([rom, list]) => (
        <section key={rom}>
          <h3 className="lib-day-title">
            {list[0].game || "Jeu"}
            <span className="lib-day-count">
              {list.filter((t) => data.mine[t.id]?.obtained).length} sur {list.length}
            </span>
          </h3>
          <Cards view={view} trophies={list} open={open} />
        </section>
      ))}
    </>
  );
}

// ---------------------------------------------------------------- chez les autres

function Others({ view, query, open, player, last, onPlayer }: Page & { player: number | null; last: number | null; onPlayer: (id: number | null) => void }) {
  const data = view.data!;
  const [all, setAll] = useState(false);
  const people = data.players
    .filter((p) => p.id !== data.me)
    .map((p) => ({
      ...p,
      // Du plus récent au plus ancien : l'ordre du serveur.
      won: data.obtained.flatMap((o) => {
        const trophy = data.trophies.find((t) => t.id === o.trophy);
        return trophy && o.account === p.id ? [{ o, trophy }] : [];
      }),
      created: data.trophies.filter((t) => t.origin === "player" && t.author === p.id && !t.archived),
    }))
    .filter((p) => p.won.length || p.created.length)
    .sort((a, b) => a.username.localeCompare(b.username, "fr"));
  if (!people.length) return <p className="lib-empty">Aucun autre joueur n'a encore de trophée. Ils apparaîtront ici.</p>;

  const opened = people.find((p) => p.id === player);
  if (!opened) {
    const list = people.filter((p) => found(query, p.username, ...[...p.won.map((x) => x.trophy), ...p.created].flatMap((t) => [t.title, t.game])));
    return (
      <section>
        <h3 className="lib-day-title">
          Joueurs<span className="lib-day-count">{list.length}</span>
        </h3>
        {list.length === 0 && <p className="lib-empty">Aucun joueur ne correspond.</p>}
        <ul className="trophy-people">
          {list.map((p) => (
            <li key={p.id}>
              <button
                className="trophy-won trophy-person"
                autoFocus={p.id === last}
                onClick={() => onPlayer(p.id)}
              >
                <PlayerAvatar player={p} />
                <span className="trophy-text">
                  <strong className="trophy-title">{p.username}</strong>
                  <span>{[p.won.length && `${p.won.length} obtenu${p.won.length > 1 ? "s" : ""}`, p.created.length && `${p.created.length} créé${p.created.length > 1 ? "s" : ""}`].filter(Boolean).join(", ")}</span>
                </span>
              </button>
            </li>
          ))}
        </ul>
      </section>
    );
  }

  // Le joueur a été trouvé par son nom : tous ses trophées restent affichés.
  const wanted = found(query, opened.username) ? "" : query;
  const won = opened.won.filter((x) => found(wanted, x.trophy.title, x.trophy.game));
  const created = opened.created.filter((t) => found(wanted, t.title, t.game));
  const shown = all ? won : won.slice(0, PAGE);
  return (
    <>
      <div className="trophy-person-head">
        <button className="n-btn n-btn--sm" autoFocus onClick={() => onPlayer(null)}>
          Tous les joueurs
        </button>
        <PlayerAvatar player={opened} />
        <h3>{opened.username}</h3>
      </div>
      {!won.length && !created.length && <p className="lib-empty">Aucun trophée ne correspond.</p>}
      {won.length > 0 && (
        <section>
          <h3 className="lib-day-title">
            Obtenus par {opened.username}
            <span className="lib-day-count">{won.length}</span>
          </h3>
          <ul className="trophy-strip">
            {shown.map(({ o, trophy }) => (
              <li key={o.trophy}>
                <WonBy view={view} obtained={o} title={trophy.title} names={[trophy.game]} onClick={() => open({ trophy: o.trophy, player: o.account })} />
              </li>
            ))}
          </ul>
          {won.length > shown.length && (
            <button className="n-link" onClick={() => setAll(true)}>
              Voir les {won.length} trophées
            </button>
          )}
        </section>
      )}
      {created.length > 0 && (
        <section>
          <h3 className="lib-day-title">
            Créés par {opened.username}
            <span className="lib-day-count">{created.length}</span>
          </h3>
          <Cards view={view} trophies={created} open={open} />
        </section>
      )}
    </>
  );
}

// ---------------------------------------------------------------- mes trophées

function Mine({ view, query, open }: Page) {
  const data = view.data!;
  const matching = data.trophies.filter((t) => found(query, t.title, t.game));
  const won = matching.filter((t) => data.mine[t.id]?.obtained).sort((a, b) => data.mine[b.id].obtained!.at - data.mine[a.id].obtained!.at);
  const asked = matching.flatMap((trophy) =>
    trophy.steps.flatMap((s) => {
      const state = myStep(view, trophy, s.id);
      const request = state.pending ?? state.refused;
      return request ? [{ trophy, step: s.id, state, request }] : [];
    }),
  );
  if (!won.length && !asked.length)
    return <p className="lib-empty">{query ? "Aucun trophée ne correspond." : "Vous n'avez pas encore de trophée. Ouvrez un défi dans « Tous », puis proposez votre capture."}</p>;
  return (
    <>
      {won.length > 0 && (
        <section>
          <h3 className="lib-day-title">
            Obtenus<span className="lib-day-count">{won.length}</span>
          </h3>
          <Cards view={view} trophies={won} open={open} />
        </section>
      )}
      {asked.length > 0 && (
        <section>
          <h3 className="lib-day-title">
            Mes demandes<span className="lib-day-count">{asked.length}</span>
          </h3>
          <ul className="trophy-strip">
            {asked.map(({ trophy, step, state, request }) => (
              <li key={`${trophy.id}-${step}`}>
                <button className="trophy-won" onClick={() => open({ trophy: trophy.id })}>
                  <TrophyFrame url={state.file ? `capture:${state.file}` : shotUrl(view.server, request.shot)} won={false} />
                  <strong className="trophy-title">{trophy.title}</strong>
                  {stepName(trophy, step) && <span>{stepName(trophy, step)}</span>}
                  <span>
                    <span className={`inbox-status is-${state.pending && !state.local?.error ? "wait" : "error"}`}>{state.local?.error ? "Non envoyée" : state.pending ? "Pré-validé" : "Refusée"}</span>
                  </span>
                  {(state.local?.error || request.message) && <span className="trophy-desc">{state.local?.error || request.message}</span>}
                  {!state.pending && request.by && <span className="n-hint">par {nameOf(view, request.by)}</span>}
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}

// ---------------------------------------------------------------- mes créations

function Creations({ view, query, open }: Page) {
  const data = view.data!;
  const { run, busy, error } = useRun();
  const [editing, setEditing] = useState<MyProposal | null>(null);
  const reviews = myReviews(view)
    .flatMap((r) => requestOf(view, r))
    .filter((r) => found(query, r.trophy.title, r.trophy.game, r.player.username));
  const proposals = myProposals(view).filter((p) => found(query, p.title, p.game));
  const created = data.trophies.filter((t) => data.created.includes(t.id) && found(query, t.title, t.game));
  const [active, archived] = [created.filter((t) => !t.archived), created.filter((t) => t.archived)];
  const answers = query ? [] : data.reviewed;
  const locked = busy || view.offline;
  const empty = !reviews.length && !proposals.length && !created.length;
  return (
    <>
      {error && <p className="n-alert">{error}</p>}
      {view.offline && (reviews.length > 0 || proposals.length > 0) && <p className="n-hint">Valider, refuser, et retirer une proposition déjà envoyée demandent une connexion au serveur.</p>}
      {reviews.length > 0 && (
        <section className="trophy-admin">
          <h3 className="lib-day-title">
            À valider<span className="lib-day-count">{reviews.length}</span>
          </h3>
          <ul className="inbox-list">
            {reviews.map((r) => (
              <RequestCard key={`${r.player.id}-${r.asked.key}-${r.step}`} request={r} server={view.server} locked={locked} run={run} admin={data.admin} />
            ))}
          </ul>
        </section>
      )}
      {empty && <p className="lib-empty">{query ? "Rien ne correspond." : "Vous n'avez pas encore créé de trophée. Lancez un défi à vos amis."}</p>}
      <section>
        {!empty && (data.admin || data.proposals) && <h3 className="lib-day-title">Nouveau trophée</h3>}
        <div className={`fiches-toolbar${empty ? " trophy-empty" : ""}`}>
          <NewTrophyButton view={view} />
        </div>
      </section>
      {proposals.length > 0 && (
        <section>
          <h3 className="lib-day-title">
            Mes propositions<span className="lib-day-count">{proposals.length}</span>
          </h3>
          <ul className="inbox-list">
            {proposals.map((p) => (
              <ProposalLine
                key={p.id}
                view={view}
                proposal={p}
                // Jamais reçue par le serveur : elle s'enlève d'ici, même sans connexion.
                locked={busy || (p.sent && view.offline)}
                onEdit={() => setEditing(p)}
                onWithdraw={() => void run(() => backend.trophyWithdraw(p.id, p.sent))}
              />
            ))}
          </ul>
        </section>
      )}
      {active.length > 0 && (
        <section>
          <h3 className="lib-day-title">
            Trophées créés<span className="lib-day-count">{active.length}</span>
          </h3>
          <Cards view={view} trophies={active} open={open} />
        </section>
      )}
      {archived.length > 0 && (
        <section>
          <h3 className="lib-day-title">
            Archivés<span className="lib-day-count">{archived.length}</span>
          </h3>
          <Cards view={view} trophies={archived} open={open} />
        </section>
      )}
      {answers.length > 0 && (
        <section className="trophy-admin">
          <h3 className="lib-day-title">Dernières réponses</h3>
          <ul className="trophy-history">
            {answers.map((d, i) => (
              <li key={i}>
                <span className="n-hint">{trophyDate(d.at)}</span>
                <span>
                  {data.trophies.find((t) => t.id === d.trophy)?.title}, demande de {playerOf(view, d.account).username} {d.action} par {d.by === data.me ? "vous" : playerOf(view, d.by).username}
                  {d.message && `. « ${d.message} »`}
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {editing && <TrophyFormDialog view={view} proposal={editing} onClose={() => setEditing(null)} />}
    </>
  );
}

function ProposalLine({ view, proposal: p, locked, onEdit, onWithdraw }: { view: TrophiesView; proposal: MyProposal; locked: boolean; onEdit: () => void; onWithdraw: () => void }) {
  const refused = p.status === "refused";
  const failed = p.local?.error;
  return (
    <li className="inbox-item trophy-line">
      <div className="trophy-text">
        <div className="inbox-head">
          <strong>{p.title}</strong>
          <span className={`inbox-status is-${refused || failed ? "error" : "wait"}`}>
            {failed ? "Non envoyée" : refused ? "Refusée" : p.trophy ? "Modification en attente" : "En attente"}
          </span>
        </div>
        <span className="n-hint">{p.game}</span>
        {failed && <p>{failed}</p>}
        {p.local && !failed && <p className="n-hint">Elle partira au retour du serveur.</p>}
        {refused && (
          <>
            {p.message && <p className="trophy-comment">{p.message}</p>}
            {p.by && <p className="n-hint">Réponse de {nameOf(view, p.by)}</p>}
          </>
        )}
      </div>
      <div className="trophy-line-actions">
        <button className="n-btn n-btn--sm" onClick={onEdit}>
          {refused || failed ? "Corriger" : "Modifier"}
        </button>
        <button className="n-btn n-btn--sm" disabled={locked} onClick={onWithdraw}>
          Retirer
        </button>
      </div>
    </li>
  );
}
