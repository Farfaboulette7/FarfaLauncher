// Version de test seulement (scripts/version-de-test) : bandeau « TEST » et ses boutons, qui
// parlent au faux serveur local. Absent de la vraie version (voir `__TEST__` dans vite.config.ts).
import { useEffect, useState } from "react";
import "./TestBar.css";

interface TestState {
  joueur: number;
  coupe: boolean;
  trophees: "tous" | "un" | "aucun";
  joueurs: string[];
}

const ask = (change: object): Promise<TestState> => fetch("http://127.0.0.1:8791/test/etat", { method: "POST", body: JSON.stringify(change) }).then((r) => r.json());

export default function TestBar() {
  const [state, setState] = useState<TestState | null>(null);
  /** Masqué jusqu'au prochain lancement : l'écran est alors celui de la vraie version. */
  const [hidden, setHidden] = useState(() => sessionStorage.getItem("test-bar") === "non");
  useEffect(() => {
    document.documentElement.classList.toggle("has-test-bar", !hidden);
  }, [hidden]);
  useEffect(() => {
    ask({}).then(setState).catch(() => undefined);
  }, []);
  /** Un autre joueur ou des données neuves : tout l'écran se relit. */
  const change = (what: object, reload: boolean) =>
    void ask(what)
      .then((s) => (reload ? window.location.reload() : setState(s)))
      .catch(() => setState(null));

  if (hidden) return null;
  return (
    <div className="test-bar">
      <strong>TEST</strong>
      <span>{import.meta.env.VITE_TEST_NOTE}</span>
      {!state && <span>Faux serveur arrêté : relancez la version de test.</span>}
      {state && (
        <>
          <label>
            Joueur{" "}
            <select value={state.joueur} onChange={(e) => change({ joueur: Number(e.target.value) }, true)}>
              {state.joueurs.map((name, i) => (
                <option key={name} value={i + 1}>
                  {name}
                </option>
              ))}
            </select>
          </label>
          <button onClick={() => change({ coupe: !state.coupe }, false)}>{state.coupe ? "Rallumer le serveur" : "Couper le serveur"}</button>
          <label>
            Trophées{" "}
            <select value={state.trophees} onChange={(e) => change({ trophees: e.target.value }, true)}>
              <option value="tous">Tous</option>
              <option value="un">Un seul</option>
              <option value="aucun">Aucun</option>
            </select>
          </label>
          <button onClick={() => change({ raz: true }, true)}>Tout remettre à zéro</button>
          {state.coupe && <span>Serveur coupé</span>}
        </>
      )}
      <button
        className="test-bar-hide"
        onClick={() => {
          sessionStorage.setItem("test-bar", "non");
          setHidden(true);
        }}
      >
        Masquer ce bandeau
      </button>
    </div>
  );
}
