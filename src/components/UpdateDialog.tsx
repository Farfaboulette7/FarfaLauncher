// Mise à jour du launcher (plugin updater de Tauri, paquets signés publiés
// sur les Releases GitHub).
import { useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { relaunch } from "@tauri-apps/plugin-process";
import { backend, formatSize, UPDATE_PROGRESS_EVENT, UpdateInfo, UpdateProgress } from "../api/backend";
import { noteLines } from "../notes";
import { NoteLines } from "./ChangelogButton";
import { Dialog } from "./Dialog";
import { logToFile } from "./ErrorBoundary";

interface Props {
  update: UpdateInfo;
  onClose: () => void;
  /** Ouverte depuis le bouton de l'en-tête : « Plus tard » possible. */
  optional?: boolean;
}

export function UpdateDialog({ update, onClose, optional = false }: Props) {
  const [state, setState] = useState<"idle" | "downloading" | "installing" | "error">("idle");
  const [done, setDone] = useState(0);
  const [total, setTotal] = useState(0);

  async function install() {
    setState("downloading");
    const stop = await listen<UpdateProgress>(UPDATE_PROGRESS_EVENT, ({ payload }) => {
      if (payload.event === "progress") {
        setDone(payload.done);
        setTotal(payload.total ?? 0);
      } else {
        setState("installing");
      }
    });
    try {
      await backend.installUpdate();
      // Sous Windows, l'installateur ferme déjà le launcher ; ailleurs on redémarre.
      await relaunch();
    } catch (e) {
      logToFile("error", `mise à jour du launcher: ${JSON.stringify(e)}`);
      setState("error");
    } finally {
      stop();
    }
  }

  const busy = state === "downloading" || state === "installing";
  // Mise à jour obligatoire : « Plus tard » seulement si elle a échoué (hors ligne…).
  const failed = state === "error" || (optional && state === "idle");
  return (
    <Dialog
      title="Mise à jour du launcher"
      onClose={failed ? onClose : undefined}
      actions={
        busy ? null : (
          <>
            {failed && (
              <button className="n-btn" onClick={onClose}>
                Plus tard
              </button>
            )}
            <button className="n-btn" onClick={install}>
              {state === "error" ? "Réessayer" : "Mettre à jour"}
            </button>
          </>
        )
      }
    >
      <p>
        La version <strong>{update.version}</strong> de FaRFa project est disponible (vous avez la {update.currentVersion}).
        {update.beta && " C'est une version de test : merci de signaler ce qui ne va pas."}
        {optional ? " Le launcher redémarre une fois la mise à jour installée." : " Cette mise à jour est obligatoire."}
      </p>
      {update.body && (
        <div className="update-notes">
          <NoteLines lines={noteLines(update.body)} />
        </div>
      )}
      {state === "downloading" && (
        <div className="gd-progress">
          <span>Téléchargement… {total > 0 ? `${formatSize(done)} / ${formatSize(total)}` : formatSize(done)}</span>
          <div className="gd-progress-bar" role="progressbar" aria-valuenow={total > 0 ? Math.round((done / total) * 100) : undefined} aria-valuemin={0} aria-valuemax={100}>
            <div className={total > 0 ? "gd-progress-fill" : "is-indeterminate"} style={total > 0 ? { transform: `scaleX(${Math.min(1, done / total)})` } : undefined} />
          </div>
        </div>
      )}
      {state === "installing" && (
        <p>
          <span className="n-spinner" /> Installation, le launcher va redémarrer…
        </p>
      )}
      {state === "error" && <p className="n-alert">La mise à jour a échoué. Vérifiez votre connexion puis réessayez.</p>}
    </Dialog>
  );
}
