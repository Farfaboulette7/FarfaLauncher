// Bas de l'onglet Trophées : derniers avis et derniers jeux de chaque joueur. Tout vient de la
// lecture des trophées (`useTrophies`), donc aussi hors ligne, avec les dernières données connues.
import { useEffect } from "react";
import { backend, formatPlaytime, type Game } from "../api/backend";
import { useOffline } from "../offline";
import { useTrophies } from "../hooks/useTrophies";
import { dateOf, REVIEW_TITLE, ScoreLine, scoresOf } from "./CommunityTab";
import { PlayerAvatar } from "./FriendsMenu";
import { ago } from "./StatsDialog";
import "./Activity.css";

export function ActivitySection({
  known,
  addGames,
  onOpenGame,
}: {
  known: (id: number) => Game | undefined;
  /** Fait connaître à la bibliothèque des jeux qu'elle n'a pas encore. */
  addGames: (games: Game[]) => void;
  onOpenGame: (romId: number, from: HTMLElement) => void;
}) {
  const activity = useTrophies().view?.data?.activity;
  const missing = [...new Set([...(activity?.reviews ?? []), ...(activity?.players ?? []).flatMap((p) => p.games)].map((x) => x.romId))].filter((id) => !known(id));
  const key = missing.join(",");
  const offline = useOffline();
  useEffect(() => {
    if (missing.length) backend.gamesByIds(missing).then(addGames).catch(() => undefined);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, offline]);

  // Jeu retiré de RomM, ou caché à ce joueur : pas de ligne.
  const reviews = (activity?.reviews ?? []).filter((r) => known(r.romId));
  const players = (activity?.players ?? []).map((p) => ({ ...p, games: p.games.filter((g) => known(g.romId)) })).filter((p) => p.games.length);
  const link = (romId: number) => (
    <button className="n-link activity-game" onClick={(e) => onOpenGame(romId, e.currentTarget)}>
      {known(romId)?.name}
    </button>
  );
  if (!reviews.length && !players.length) return null;
  return (
    <div className="activity">
      {reviews.length > 0 && (
        <section>
          <h3 className="lib-day-title">Derniers avis</h3>
          <ul>
            {reviews.map((r) => (
              <li key={r.key}>
                <PlayerAvatar player={r} />
                <div>
                  <p className="activity-line">
                    {link(r.romId)}
                    <span className="n-hint">
                      {r.username}, le {dateOf(r.at)}
                    </span>
                  </p>
                  {r.title !== REVIEW_TITLE && <p>{r.title}</p>}
                  <ScoreLine s={scoresOf(r)} />
                  {r.content && <p className="activity-text">{r.content}</p>}
                </div>
              </li>
            ))}
          </ul>
        </section>
      )}
      {players.length > 0 && (
        <section>
          <h3 className="lib-day-title">Derniers jeux</h3>
          <ul>
            {players.map((p) => (
              <li key={p.id}>
                <PlayerAvatar player={p} />
                <div>
                  <p>{p.username}</p>
                  {p.games.map((g) => (
                    <p key={g.romId} className="activity-line">
                      {link(g.romId)}
                      <span className="n-hint">
                        {g.last ? `${ago(g.last)}, ` : ""}
                        {formatPlaytime(g.totalMs)} en tout
                      </span>
                    </p>
                  ))}
                </div>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
