// Formulaire d'un trophée, le même partout : écran admin (`AdminTrophiesPanel.tsx`) et onglet
// Trophées (`TrophyFormDialog` : créer, proposer, modifier, corriger une proposition).
import { ReactNode, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { backend, errorMessage, Game, TrophiesAdmin, TrophiesView, Trophy, TrophyText } from "../api/backend";
import { MyProposal, myProposals, reloadTrophies } from "../hooks/useTrophies";
import { Dialog } from "./Dialog";
import { RankPicker, RankTag } from "./TrophyRank";
import { HelpLink } from "./TrophyHelp";
import "./Trophies.css";
import "./AdminTrophiesPanel.css";
import "./Fiches.css";

export interface Draft extends Omit<TrophyText, "rom"> {
  /** `null` : nouveau trophée. */
  id: string | null;
  rom: number | null;
  /** Empreinte de la version de départ. */
  print?: string;
}

export const NEW: Draft = { id: null, rom: null, game: "", title: "", description: "", steps: [{ text: "" }] };

/** Début commun, partie de chaque version, fin commune (mot par mot). */
function difference(a: string, b: string): [string, string, string, string] {
  const [x, y] = [a.split(/(\s+)/), b.split(/(\s+)/)];
  let start = 0;
  while (start < Math.min(x.length, y.length) && x[start] === y[start]) start++;
  let end = 0;
  while (end < Math.min(x.length, y.length) - start && x[x.length - 1 - end] === y[y.length - 1 - end]) end++;
  const cut = (w: string[], from: number, to: number) => w.slice(from, to).join("");
  return [cut(x, 0, start), cut(x, start, x.length - end), cut(y, start, y.length - end), cut(x, x.length - end, x.length)];
}

/** Deux versions d'un trophée côte à côte, ce qui change surligné. */
export function Versions({ before, after, labels }: { before: TrophyText; after: TrophyText; labels: [string, string] }) {
  const mark = (a: string, b: string, side: 0 | 1): ReactNode => {
    const [start, old, neuf, end] = difference(a, b);
    const mid = side ? neuf : old;
    return (
      <>
        {start}
        {mid && <mark>{mid}</mark>}
        {end}
      </>
    );
  };
  const column = (side: 0 | 1) => {
    const [mine, other] = side ? [after, before] : [before, after];
    const pair = (own: string, theirs: string) => (side ? mark(theirs, own, 1) : mark(own, theirs, 0));
    return (
      <div className="trophy-version">
        <span className="n-label">{labels[side]}</span>
        <strong>{pair(mine.title, other.title)}</strong>
        {(mine.rank ?? null) !== (other.rank ?? null) && <span>Rang : {mine.rank ? <RankTag rank={mine.rank} word /> : "aucun"}</span>}
        {mine.rom !== other.rom && <span>Jeu : {pair(mine.game, other.game)}</span>}
        {mine.description && <p className="trophy-full">{pair(mine.description, other.description)}</p>}
        {mine.steps.some((s) => s.text) && (
          <ol>
            {mine.steps.map((s, i) => {
              const same = other.steps.find((o) => o.id && o.id === s.id);
              return (
                <li key={s.id ?? `n${i}`}>
                  {same ? pair(s.text, same.text) : <mark>{s.text || "Étape"}</mark>}
                  {!same && <span className="n-hint"> {side ? "ajoutée" : "retirée"}</span>}
                </li>
              );
            })}
          </ol>
        )}
      </div>
    );
  };
  return (
    <div className="trophy-versions">
      {column(0)}
      {column(1)}
    </div>
  );
}

/** Demandes et validations qui disparaîtraient avec les étapes retirées. */
export function losses(data: TrophiesAdmin, trophy: Trophy | undefined, steps: { id?: string }[]): string | null {
  const gone = trophy?.steps.filter((s) => !steps.some((x) => x.id === s.id)) ?? [];
  const states = data.players.flatMap((p) => gone.map((s) => p.progress[trophy!.id]?.steps[s.id] ?? {}));
  const [asked, valid] = [states.filter((s) => s.pending).length, states.filter((s) => s.valid).length];
  if (!asked && !valid) return null;
  const count = (n: number, word: string) => `${n} ${word}${n > 1 ? "s" : ""}`;
  return `Étape retirée : ${[asked && count(asked, "demande en attente"), valid && count(valid, "validation")].filter(Boolean).join(" et ")} ${asked + valid > 1 ? "seront perdues" : "sera perdue"}. Les joueurs concernés seront prévenus.`;
}

export function TrophyForm({
  draft,
  heading,
  save = "Enregistrer",
  locked,
  fixedGame,
  latest,
  known,
  warn,
  onSave,
  onClose,
}: {
  draft: Draft;
  heading?: string;
  save?: string;
  locked: boolean;
  /** Trophée publié modifié par son auteur : le jeu ne change plus. */
  fixedGame?: boolean;
  /** Version actuelle, relue pendant qu'on écrit : si elle a changé, on la montre avant d'enregistrer. */
  latest?: TrophyText & { print?: string };
  /** Trophées existants, montrés sous le jeu choisi pour éviter les doublons. */
  known?: Trophy[];
  /** Ce que ces étapes feraient perdre. */
  warn?: (steps: Draft["steps"]) => string | null;
  /** Vrai : enregistré. `print` : empreinte de la version de départ. */
  onSave: (text: TrophyText, print?: string) => Promise<boolean>;
  onClose: () => void;
}) {
  const [form, setForm] = useState(draft);
  const single = form.steps.length === 1;
  const moved = !!latest?.print && !!form.print && latest.print !== form.print;
  const ready = !moved && form.rom !== null && form.title.trim() && form.rank && (single || form.steps.every((s) => s.text.trim()));
  const setSteps = (steps: Draft["steps"]) => setForm({ ...form, steps });
  const same = known?.filter((t) => t.rom === form.rom && t.id !== draft.id && !t.archived) ?? [];
  const warning = warn?.(form.steps);
  async function submit() {
    const { rom, game, title, description, steps, rank } = form;
    if (rom !== null && (await onSave({ rom, game, title, description, steps, rank }, form.print))) onClose();
  }
  return (
    <div className="fiches-form">
      {heading && <h3 className="n-section-title">{heading}</h3>}
      <GamePicker rom={form.rom} name={form.game} fixed={fixedGame} onChange={(rom, game) => setForm({ ...form, rom, game })} />
      {same.length > 0 && (
        <div className="n-field">
          <span className="n-label">Trophées déjà créés sur ce jeu</span>
          <ul className="trophy-known">
            {same.map((t) => (
              <li key={t.id}>
                {t.title}
                {t.description && <span className="n-hint"> : {t.description}</span>}
              </li>
            ))}
          </ul>
        </div>
      )}
      <label className="n-field">
        <span className="n-label">Titre</span>
        <input className="n-input" maxLength={100} value={form.title} onChange={(e) => setForm({ ...form, title: e.target.value })} />
      </label>
      <label className="n-field">
        <span className="n-label">Description</span>
        <textarea className="n-input" rows={3} maxLength={1000} value={form.description} onChange={(e) => setForm({ ...form, description: e.target.value })} />
      </label>
      <RankPicker value={form.rank} onChange={(rank) => setForm({ ...form, rank })} />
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
          {form.steps.some((s) => !s.text.trim()) && <p className="n-hint">Chaque étape doit avoir un texte.</p>}
          {draft.id && <p className="n-hint">Une étape retirée disparaît aussi des albums. Ceux qui ont le trophée le gardent.</p>}
        </fieldset>
      )}
      <div className="fiches-toolbar">
        <button className="n-btn n-btn--sm" disabled={form.steps.length >= 30} onClick={() => setSteps([...form.steps, { text: "" }])}>
          {single ? "Découper en étapes" : "Ajouter une étape"}
        </button>
      </div>
      {warning && <p className="n-alert">{warning}</p>}
      {moved && latest && (
        <div className="n-notice trophy-moved" role="alert">
          <p>Le texte a changé entre-temps. Voici la dernière version.</p>
          <Versions before={latest} after={{ ...form, rom: form.rom ?? latest.rom }} labels={["Dernière version", "Votre texte"]} />
          <div className="fiches-toolbar">
            <button className="n-btn n-btn--sm" onClick={() => setForm({ ...form, ...latest, id: form.id })}>
              Reprendre la dernière version
            </button>
            <button
              className="n-btn n-btn--sm"
              // Une étape retirée entre-temps redevient une étape neuve.
              onClick={() => setForm({ ...form, print: latest.print, steps: form.steps.map((s) => (latest.steps.some((l) => l.id === s.id) ? s : { text: s.text })) })}
            >
              Garder mon texte
            </button>
          </div>
        </div>
      )}
      <div className="fiches-toolbar">
        <button className="n-btn" disabled={locked || !ready} onClick={() => void submit()}>
          {save}
        </button>
        <button className="n-btn" onClick={onClose}>
          Annuler
        </button>
      </div>
    </div>
  );
}

