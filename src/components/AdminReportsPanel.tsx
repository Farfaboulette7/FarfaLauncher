// Onglet « Signalements » de l'écran admin (`Fiches.tsx`) : tous les rapports de bug, tous joueurs
// confondus (`GET /api/admin/rapports` du gestionnaire, `commands/service.rs`).
// - Une case par signalement : cochée = réglé (corrigé ou clos). La cocher passe le rapport en
//   « corrigé » (le joueur le voit, la surveillance des rapports ne le reprend plus) ; la décocher lui
//   rend son statut d'avant. Refusé pendant une analyse (le gestionnaire répond 409).
// - Par défaut, seulement les signalements en cours ; « Tous » montre aussi les réglés.
// - Un clic sur un signalement montre la description, la réponse, l'analyse et le fil.
// Un gestionnaire trop ancien (route absente) : un message, sans erreur.
import { useCallback, useEffect, useState } from "react";
import { AdminReport, backend, errorMessage } from "../api/backend";
import "./AdminReportsPanel.css";

/** Statuts tels que l'administrateur les lit (plus précis que ceux montrés au joueur). */
const STATUTS: Record<string, { label: string; tone: "wait" | "work" | "done" }> = {
  nouveau: { label: "Nouveau", tone: "wait" },
  "en cours": { label: "Analyse en cours", tone: "work" },
  analysé: { label: "Analysé", tone: "work" },
  "à tester": { label: "Version de test", tone: "work" },
  "à décider": { label: "À décider", tone: "wait" },
  réponse: { label: "Réponse du joueur", tone: "wait" },
  corrigé: { label: "Corrigé", tone: "done" },
  clos: { label: "Clos", tone: "done" },
};
const AUTEURS: Record<string, string> = { joueur: "Joueur", claude: "Support", admin: "Toi (consigne)" };

type Filtre = "encours" | "tous";

function quand(secs: number | null | undefined): string {
  if (!secs) return "";
  return new Date(secs * 1000).toLocaleString("fr-FR", { day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit" });
}

export function AdminReportsPanel() {
  // `undefined` : pas encore reçu ; `null` : gestionnaire trop ancien pour cet onglet.
  const [liste, setListe] = useState<AdminReport[] | null | undefined>(undefined);
  const [filtre, setFiltre] = useState<Filtre>("encours");
  const [ouvert, setOuvert] = useState<string | null>(null);
  const [enCours, setEnCours] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      setListe(await backend.adminReports());
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  async function cocher(r: AdminReport, coche: boolean) {
    setEnCours(r.id);
    setError(null);
    try {
      const res = await backend.adminReportFixed(r.id, coche);
      const maintenant = Math.floor(Date.now() / 1000);
      setListe((l) =>
        l?.map((x) => (x.id === r.id ? { ...x, status: res.status, regle: res.regle, valideParAdmin: coche ? maintenant : null, updatedAt: maintenant } : x)),
      );
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setEnCours(null);
    }
  }

  const nbEnCours = liste?.filter((r) => !r.regle).length ?? 0;
  const montres = (liste ?? []).filter((r) => filtre === "tous" || !r.regle);

  return (
    <div className="svc-panel" role="tabpanel">
      <div className="fiches-toolbar">
        <button className="n-btn n-btn--sm" onClick={load} disabled={busy}>
          {busy ? "Actualisation…" : "Actualiser"}
        </button>
        {liste && (
          <div className="sig-filtres" role="group" aria-label="Signalements montrés">
            <button className="n-btn n-btn--sm" aria-pressed={filtre === "encours"} onClick={() => setFiltre("encours")}>
              En cours ({nbEnCours})
            </button>
            <button className="n-btn n-btn--sm" aria-pressed={filtre === "tous"} onClick={() => setFiltre("tous")}>
              Tous ({liste.length})
            </button>
          </div>
        )}
      </div>
      {error && <p className="n-alert">{error}</p>}
      {liste === undefined && !error && <p className="n-hint">Lecture des signalements…</p>}
      {liste === null && (
        <p className="n-notice">Le gestionnaire en service n'a pas encore cet onglet : il faut le déployer (docs/release.md du gestionnaire).</p>
      )}
      {liste && montres.length === 0 && (
        <p className="n-hint">{filtre === "encours" ? "Aucun signalement en cours ✓" : "Aucun signalement reçu."}</p>
      )}
      {liste && montres.length > 0 && (
        <ul className="inbox-list sig-list">
          {montres.map((r) => {
            const st = STATUTS[r.status] ?? { label: r.status, tone: "wait" as const };
            const deplie = ouvert === r.id;
            return (
              <li key={r.id} className={`inbox-item sig-item${r.regle ? " is-regle" : ""}`}>
                <div className="sig-row">
                  <label className="sig-check" title={r.regle ? "Décocher : le signalement repasse en cours" : "Cocher quand c'est corrigé"}>
                    <input
                      type="checkbox"
                      checked={r.regle}
                      disabled={enCours !== null || r.status === "en cours"}
                      onChange={(e) => void cocher(r, e.target.checked)}
                      aria-label={`Corrigé : ${r.game ?? r.id}`}
                    />
                  </label>
                  <button className="sig-open" onClick={() => setOuvert(deplie ? null : r.id)} aria-expanded={deplie}>
                    <div className="inbox-head">
                      <strong>{r.game ?? `Jeu ${r.rom ?? ""}`}</strong>
                      <span className={`inbox-status is-${st.tone}`}>{st.label}</span>
                      {r.aValider && <span className="inbox-status is-error">À valider</span>}
                      <span className="n-hint">
                        {r.username ?? (r.userId !== null ? `compte ${r.userId}` : "?")} · {quand(r.at)}
                      </span>
                    </div>
                    {r.description && <p className="inbox-preview">{r.description}</p>}
                  </button>
                </div>
                {deplie && <Details r={r} />}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

function Details({ r }: { r: AdminReport }) {
  return (
    <div className="sig-details">
      <p className="n-hint">
        {[r.runner, r.os].filter(Boolean).join(" · ")}
        {r.updatedAt ? ` · dernière nouvelle ${quand(r.updatedAt)}` : ""}
        {r.valideParAdmin ? ` · coché le ${quand(r.valideParAdmin)}` : ""}
        {r.corrigeDans ? ` · corrigé dans ${r.corrigeDans}` : ""}
      </p>
      {r.description && (
        <>
          <p className="sig-title">Description</p>
          <p className="sig-text">{r.description}</p>
        </>
      )}
      {r.reponse && (
        <>
          <p className="sig-title">Réponse au joueur</p>
          <p className="sig-text">{r.reponse}</p>
        </>
      )}
      {r.modifications.length > 0 && (
        <>
          <p className="sig-title">Modifications</p>
          <ul className="sig-changes">
            {r.modifications.map((m) => (
              <li key={m}>{m}</li>
            ))}
          </ul>
        </>
      )}
      {r.analyse && (
        <>
          <p className="sig-title">Analyse</p>
          <p className="sig-text is-quiet">{r.analyse}</p>
        </>
      )}
      {r.messages.length > 0 && (
        <>
          <p className="sig-title">Échanges</p>
          <ul className="sig-messages">
            {r.messages.map((m, i) => (
              <li key={i}>
                <span className="n-hint">
                  {AUTEURS[m.de] ?? m.de}
                  {m.at ? ` · ${quand(m.at)}` : ""}
                </span>
                <p className="sig-text">{m.texte}</p>
              </li>
            ))}
          </ul>
        </>
      )}
      <p className="n-hint sig-id">{r.id}</p>
    </div>
  );
}
