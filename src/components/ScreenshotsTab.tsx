// Onglet « Captures » d'un jeu : celles du joueur, gardées sur ce PC, celles des trophées, gardées par
// RomM (src-tauri/src/shots.rs), et l'import d'images.
import { useCallback, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open as openFiles } from "@tauri-apps/plugin-dialog";
import { backend, errorMessage, GameShot } from "../api/backend";
import { useCachedImage } from "../hooks/useCachedImage";
import { Dialog } from "./Dialog";
import { HotkeySetting } from "./HotkeySetting";
import { Lightbox } from "./Lightbox";
import { openSteps, useTrophies } from "../hooks/useTrophies";
import { ProposeDialog } from "./TrophyRequest";
import "./ScreenshotsTab.css";

const PER_PAGE = 12;

export function shotDate(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : d.toLocaleDateString("fr-FR", { day: "numeric", month: "long", year: "numeric" });
}

export function ScreenshotsTab({ romId }: { romId: number }) {
  const [list, setList] = useState<{ shots: GameShot[]; offline: boolean } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [mine, setMine] = useState(false);
  const [page, setPage] = useState(0);
  /** Adresse de la capture ouverte en grand (sa place change si une autre arrive). */
  const [open, setOpen] = useState<string | null>(null);
  const [removing, setRemoving] = useState<GameShot | null>(null);
  /** Capture proposée pour un trophée. */
  const [proposing, setProposing] = useState<GameShot | null>(null);
  const { view: trophies } = useTrophies();
  const proposable = trophies?.data?.trophies.some((t) => t.rom === romId && openSteps(trophies, t).length > 0);
  /** Captures d'une demande de trophée pas encore partie. */
  const waiting = trophies?.waiting.flatMap((r) => (r.error ? [] : r.steps.map((s) => s.file))) ?? [];
  const [imported, setImported] = useState<GameShot[]>([]);
  const [importing, setImporting] = useState(false);
  const [dropping, setDropping] = useState(false);

  const load = useCallback(() => {
    backend
      .shotsList(romId)
      .then((l) => {
        setList(l);
        setError(null);
      })
      .catch((e) => setError(errorMessage(e)));
  }, [romId]);

  useEffect(() => {
    load();
    const off = [listen("shots-changed", load), listen("capture", load)];
    return () => off.forEach((p) => void p.then((f) => f()));
  }, [load]);

  /** Prépare des images, puis ouvre la fenêtre de confirmation. */
  const prepare = useCallback(async (job: () => Promise<{ name: string; shot: GameShot | null; error: { message: string } | null }[]>) => {
    setImporting(true);
    setError(null);
    try {
      const done = await job();
      setImported((before) => [...before, ...done.flatMap((d) => (d.shot ? [d.shot] : []))]);
      const failed = done.filter((d) => d.error);
      if (failed.length) setError(`Images non importées : ${failed.map((d) => d.name).join(", ")}. Formats acceptés : JPEG, PNG et WebP.`);
    } catch (e) {
      setError(errorMessage(e));
    }
    setImporting(false);
  }, []);

  // Images déposées sur la page ou collées.
  useEffect(() => {
    const off = getCurrentWebview().onDragDropEvent(({ payload }) => {
      setDropping(payload.type === "enter" || payload.type === "over");
      if (payload.type === "drop" && payload.paths.length) void prepare(() => backend.shotsImport(payload.paths));
    });
    const onPaste = (e: ClipboardEvent) => {
      const files = [...(e.clipboardData?.files ?? [])].filter((f) => f.type.startsWith("image/"));
      if (!files.length) return;
      e.preventDefault();
      const read = async (f: File) => backend.shotImportBytes(new Uint8Array(await f.arrayBuffer()));
      void prepare(() =>
        Promise.all(files.map((f) => read(f).then((shot) => ({ name: "image collée", shot, error: null }), (e) => ({ name: "image collée", shot: null, error: { message: errorMessage(e) } })))),
      );
    };
    window.addEventListener("paste", onPaste);
    return () => {
      void off.then((f) => f());
      window.removeEventListener("paste", onPaste);
    };
  }, [prepare]);

  async function choose() {
    const paths = await openFiles({ multiple: true, title: "Images à importer", filters: [{ name: "Images", extensions: ["jpg", "jpeg", "png", "webp"] }] });
    if (paths?.length) void prepare(() => backend.shotsImport(paths));
  }

  const shots = (list?.shots ?? []).filter((s) => !mine || s.mine);
  const pages = Math.max(1, Math.ceil(shots.length / PER_PAGE));
  const current = Math.min(page, pages - 1);
  const opened = shots.findIndex((s) => s.url === open);
  const shown = shots.slice(current * PER_PAGE, (current + 1) * PER_PAGE);

  return (
    <div className={`shots${dropping ? " shots--drop" : ""}`}>
      <div className="shots-head">
        <HotkeySetting action="capture" label="Capture" />
        <p className="n-hint">Vos captures restent sur cet ordinateur. Seules celles d'un trophée vont sur le serveur, visibles par tous les joueurs.</p>
        <div className="shots-tools">
          <button className="n-btn n-btn--sm" disabled={importing} onClick={() => void choose()}>
            {importing ? "Préparation…" : "Importer des images"}
          </button>
          <button
            className="n-btn n-btn--sm"
            aria-pressed={mine}
            onClick={() => {
              setMine(!mine);
              setPage(0);
            }}
          >
            Mes captures
          </button>
          {dropping && <strong>Déposez vos images ici</strong>}
        </div>
      </div>

      {error && <p className="n-alert">{error}</p>}
      {list?.offline && <p className="n-notice">Serveur injoignable : dernières captures connues. Celles d'un trophée partiront à son retour.</p>}
      {!list && !error && (
        <p className="n-hint">
          <span className="n-spinner" /> Chargement des captures…
        </p>
      )}
      {list && shots.length === 0 && (
        <p className="shots-empty">
          {mine ? "Vous n'avez pas encore de capture sur ce jeu." : "Aucune capture sur ce jeu."} Prenez-en une en jouant, ou importez une image : fichier, glisser-déposer ou coller.
        </p>
      )}

      <ul className="gd-shots">
        {shown.map((s) => (
          <li key={s.file ?? s.id} className="shot">
            <Thumb url={s.url} label={`Capture de ${s.username ?? "vous"}, ${shotDate(s.date)}`} onClick={() => setOpen(s.url)} />
            <p className="shot-who">
              <span className="shot-name">{s.mine ? "Vous" : s.username}</span>
              <span className="shot-date">{shotDate(s.date)}</span>
            </p>
            {s.mine && (
              <p className="shot-who">
                {proposable && (
                  <button className="n-link" onClick={() => setProposing(s)}>
                    Proposer pour un trophée
                  </button>
                )}
                <button className="n-link" onClick={() => setRemoving(s)}>
                  Supprimer
                </button>
              </p>
            )}
            {s.file && <p className="shot-who">{waiting.includes(s.file) ? "En attente d'envoi" : "Sur cet ordinateur"}</p>}
          </li>
        ))}
      </ul>

      {pages > 1 && (
        <nav className="shots-pages" aria-label="Pages de captures">
          <button className="n-btn n-btn--sm" disabled={current === 0} onClick={() => setPage(current - 1)}>
            Plus récentes
          </button>
          <span>
            Page {current + 1} sur {pages}
          </span>
          <button className="n-btn n-btn--sm" disabled={current === pages - 1} onClick={() => setPage(current + 1)}>
            Plus anciennes
          </button>
        </nav>
      )}

      {opened >= 0 && (
        <Lightbox
          urls={shots.map((s) => s.url)}
          index={opened}
          caption={`${shots[opened].mine ? "Vous" : shots[opened].username}, ${shotDate(shots[opened].date)}`}
          onIndex={(i) => setOpen(shots[i].url)}
          onClose={() => setOpen(null)}
        />
      )}
      {createPortal(
        <>
          {proposing && trophies && <ProposeDialog view={trophies} romId={romId} shot={proposing} onClose={() => setProposing(null)} />}
          {removing && <RemoveDialog shot={removing} onClose={() => setRemoving(null)} />}
          {imported.length > 0 && <ImportDialog romId={romId} shots={imported} onDone={(done) => setImported((all) => all.filter((s) => !done.includes(s)))} />}
        </>,
        document.body,
      )}
    </div>
  );
}

/** Miniature d'une capture, qui s'ouvre en grand. */
export function Thumb({ url, label, onClick }: { url: string; label: string; onClick: () => void }) {
  const { src, failed } = useCachedImage(`${url}#mini`);
  return (
    <button className="gd-shot" aria-label={label} onClick={onClick}>
      {src ? <img src={src} alt="" /> : failed ? <span className="shot-missing">Image indisponible</span> : <span className="n-spinner" />}
    </button>
  );
}

function RemoveDialog({ shot, onClose }: { shot: GameShot; onClose: () => void }) {
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const remove = () => {
    setBusy(true);
    setError(null);
    backend
      .shotDelete(shot.id, shot.file)
      .then(onClose)
      .catch((e) => {
        setError(errorMessage(e));
        setBusy(false);
      });
  };
  return (
    <Dialog
      title="Supprimer la capture"
      onClose={onClose}
      actions={
        <>
          <button className="n-btn" onClick={onClose}>
            Annuler
          </button>
          <button className="n-btn" disabled={busy} onClick={remove}>
            {busy ? "Suppression…" : "Supprimer"}
          </button>
        </>
      }
    >
      <p>{shot.file ? "Elle sera effacée de cet ordinateur, sans retour possible." : "Elle disparaîtra pour tous les joueurs, sans retour possible."}</p>
      {error && <p className="n-alert">{error}</p>}
    </Dialog>
  );
}

/** Date locale au format d'un champ `datetime-local`. */
export function localInput(iso: string): string {
  const d = new Date(iso);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
}

/** Images préparées : vérifier la date de chacune, puis les ajouter. `onDone` : ajoutées ou retirées. */
function ImportDialog({ romId, shots, onDone }: { romId: number; shots: GameShot[]; onDone: (s: GameShot[]) => void }) {
  const [dates, setDates] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const dateOf = (s: GameShot) => dates[s.file!] ?? localInput(s.date);
  const drop = (list: GameShot[]) => {
    for (const s of list) void backend.shotDelete(null, s.file).catch(() => undefined);
    onDone(list);
  };

  async function add() {
    setBusy(true);
    setError(null);
    const added: GameShot[] = [];
    try {
      for (const s of shots) {
        // Date non touchée : celle du fichier, à la seconde près.
        const date = dates[s.file!] === undefined ? null : Math.floor(new Date(dates[s.file!]).getTime() / 1000);
        await backend.shotAssign(s.file!, romId, date);
        added.push(s);
      }
    } catch (e) {
      setError(errorMessage(e));
    }
    setBusy(false);
    onDone(added);
  }

  return (
    <Dialog
      title="Importer des images"
      className="shots-import"
      onClose={busy ? undefined : () => drop(shots)}
      actions={
        <>
          <button className="n-btn" disabled={busy} onClick={() => drop(shots)}>
            Annuler
          </button>
          <button className="n-btn" disabled={busy || shots.some((s) => !dateOf(s))} onClick={() => void add()}>
            {busy ? "Ajout…" : shots.length > 1 ? `Ajouter ${shots.length} captures` : "Ajouter la capture"}
          </button>
        </>
      }
    >
      <p>Elles restent sur cet ordinateur. Vérifiez la date de chaque image : c'est le jour où vous l'avez prise.</p>
      <ul className="shots-import-list">
        {shots.map((s) => (
          <li key={s.file}>
            <Preview url={s.url} />
            <label className="n-field">
              <span className="n-label">Prise le</span>
              <input className="n-input" type="datetime-local" max={localInput(new Date().toISOString())} value={dateOf(s)} onChange={(e) => setDates({ ...dates, [s.file!]: e.target.value })} />
            </label>
            <button className="n-link" disabled={busy} onClick={() => drop([s])}>
              Retirer
            </button>
          </li>
        ))}
      </ul>
      {error && <p className="n-alert">{error}</p>}
    </Dialog>
  );
}

/** Capture montrée dans une fenêtre. */
export function Preview({ url }: { url: string }) {
  const { src } = useCachedImage(url);
  return <div className="shot-preview">{src ? <img src={src} alt="" /> : <span className="n-spinner" />}</div>;
}
