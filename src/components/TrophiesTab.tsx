// Onglet Trophées de la bibliothèque, en sous-onglets : tous les défis, ceux des autres joueurs,
// les miens, mes créations (demandes à valider, propositions), et l'aide. La recherche porte sur le sous-onglet
// ouvert.
import { useState } from "react";
import { backend, TrophiesView, Trophy, TrophyObtained } from "../api/backend";
import { MyProposal, myProposals, myReviews, myStep, shotUrl, useTrophies } from "../hooks/useTrophies";
import { Choice } from "./Choice";
import { SubTabs } from "./SubTabs";
import { nameOf, Opened, OpenedTrophy, playerOf, requestOf, shownPhoto, Status, TrophyCard, TrophyFrame, WonBy } from "./Trophies";
import { HelpInvite, TrophyHelp } from "./TrophyHelp";
import { NewTrophyButton, TrophyFormDialog } from "./TrophyForm";
import { RequestCard, stepName, trophyDate, useRun } from "./TrophyReview";

const RECENT = 6;
/** Photos montrées d'abord dans « Chez les autres ». */
const PAGE = 48;

export type TrophySub = "tous" | "autres" | "miens" | "creations" | "aide";

interface Page {
  view: TrophiesView;
  /** Recherche, en minuscules ; vide : tout. */
  query: string;
  open: (o: Opened) => void;
}

const found = (query: string, ...texts: string[]) => !query || texts.join(" ").toLocaleLowerCase("fr").includes(query);

export function TrophiesTab({ query, sub, onSub }: { query: string; sub: TrophySub; onSub: (sub: TrophySub) => void }) {
  const { view, error } = useTrophies();
  const [opened, setOpened] = useState<Opened>(null);
  const page = view?.data && { view, query, open: setOpened };
  return (
    <div className="trophies">
      <SubTabs
        label="Trophées"
        value={sub}
        onChange={onSub}
        tabs={[
          { id: "tous", label: "Tous" },
          { id: "autres", label: "Chez les autres" },
          { id: "miens", label: "Mes trophées" },
          { id: "creations", label: "Mes créations", alert: myReviews(view).length },
          { id: "aide", label: "Comment ça marche" },
        ]}
      />
      {sub === "aide" ? <TrophyHelp /> : <HelpInvite onOpen={() => onSub("aide")} />}
      {sub !== "aide" && <Status view={view} error={error} />}
      {page && sub === "tous" && <All {...page} />}
      {page && sub === "autres" && <Others {...page} />}
      {page && sub === "miens" && <Mine {...page} />}
      {page && sub === "creations" && <Creations {...page} />}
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
      <div className="fiches-toolbar">
        <NewTrophyButton view={view} />
      </div>
      {trophies.length === 0 && <p className="lib-empty">{query ? "Aucun trophée ne correspond." : "Aucun trophée pour l'instant. Lancez le premier défi."}</p>}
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

function Others({ view, query, open }: Page) {
  const data = view.data!;
  const [player, setPlayer] = useState("");
  const [all, setAll] = useState(false);
  // Du plus récent au plus ancien : l'ordre du serveur.
  const others = data.obtained.flatMap((o) => {
    const trophy = data.trophies.find((t) => t.id === o.trophy);
    return trophy && o.account !== data.me ? [{ o, trophy, name: playerOf(view, o.account).username }] : [];
  });
  const players = new Map(others.map((x) => [String(x.o.account), x.name]));
  const list = others.filter((x) => (!player || String(x.o.account) === player) && found(query, x.trophy.title, x.trophy.game, x.name));
  const shown = all ? list : list.slice(0, PAGE);
  if (!others.length) return <p className="lib-empty">Aucun autre joueur n'a encore de trophée. Ses photos apparaîtront ici.</p>;
  return (
    <>
      {players.size > 1 && (
        <div className="fiches-toolbar trophy-who">
          <Choice
            value={player}
            placeholder="Joueur"
            options={[{ value: "", label: "Tous les joueurs" }, ...[...players].sort((a, b) => a[1].localeCompare(b[1], "fr")).map(([value, label]) => ({ value, label }))]}
            onChange={setPlayer}
          />
        </div>
      )}
      {list.length === 0 && <p className="lib-empty">Aucun trophée ne correspond.</p>}
      <ul className="trophy-strip">
        {shown.map(({ o, trophy }) => (
          <li key={`${o.trophy}-${o.account}`}>
            <WonBy view={view} obtained={o} title={trophy.title} onClick={() => open({ trophy: o.trophy, player: o.account })} />
          </li>
        ))}
      </ul>
      {list.length > shown.length && (
        <button className="n-link" onClick={() => setAll(true)}>
          Voir les {list.length} trophées
        </button>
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
      <div className={`fiches-toolbar${empty ? " trophy-empty" : ""}`}>
        <NewTrophyButton view={view} />
      </div>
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
