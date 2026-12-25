import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import App from "./App";
import { Overlay } from "./ingame/Overlay";
import { ErrorBoundary, installGlobalErrorLogging } from "./components/ErrorBoundary";
import { listen } from "@tauri-apps/api/event";
import { installNavigationSounds, play, playShutter } from "./sounds";
import { applyDisplaySettings, startUiScale } from "./display";
import { startGamepad } from "./gamepad";
import { installFullscreenKey } from "./components/FullscreenButton";
import "./theme/nier.css";
import "./app.css";

installGlobalErrorLogging();
applyDisplaySettings();
// Colonne du menu en jeu (src-tauri/src/ingame.rs) : même interface, autre écran.
const inGame = getCurrentWebviewWindow().label === "ingame";
if (inGame) {
  document.documentElement.classList.add("ingame-root");
} else {
  startUiScale();
  installNavigationSounds();
  startGamepad();
  installFullscreenKey();
  // Capture d'écran, même launcher réduit (src-tauri/src/capture.rs) : le joueur l'entend dans son jeu.
  void listen<{ error: unknown }>("capture", ({ payload }) => (payload.error ? play("Error") : playShutter()));
  play("OpeningMenu"); // joué dès que les sons sont chargés
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <ErrorBoundary>{inGame ? <Overlay /> : <App />}</ErrorBoundary>
  </React.StrictMode>,
);
