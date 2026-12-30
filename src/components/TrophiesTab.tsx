// Onglet Trophées de la bibliothèque, en sous-onglets : tous les défis, les joueurs et leurs trophées,
// les miens, mes créations (demandes à valider, propositions), et l'aide. La recherche porte sur le sous-onglet
// ouvert.
import { useRef, useState } from "react";
import { backend, TrophiesView, Trophy } from "../api/backend";
import { useReveal } from "../reveal";
import { MyProposal, myProposals, myReviews, myStep, offeredTrophies, shotUrl, useTrophies } from "../hooks/useTrophies";
import { Choice } from "./Choice";
import { PlayerAvatar } from "./FriendsMenu";
import { SubTabs } from "./SubTabs";
import { Opened, OpenedTrophy, playerOf, requestOf, Status, TrophyFrame, TrophyGrid, WonBy } from "./Trophies";
import { HelpInvite, TrophyHelp } from "./TrophyHelp";
import { NewTrophyButton, TrophyFormDialog } from "./TrophyForm";
import { countByRank, rankLevel, RankSummary, RankTag } from "./TrophyRank";
import { RequestCard, stepName, trophyDate, useRun } from "./TrophyReview";
import { VideoUploads } from "./TrophyVideo";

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

/** Sections par jeu. Le compte porte sur tout le jeu, même quand la liste est filtrée. */
function ByGame({ view, trophies, open }: Omit<Page, "query"> & { trophies: Trophy[] }) {
  const mine = view.data!.mine;
  const offered = offeredTrophies(view);
  const games = new Map<number, Trophy[]>();
  for (const t of trophies) games.set(t.rom, [...(games.get(t.rom) ?? []), t]);
  return [...games].map(([rom, list]) => {
    const all = offered.filter((t) => t.rom === rom);
    return (
      <section key={rom}>
        <h3 className="lib-day-title">
          {list[0].game || "Jeu"}
          <span className="lib-day-count">
            {all.filter((t) => mine[t.id]?.obtained).length} sur {all.length}
          </span>
        </h3>
        <TrophyGrid view={view} trophies={list} open={open} />
      </section>
    );
  });
}

/** `onSlide` : fait partir la page affichée (1 : vers la droite), puis en change. */
export function TrophiesTab({ query, sub, onSub, onSlide }: { query: string; sub: TrophySub; onSub: (sub: TrophySub) => void; onSlide: (dir: number, next: () => void) => void }) {
  const { view, error } = useTrophies();
  const [opened, setOpened] = useState<Opened>(null);
  /** Joueur ouvert dans « Chez les autres ». */
  const [player, setPlayer] = useState<number | null>(null);
  const [sort, setSort] = useState("nom"); // ordre des joueurs, gardé au retour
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
        {page && sub === "autres" && <Others {...page} sort={sort} onSort={setSort} player={player} last={last.current} onPlayer={(id) => (id === page.view.data?.me ? changeSub("miens") : openPlayer(id))} />}
        {page && sub === "miens" && <Mine {...page} />}
        {page && sub === "creations" && <Creations {...page} />}
      </div>
      {view && <OpenedTrophy view={view} opened={opened} onClose={() => setOpened(null)} />}
    </div>
  );
}

// ---------------------------------------------------------------- tous

const SHOWN = [
  { value: "tous", label: "Tous les trophées" },
  { value: "restants", label: "À débloquer" },
  { value: "obtenus", label: "Obtenus" },
];
const ORDERS = [
  { value: "jeu", label: "Ordre du jeu" },
  { value: "durs", label: "Plus difficiles d'abord" },
  { value: "faciles", label: "Plus faciles d'abord" },
];

function All({ view, query, open }: Page) {
  const data = view.data!;
  const [shown, setShown] = useState("tous");
  const [order, setOrder] = useState("jeu");
  const matching = offeredTrophies(view).filter((t) => found(query, t.title, t.game));
  const trophies = matching.filter((t) => shown === "tous" || (shown === "obtenus") === !!data.mine[t.id]?.obtained);
  // « Ordre du jeu » : celui choisi par l'administrateur. Sans rang : toujours à la fin.
  if (order !== "jeu") trophies.sort((a, b) => Number(!rankLevel(a)) - Number(!rankLevel(b)) || (rankLevel(b) - rankLevel(a)) * (order === "durs" ? 1 : -1));
  // Une carte par joueur, même pour un trophée obtenu ensemble : de la place pour tout un groupe.
  const recent = (query ? [] : data.obtained).flatMap((o) => data.trophies.filter((t) => t.id === o.trophy).map((trophy) => ({ o, trophy }))).slice(0, 2 * RECENT);
  return (
    <>
      {matching.length === 0 && <p className="lib-empty">{query ? "Aucun trophée ne correspond." : "Aucun trophée pour l'instant. Lancez le premier défi dans « Mes créations »."}</p>}
      {recent.length > 0 && (
        <section>
          <h3 className="lib-day-title">Derniers obtenus</h3>
          <ul className="trophy-strip">
            {recent.map(({ o, trophy }) => (
              <li key={`${o.trophy}-${o.account}`}>
                <WonBy view={view} obtained={o} trophy={trophy} named onClick={() => open({ trophy: trophy.id, player: o.account })} />
              </li>
            ))}
          </ul>
        </section>
      )}
      {matching.length > 0 && (
        <div className="trophy-filters">
          <Choice value={shown} placeholder="Afficher" options={SHOWN} onChange={setShown} />
          <Choice value={order} placeholder="Trier" options={ORDERS} onChange={setOrder} />
        </div>
      )}
      {matching.length > 0 && trophies.length === 0 && <p className="lib-empty">{shown === "obtenus" ? "Vous n'avez encore aucun de ces trophées." : "Vous avez déjà tous ces trophées."}</p>}
      <ByGame view={view} trophies={trophies} open={open} />
    </>
  );
}

