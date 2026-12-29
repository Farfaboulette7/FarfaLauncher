// Rang d'un trophée : sa difficulté, de C à S, choisie par son auteur et corrigée par un administrateur.
// Un trophée d'avant la 1.5.6 n'en a pas : rien ne s'affiche.
import { Trophy, TrophyRank } from "../api/backend";

export const RANKS: Record<TrophyRank, { word: string; hint: string }> = {
  C: { word: "Cool !", hint: "Accessible à tous." },
  B: { word: "Badass !", hint: "Demande de l'entraînement." },
  A: { word: "Apocalyptic !", hint: "Très difficile." },
  S: { word: "Savage !", hint: "Presque impossible." },
};
const EASY_FIRST = Object.keys(RANKS) as TrophyRank[];

/** Plus grand : plus difficile. Sans rang : 0. */
export const rankLevel = (t: Pick<Trophy, "rank">) => (t.rank ? EASY_FIRST.indexOf(t.rank) + 1 : 0);

/** Du plus difficile au plus simple, et combien de trophées de chaque. */
export const countByRank = (trophies: Pick<Trophy, "rank">[]) => [...EASY_FIRST].reverse().map((rank) => ({ rank, count: trophies.filter((t) => t.rank === rank).length }));

/** La lettre sur sa couleur, avec son cri si `word`. `plain` : sans couleur, trophée pas encore obtenu. */
export function RankTag({ rank, word = false, plain = false }: { rank?: TrophyRank | null; word?: boolean; plain?: boolean }) {
  const known = rank && RANKS[rank];
  if (!known) return null;
  return (
    <span className={`rank${plain ? " is-plain" : ""}`} data-rank={plain ? undefined : rank} title={`Rang ${rank}, ${known.word}`}>
      <span className="rank-letter">{rank}</span>
      {word && <span className="rank-word">{known.word}</span>}
    </span>
  );
}

export function RankPicker({ value, onChange }: { value?: TrophyRank | null; onChange: (rank: TrophyRank) => void }) {
  return (
    <fieldset className="trophy-choice">
      <legend className="n-label">Rang</legend>
      <div className="fiches-toolbar">
        {EASY_FIRST.map((r) => (
          <button key={r} type="button" className="n-btn n-btn--sm rank-pick" aria-pressed={value === r} onClick={() => onChange(r)}>
            <RankTag rank={r} />
            {RANKS[r].word}
          </button>
        ))}
      </div>
      <p className="n-hint rank-hint">{value ? RANKS[value].hint : "Choisissez la difficulté du défi."}</p>
    </fieldset>
  );
}

/** Les trophées obtenus par un joueur, comptés par rang. */
export function RankSummary({ trophies }: { trophies: Trophy[] }) {
  const without = trophies.filter((t) => !rankLevel(t)).length;
  return (
    <ul className="rank-summary" aria-label="Trophées par rang">
      {countByRank(trophies).map(({ rank, count }) => (
        <li key={rank} className={count ? undefined : "is-none"}>
          <RankTag rank={rank} word />
          <strong>{count}</strong>
        </li>
      ))}
      {without > 0 && (
        <li>
          Sans rang <strong>{without}</strong>
        </li>
      )}
    </ul>
  );
}