function GamePicker({ rom, name, fixed, onChange }: { rom: number | null; name: string; fixed?: boolean; onChange: (rom: number | null, name: string) => void }) {
  const [term, setTerm] = useState("");
  const [games, setGames] = useState<Pick<Game, "id" | "name">[]>([]);
  const [offline, setOffline] = useState(false);
  useEffect(() => {
    if (term.trim().length < 2) return setGames([]);
    let alive = true;
    const later = window.setTimeout(() => {
      backend
        .searchGames(term.trim())
        .then((g) => {
          setOffline(false);
          return g;
        })
        .catch(async () => {
          setOffline(true);
          const word = term.trim().toLocaleLowerCase("fr");
          return ((await backend.libraryCached())?.games ?? []).filter((g) => g.name.toLocaleLowerCase("fr").includes(word));
        })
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
          {!fixed && (
            <button className="n-link" onClick={() => onChange(null, "")}>
              Changer de jeu
            </button>
          )}
        </div>
      </div>
    );
  return (
    <div className="n-field">
      <label className="n-field">
        <span className="n-label">Jeu</span>
        <input className="n-input" type="search" value={term} placeholder="Nom du jeu" onChange={(e) => setTerm(e.target.value)} />
      </label>
      {offline && <p className="n-hint">Serveur injoignable : recherche dans les jeux déjà connus de ce PC.</p>}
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

// ---------------------------------------------------------------- onglet Trophées

/** Administrateur : crée ou modifie tout de suite. Joueur : propose, ou corrige sa proposition. */
export function TrophyFormDialog({ view, trophy, proposal, game, onClose }: { view: TrophiesView; trophy?: Trophy; proposal?: MyProposal; game?: { rom: number; name: string }; onClose: () => void }) {
  const direct = !!view.data?.admin && !proposal;
  // Une seule modification en attente par trophée : on reprend celle qui existe.
  const from = proposal ?? (direct || !trophy ? undefined : myProposals(view).find((p) => p.trophy === trophy.id));
  const current = trophy ?? view.data?.trophies.find((t) => t.id === from?.trophy);
  const [draft] = useState<Draft>(() => {
    const text = from ?? current ?? { ...NEW, rom: game?.rom ?? null, game: game?.name ?? "" };
    return { id: current?.id ?? null, rom: text.rom, game: text.game, title: text.title, description: text.description, steps: text.steps, rank: text.rank, print: from?.seen ?? current?.print };
  });
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  /** Identifiant de la proposition envoyée, et sa copie d'ici tant que le serveur ne l'a pas acceptée. */
  const [sent, setSent] = useState<string | null>(null);
  const waiting = view.waitingProposals.find((p) => p.id === sent);
  const locked = direct && view.offline;
  // Ce qu'une étape retirée ferait perdre ; illisible, le formulaire le dit seulement en général.
  const [all, setAll] = useState<TrophiesAdmin | null>(null);
  const counted = direct && !!draft.id;
  useEffect(() => {
    if (counted) void backend.trophiesAdmin().then(setAll, () => undefined);
  }, [counted, view]);

  async function save(text: TrophyText, print?: string): Promise<boolean> {
    setBusy(true);
    setError(null);
    try {
      if (direct) await backend.trophySave(draft.id, { ...text, seen: print });
      else setSent(await backend.trophyPropose({ ...text, id: from?.id ?? "", trophy: draft.id, seen: print ?? null }));
      return direct;
    } catch (e) {
      setError(errorMessage(e));
      reloadTrophies(); // changé entre-temps : le formulaire montre la dernière version
      return false;
    } finally {
      setBusy(false);
    }
  }

  return createPortal(
    sent ? (
      <Dialog
        title={waiting?.error ? "Proposition non envoyée" : "Proposition enregistrée"}
        onClose={onClose}
        actions={
          <button className="n-btn" onClick={onClose}>
            Fermer
          </button>
        }
      >
        {waiting?.error ? (
          <>
            <p className="n-alert">{waiting.error}</p>
            <p>Votre texte est gardé dans l'onglet Trophées, partie « Mes créations » : vous pourrez le renvoyer.</p>
          </>
        ) : (
          <p>
            {view.offline ? "Elle partira au retour du serveur, puis un administrateur la lira." : waiting ? "Envoi au serveur…" : "Un administrateur va la lire."} Vous suivrez sa réponse dans l'onglet Trophées, partie « Mes créations ».
          </p>
        )}
      </Dialog>
    ) : (
      <Dialog title={draft.id ? "Modifier le trophée" : direct ? "Créer un trophée" : "Proposer un trophée"} className="trophy-request" onClose={onClose}>
        {!direct && <p>{draft.id ? "Un administrateur doit accepter la modification. En attendant, tout le monde voit l'ancienne version." : "Un administrateur lit votre défi avant de le publier. Ensuite, c'est vous qui validez les réussites des autres."}</p>}
        {locked && <p className="n-notice">Serveur injoignable : l'enregistrement demande une connexion.</p>}
        <TrophyForm
          draft={draft}
          save={direct ? (draft.id ? "Enregistrer" : "Publier") : "Proposer"}
          locked={busy || locked}
          fixedGame={!direct && !!draft.id}
          latest={current}
          known={view.data?.trophies}
          warn={all ? (steps) => losses(all, current, steps) : undefined}
          onSave={save}
          onClose={onClose}
        />
        {error && <p className="n-alert">{error}</p>}
        <HelpLink at="creer" />
      </Dialog>
    ),
    document.body,
  );
}

/** « Proposer un trophée », ou « Créer un trophée » pour un administrateur. */
export function NewTrophyButton({ view, game }: { view: TrophiesView; game?: { rom: number; name: string } }) {
  const [open, setOpen] = useState(false);
  if (!view.data?.admin && !view.data?.proposals) return null; // gestionnaire trop ancien
  return (
    <>
      <button className="n-btn" onClick={() => setOpen(true)}>
        {view.data.admin ? "Créer un trophée" : "Proposer un trophée"}
      </button>
      {open && <TrophyFormDialog view={view} game={game} onClose={() => setOpen(false)} />}
    </>
  );
}