// ---------------------------------------------------------------- chez les autres

const SORTS = [{ value: "nom", label: "Joueurs par nom" }, ...countByRank([]).map(({ rank }) => ({ value: rank as string, label: `Le plus de trophées ${rank}` }))];

const plural = (n: number, word: string) => `${n}\u00a0${word}${n > 1 ? "s" : ""}`;

function Others({ view, query, open, sort, onSort, player, last, onPlayer }: Page & { sort: string; onSort: (sort: string) => void; player: number | null; last: number | null; onPlayer: (id: number | null) => void }) {
  const data = view.data!;
  const [all, setAll] = useState(false);
  const people = data.players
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
    .map((p) => ({ ...p, ranks: countByRank(p.won.map((x) => x.trophy)) }));
  const wantedRank = (p: (typeof people)[number]) => p.ranks.find((r) => r.rank === sort)?.count ?? 0;
  people.sort((a, b) => wantedRank(b) - wantedRank(a) || a.username.localeCompare(b.username, "fr"));
  if (!people.some((p) => p.id !== data.me)) return <p className="lib-empty">Aucun autre joueur n'a encore de trophée. Ils apparaîtront ici.</p>;

  const opened = people.find((p) => p.id === player && p.id !== data.me);
  if (!opened) {
    const list = people.filter((p) => found(query, p.username, ...[...p.won.map((x) => x.trophy), ...p.created].flatMap((t) => [t.title, t.game])));
    return (
      <section>
        <h3 className="lib-day-title">
          Joueurs<span className="lib-day-count">{list.length}</span>
        </h3>
        <div className="trophy-filters">
          <Choice value={sort} placeholder="Trier" options={SORTS} onChange={onSort} />
        </div>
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
                  <strong className="trophy-title" title={p.username}>
                    {p.username}
                  </strong>
                  <span>
                    {plural(p.won.length, "obtenu")}, {plural(p.created.length, "créé")}
                  </span>
                </span>
                <span className="trophy-tally">
                  {p.ranks.map(({ rank, count }) => (
                    <span key={rank} className={count ? undefined : "is-none"}>
                      <RankTag rank={rank} />
                      {count}
                    </span>
                  ))}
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
      {opened.won.length > 0 && <RankSummary trophies={opened.won.map((x) => x.trophy)} />}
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
                <WonBy view={view} obtained={o} trophy={trophy} onClick={() => open({ trophy: o.trophy, player: o.account })} />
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
          <TrophyGrid view={view} trophies={created} open={open} />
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
  const recent = won.slice(0, RECENT).flatMap((trophy) => data.obtained.filter((o) => o.trophy === trophy.id && o.account === data.me).map((o) => ({ o, trophy })));
  const asked = matching.flatMap((trophy) =>
    trophy.steps.flatMap((s) => {
      const state = myStep(view, trophy, s.id);
      const request = state.pending ?? state.refused;
      return request ? [{ trophy, step: s.id, state, request }] : [];
    }),
  );
  if (!won.length && !asked.length && !view.videos.length)
    return <p className="lib-empty">{query ? "Aucun trophée ne correspond." : "Vous n'avez pas encore de trophée. Ouvrez un défi dans « Tous », puis proposez votre capture."}</p>;
  return (
    <>
      {!query && <VideoUploads view={view} />}
      {!query && won.length > 0 && (
        <>
          <RankSummary trophies={won} />
          <section>
            <h3 className="lib-day-title">Derniers obtenus</h3>
            <ul className="trophy-strip">
              {recent.map(({ o, trophy }) => (
                <li key={trophy.id}>
                  <WonBy view={view} obtained={o} trophy={trophy} onClick={() => open({ trophy: trophy.id })} />
                </li>
              ))}
            </ul>
          </section>
        </>
      )}
      <ByGame view={view} trophies={won} open={open} />
      {asked.length > 0 && (
        <section>
          <h3 className="lib-day-title">
            Mes demandes<span className="lib-day-count">{asked.length}</span>
          </h3>
          <ul className="trophy-strip">
            {asked.map(({ trophy, step, state, request }) => (
              <li key={`${trophy.id}-${step}`}>
                <button className="trophy-won" onClick={() => open({ trophy: trophy.id })}>
                  <TrophyFrame url={state.file ? `capture:${state.file}` : shotUrl(view.server, request.shot)} won={false} rank={trophy.rank} />
                  <strong className="trophy-title">{trophy.title}</strong>
                  {stepName(trophy, step) && <span>{stepName(trophy, step)}</span>}
                  <span>
                    <span className={`inbox-status is-${state.pending && !state.local?.error ? "wait" : "error"}`}>{state.local?.error ? "Non envoyée" : state.pending ? "Pré-validé" : "Refusée"}</span>
                  </span>
                  {(state.local?.error || request.message) && <span className="trophy-desc">{state.local?.error || request.message}</span>}
                  {!state.pending && request.by && <span className="n-hint">par {playerOf(view, request.by).username}</span>}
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
          <TrophyGrid view={view} trophies={active} open={open} />
        </section>
      )}
      {archived.length > 0 && (
        <section>
          <h3 className="lib-day-title">
            Archivés<span className="lib-day-count">{archived.length}</span>
          </h3>
          <TrophyGrid view={view} trophies={archived} open={open} />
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
                  {data.trophies.find((t) => t.id === d.trophy)?.title}, demande de {playerOf(view, d.account).username} {d.action} par {playerOf(view, d.by).username}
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
          <RankTag rank={p.rank} />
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
            {p.by && <p className="n-hint">Réponse de {playerOf(view, p.by).username}</p>}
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
