import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import { backend, errorMessage, SessionInfo } from "./api/backend";
import { Login } from "./screens/Login";
import { Library } from "./screens/Library";
import { Intro } from "./components/Intro";
import { Backdrop } from "./components/Backdrop";
import { UpdateDialog } from "./components/UpdateDialog";
import { useUpdater } from "./hooks/useUpdater";
import { useConnectionWatch } from "./offline";
import { PadCursor } from "./components/PadCursor";
import { PadHints } from "./components/PadHints";

const TestBar = __TEST__ ? lazy(() => import("./components/TestBar")) : null;

export default function App() {
  const [session, setSession] = useState<SessionInfo | null>(null);
  const [fatal, setFatal] = useState<string | null>(null);
  const [intro, setIntro] = useState(true);
  const endIntro = useCallback(() => setIntro(false), []);
  const updater = useUpdater();
  useConnectionWatch(session, setSession);

  useEffect(() => {
    backend
      .sessionStatus()
      .then(setSession)
      .catch((e) => setFatal(errorMessage(e)));
  }, []);

  /** Retour propre à l'écran de connexion (déconnexion, token révoqué…). */
  function backToLogin(notice: string | null) {
    setSession((s) => ({ serverUrl: s?.serverUrl ?? null, connected: false, offline: false, username: null, notice }));
  }

  let screen;
  if (fatal) {
    screen = (
      <div className="center-screen">
        <p className="n-alert">{fatal}</p>
        <button className="n-btn" onClick={() => backend.openLogs()}>
          Ouvrir les logs
        </button>
      </div>
    );
  } else if (!session) {
    screen = (
      <div className="center-screen">
        <p>
          <span className="n-spinner" /> Initialisation…
        </p>
      </div>
    );
  } else if (!session.connected) {
    screen = <Login initialServerUrl={session.serverUrl} notice={session.notice} onLoggedIn={setSession} />;
  } else {
    screen = <Library session={session} onLogout={backToLogin} onCheckUpdates={updater.checkNow} update={updater.waiting} onUpdate={updater.open} />;
  }

  return (
    <>
      <Backdrop />
      {screen}
      <PadHints />
      <PadCursor />
      {TestBar && (
        <Suspense>
          <TestBar />
        </Suspense>
      )}
      {intro && <Intro onDone={endIntro} />}
      {updater.available && <UpdateDialog update={updater.available} onClose={updater.dismiss} optional={updater.optional} />}
    </>
  );
}
