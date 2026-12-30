import { Choice } from "../components/Choice";
import { CSSProperties, Fragment, useEffect, useLayoutEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { open } from "@tauri-apps/plugin-dialog";
import { AssetsInfo, backend, DriverState, errorMessage, ManagerInfo, PadDrivers, RaAccount, SessionInfo } from "../api/backend";
import { clearImageMemo } from "../hooks/useCachedImage";
import { InstallsState } from "../hooks/useInstalls";
import { Dialog } from "../components/Dialog";
import { play as playSound, reloadSounds, setSoundSettings, soundSettings } from "../sounds";
import { musicSettings, reloadMusic, setMusicSettings } from "../music";
import { PcPanel } from "./PcPanel";
import { SupportSection } from "../components/SupportSection";
import { HotkeySetting } from "../components/HotkeySetting";
import { useReveal } from "../reveal";
import { backdropMotion, lowMotion, SCALES, setBackdropMotion, setLowMotion, setUiScale, uiScale } from "../display";
import { SubTabs } from "../components/SubTabs";
import { ghostOnExit, slideTab } from "../exit";
import { audioAutoDisabled, clearAudioNotice } from "../audioGuard";
import "./Settings.css";

const PAD_DRIVERS: { id: keyof PadDrivers; name: string; lost: string }[] = [
  { id: "hidhide", name: "HidHide", lost: "Les jeux PC verront de nouveau votre vraie manette. Dans certains jeux, chaque appui pourra compter double." },
  { id: "vigem", name: "ViGEmBus", lost: "Vos manettes PlayStation, Switch… ne seront plus présentées aux jeux PC comme des manettes Xbox." },
];
const DRIVER_STATE: Record<DriverState, string> = { absent: "non installé", restart: "installé, redémarrage nécessaire", ready: "installé" };

/** Limites de débit proposées, en Mo/s (0 : aucune). */
const DOWNLOAD_LIMITS = [0, 1, 2, 5, 10, 20, 50];

type Tab = "general" | "jeux" | "compte" | "avance" | "apropos";
const TABS: { id: Tab; label: string }[] = [
  { id: "general", label: "Général" },
  { id: "jeux", label: "Installation" },
  { id: "compte", label: "Compte" },
  { id: "avance", label: "Avancé" },
  { id: "apropos", label: "À propos" },
];

interface Props {
  session: SessionInfo;
  installs: InstallsState;
  onBack: () => void;
  onLogout: (notice: string | null) => void;
  onCheckUpdates: () => Promise<string>;
  /** Vide l'affichage puis recharge la bibliothèque depuis le serveur. */
  onCacheCleared: () => void;
  /** Partie à montrer à l'ouverture (lien « Lier mon compte » de l'onglet Succès d'un jeu). */
  focus?: "retroachievements";
}

export function Settings({ session, installs, onBack, onLogout, onCacheCleared, onCheckUpdates, focus }: Props) {
  // Ouvert depuis l'onglet Succès d'un jeu : la partie RetroAchievements est dans « Compte ».
  const [tab, setTab] = useState<Tab>(focus === "retroachievements" ? "compte" : "general");
  /** Sens du dernier changement d'onglet : 1 vers la droite, -1 vers la gauche, 0 à l'ouverture. */
  const [slide, setSlide] = useState(0);
  const body = useRef<HTMLElement>(null);
  function changeTab(to: Tab) {
    if (to === tab) return;
    slideTab(body.current, TABS.map((t) => t.id), tab, to, (dir) => {
      setSlide(dir);
      body.current?.parentElement?.scrollTo(0, 0);
      setTab(to);
      setMessage(null);
    });
  }
  const [version, setVersion] = useState("");
  const [message, setMessage] = useState<{ kind: "ok" | "error"; text: string } | null>(null);
  const [confirmLogout, setConfirmLogout] = useState(false);
  const [checking, setChecking] = useState(false);
  /** Pilotes des manettes (Windows) ; `null` ailleurs. */
  const [drivers, setDrivers] = useState<PadDrivers | null>(null);
  const [removing, setRemoving] = useState<(typeof PAD_DRIVERS)[number] | null>(null);
  const [removeBusy, setRemoveBusy] = useState(false);
  useEffect(() => {
    backend.padDrivers().then(setDrivers, () => {});
  }, []);
  const [sound, setSound] = useState(soundSettings());
  const [assets, setAssets] = useState<AssetsInfo | null>(null);
  const [assetsInput, setAssetsInput] = useState("");
  const [manager, setManager] = useState<ManagerInfo | null>(null);
  const [managerInput, setManagerInput] = useState("");
  const [music, setMusic] = useState(musicSettings());
  const [motion, setMotion] = useState(backdropMotion());
  const [low, setLow] = useState(lowMotion());
  const [scale, setScale] = useState(uiScale());
  /** Limite de débit des téléchargements en Mo/s (0 : illimité) ; `null` tant qu'elle n'est pas lue. */
  const [limit, setLimit] = useState<number | null>(null);
  /** Canal bêta (« Recevoir les versions de test ») ; `null` tant qu'il n'est pas lu. */
  const [beta, setBeta] = useState<boolean | null>(null);
  useEffect(() => {
    backend
      .betaChannel()
      .then(setBeta)
      .catch(() => setBeta(null));
  }, []);
  useEffect(() => {
    backend
      .installInfo()
      .then((info) => setLimit(info.downloadLimitMb ?? 0))
      .catch(() => setLimit(0));
  }, []);
  const root = useRef<HTMLDivElement>(null);
  useReveal(root, [], { screen: true });
  useLayoutEffect(() => ghostOnExit(root.current), []);

  // RetroAchievements : pseudo indiqué dans le profil RomM. Le launcher ne peut pas l'écrire
  // (scope `me.write`) : il ouvre la page du profil RomM, où le joueur le remplit.
  const [ra, setRa] = useState<RaAccount | null>(null);
  /** Lecture du compte en échec (serveur injoignable…) : ne pas le confondre avec « aucun compte ». */
  const [raError, setRaError] = useState<string | null>(null);
  const [raOpened, setRaOpened] = useState(false);
  const [raChecked, setRaChecked] = useState(false);
  /** Relit le compte ; rend `true` si la lecture a réussi. */
  function loadRa(): Promise<boolean> {
    if (session.offline) return Promise.resolve(false);
    return backend
      .raAccount()
      .then((account) => {
        setRa(account);
        setRaError(null);
        return true;
      })
      .catch((e) => {
        setRaError(errorMessage(e));
        return false;
      });
  }
  useEffect(() => {
    void loadRa();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  async function openRaProfile() {
    if (!ra?.profileUrl) return;
    try {
      await backend.openUrl(ra.profileUrl);
      setRaOpened(true);
    } catch (e) {
      setMessage({ kind: "error", text: errorMessage(e) });
    }
  }
  async function checkRa() {
    setRaChecked(false);
    setRaChecked(await loadRa());
  }

  function updateSound(next: Partial<ReturnType<typeof soundSettings>>) {
    if (next.enabled) clearAudioNotice();
    setSoundSettings(next);
    setSound(soundSettings());
  }

  function updateMotion(on: boolean) {
    setBackdropMotion(on);
    setMotion(on);
  }

  function updateMusic(next: Partial<ReturnType<typeof musicSettings>>) {
    if (next.enabled) clearAudioNotice();
    setMusicSettings(next);
    setMusic(musicSettings());
  }

  function saveAssetsUrl(url: string | null, ok: string) {
    return act(async () => {
      const info = await backend.setAssetsUrl(url);
      setAssets(info);
      setAssetsInput("");
      await reloadSounds();
      void reloadMusic();
    }, ok);
  }

  function saveManagerUrl(url: string | null, ok: string) {
    return act(async () => {
      setManager(await backend.setManagerUrl(url));
      setManagerInput("");
    }, ok);
  }

  useEffect(() => {
    getVersion().then(setVersion).catch(() => undefined);
    backend.assetsInfo().then(setAssets).catch(() => undefined);
    backend.managerInfo().then(setManager).catch(() => undefined);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !document.querySelector(".dialog-backdrop")) onBack();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onBack]);

  async function act(f: () => Promise<unknown>, ok?: string) {
    setMessage(null);
    try {
      await f();
      if (ok) setMessage({ kind: "ok", text: ok });
    } catch (e) {
      setMessage({ kind: "error", text: errorMessage(e) });
    }
  }

  async function chooseInstallDir() {
    const dir = await open({ directory: true, multiple: false, title: "Dossier d'installation des jeux" });
    if (typeof dir === "string") {
      await act(async () => {
        await backend.setInstallDir(dir);
        await installs.reload();
      }, "Dossier d'installation modifié.");
    }
  }


  return (
    <div className="settings n-appear" ref={root}>
      <header className="gd-header">
        <button className="n-link gd-back" onClick={onBack}>
          ← Bibliothèque
        </button>
        <h1 className="n-title">Paramètres</h1>
      </header>
      <div className="n-rule gd-rule" />

      <div className="settings-tabs">
        <SubTabs
          label="Paramètres"
          row="main"
          tabs={TABS}
          value={tab}
          onChange={changeTab}
        />
      </div>

      <div className="settings-columns">
        <main className={`settings-body${slide ? " n-slide-in" : ""}`} key={tab} ref={body} style={{ "--slide": slide || 1 } as CSSProperties}>
          {message && <p className={message.kind === "ok" ? "n-notice" : "n-alert"}>{message.text}</p>}

          {tab === "general" && (
            <>
              <section className="n-panel">
                <div className="n-panel-header">Affichage</div>
                <div className="n-panel-body settings-section">
                  <div className="settings-check">
                    Taille de l'interface
                    <span className="settings-limit">
                      <Choice
                        value={scale}
                        placeholder="Normale"
                        options={SCALES}
                        onChange={(v) => {
                          setUiScale(v);
                          setScale(v);
                        }}
                      />
                    </span>
                  </div>
                  <p className="n-hint">« Télé » agrandit tout pour jouer depuis le canapé. Dans une petite fenêtre, l'agrandissement s'arrête à ce qui tient.</p>
                  <label className="settings-check">
                    <input type="checkbox" checked={motion} onChange={(e) => updateMotion(e.target.checked)} />
                    Fond animé (cercles et lignes en mouvement)
                  </label>
                  <label className="settings-check">
                    <input
                      type="checkbox"
                      checked={low}
                      onChange={(e) => {
                        setLowMotion(e.target.checked);
                        setLow(e.target.checked);
                      }}
                    />
                    Réduire les animations
                  </label>
                  <p className="n-hint">Sans fond animé et avec moins d'animations, l'application est plus légère sur un ordinateur modeste.</p>
                </div>
              </section>
              <section className="n-panel">
                <div className="n-panel-header">Sons</div>
                <div className="n-panel-body settings-section">
                  {audioAutoDisabled() && (
                    <p className="n-notice">
                      Le son a été coupé automatiquement : au lancement précédent, l'application s'est figée en le préparant.
                      Vous pouvez le réactiver ci-dessous ; si elle se fige de nouveau, il sera recoupé au lancement suivant.
                    </p>
                  )}
                  <label className="settings-check">
                    <input
                      type="checkbox"
                      checked={sound.enabled}
                      onChange={(e) => updateSound({ enabled: e.target.checked })}
                    />
                    Bruitages de navigation
                  </label>
                  <label className="settings-range">
                    Volume
                    <input
                      type="range"
                      min={0}
                      max={1}
                      step={0.05}
                      value={sound.volume}
                      disabled={!sound.enabled}
                      onChange={(e) => updateSound({ volume: Number(e.target.value) })}
                      onPointerUp={() => playSound("deplacementOption")}
                    />
                  </label>
                  <label className="settings-check">
                    <input
                      type="checkbox"
                      checked={music.enabled}
                      onChange={(e) => updateMusic({ enabled: e.target.checked })}
                    />
                    Musique (version 8-bit sur la fiche d'un jeu)
                  </label>
                  <label className="settings-range">
                    Volume
                    <input
                      type="range"
                      min={0}
                      max={1}
                      step={0.05}
                      value={music.volume}
                      disabled={!music.enabled}
                      onChange={(e) => updateMusic({ volume: Number(e.target.value) })}
                    />
                  </label>
                </div>
              </section>
              <section className="n-panel">
                <div className="n-panel-header">Captures et menu en jeu</div>
                <div className="n-panel-body settings-section">
                  <HotkeySetting action="capture" label="Capture" />
                  <HotkeySetting action="menu" label="Menu en jeu" />
                  <p className="n-hint">
                    Les captures restent sur cet ordinateur, sauf celles proposées pour un trophée. Ces raccourcis valent pour tous les jeux, sur cet ordinateur.
                    À la manette, maintenez Start et Select une seconde pour ouvrir le menu.
                  </p>
                </div>
              </section>
            </>
          )}
          {tab === "jeux" && (
            <>
              <section className="n-panel">
                <div className="n-panel-header">Installation</div>
                <div className="n-panel-body settings-section">
                  <dl className="gd-facts">
                    <dt>Dossier des jeux</dt>
                    <dd>{installs.installRoot ?? "…"}</dd>
                  </dl>
                  <p className="n-hint">
                    Les nouveaux jeux s'installent dans ce dossier. Les jeux déjà installés restent où ils sont. Pour désinstaller
                    un jeu, ouvrez sa fiche.
                  </p>
                  <div className="settings-actions">
                    <button className="n-btn" onClick={chooseInstallDir}>
                      Modifier…
                    </button>
                    {(
                      <button
                        className="n-btn"
                        onClick={() =>
                          act(async () => {
                            await backend.setInstallDir(null);
                            await installs.reload();
                          }, "Dossier par défaut rétabli.")
                        }
                      >
                        Dossier par défaut
                      </button>
                    )}
                  </div>
                  {limit !== null && (
                    <>
                      <div className="settings-check">
                        Limite de débit des téléchargements
                        <span className="settings-limit">
                          <Choice
                            value={String(limit)}
                            placeholder="Aucune"
                            options={DOWNLOAD_LIMITS.map((mb) => ({ value: String(mb), label: mb === 0 ? "Aucune" : `${mb} Mo/s` }))}
                            onChange={(v) => {
                              const mb = Number(v);
                              setLimit(mb);
                              act(() => backend.setDownloadLimit(mb), mb === 0 ? "Téléchargements sans limite." : `Téléchargements limités à ${mb} Mo/s.`);
                            }}
                          />
                        </span>
                      </div>
                      <p className="n-hint">Pour laisser de la place aux autres sur la connexion. Elle s'applique aussi au téléchargement en cours.</p>
                    </>
                  )}
                </div>
              </section>
            </>
          )}
          {tab === "compte" && (
            <>
              <section className="n-panel">
                <div className="n-panel-header">Compte</div>
                <div className="n-panel-body settings-section">
                  <dl className="gd-facts">
                    <dt>Serveur</dt>
                    <dd>{session.serverUrl}</dd>
                    <dt>Utilisateur</dt>
                    <dd>{session.username ?? "hors ligne"}</dd>
                  </dl>
                  <p className="n-hint">
                    Pour changer de serveur, déconnectez-vous puis choisissez « changer » sur l'écran de connexion. L'accès de cet
                    appareil reste révocable à tout moment depuis RomM.
                  </p>
                  <div className="settings-actions">
                    <button className="n-btn" onClick={() => setConfirmLogout(true)}>
                      Se déconnecter
                    </button>
                  </div>
                </div>
              </section>
              <section className="n-panel">
                <div className="n-panel-header">RetroAchievements</div>
                <div className="n-panel-body settings-section">
                  <dl className="gd-facts">
                    <dt>Compte</dt>
                    <dd>{session.offline ? "hors ligne" : raError ? "illisible" : (ra?.username ?? "aucun compte lié")}</dd>
                  </dl>
                  {raError && <p className="n-alert">Compte RetroAchievements illisible : {raError}</p>}
                  <p className="n-hint">
                    Vos succès s'affichent dans l'onglet « Succès » de chaque jeu qui en a. Pour y voir ceux que vous avez
                    débloqués, indiquez votre pseudo RetroAchievements dans votre profil RomM (champ RetroAchievements), puis
                    enregistrez. RomM relit vos succès toutes les heures, ou tout de suite avec « Rafraîchir » dans ce même profil.
                    Pas encore de compte ? Il se crée gratuitement sur le site retroachievements.org.
                  </p>
                  <div className="settings-actions">
                    <button className="n-btn" disabled={!ra?.profileUrl} onClick={() => void openRaProfile()}>
                      {raOpened ? "Profil RomM ouvert ✓" : ra?.username ? "Changer de compte" : "Lier mon compte"}
                    </button>
                    <button className="n-btn" disabled={session.offline} onClick={() => void checkRa()}>
                      {raChecked ? "Vérifié ✓" : "Vérifier"}
                    </button>
                  </div>
                </div>
              </section>
            </>
          )}
          {tab === "avance" && (
            <>
              <section className="n-panel">
                <div className="n-panel-header">Sons et musiques</div>
                <div className="n-panel-body settings-section">
                  <dl className="gd-facts">
                    <dt>Serveur</dt>
                    <dd>
                      {assets === null ? "…" : (assets.url ?? "aucun")}
                      {assets && !assets.custom && assets.url && " (déduit de l'adresse RomM)"}
                    </dd>
                  </dl>
                  <p className="n-hint">
                    Les sons et musiques ne sont envoyés qu'aux comptes connectés à votre serveur RomM. Par défaut, leur adresse
                    est celle de RomM avec « assets » à la place du premier mot (romm.exemple.fr → assets.exemple.fr). Sans
                    serveur, le launcher reste silencieux.
                  </p>
                  <form
                    className="settings-actions"
                    onSubmit={(e) => {
                      e.preventDefault();
                      if (assetsInput.trim()) saveAssetsUrl(assetsInput, "Adresse des sons et musiques enregistrée.");
                    }}
                  >
                    <input
                      className="n-input"
                      type="url"
                      inputMode="url"
                      placeholder="https://assets.exemple.fr"
                      value={assetsInput}
                      onChange={(e) => setAssetsInput(e.target.value)}
                      spellCheck={false}
                    />
                    <button className="n-btn" type="submit" disabled={!assetsInput.trim()}>
                      Enregistrer
                    </button>
                    {assets?.custom && (
                      <button
                        className="n-btn"
                        type="button"
                        onClick={() => saveAssetsUrl(null, "Adresse par défaut rétablie.")}
                      >
                        Adresse par défaut
                      </button>
                    )}
                  </form>
                </div>
              </section>
              <section className="n-panel">
                <div className="n-panel-header">Émulateurs</div>
                <div className="n-panel-body settings-section">
                  <dl className="gd-facts">
                    <dt>FarfaRomManager</dt>
                    <dd>
                      {manager === null ? "…" : (manager.url ?? "aucun")}
                      {manager && !manager.custom && manager.url && " (déduit de l'adresse RomM)"}
                    </dd>
                  </dl>
                  <p className="n-hint">
                    Ce serveur fournit les émulateurs et leurs éléments de configuration. Par défaut, son adresse est celle de RomM
                    avec « manager » à la place du premier mot. Elle s'applique au prochain rafraîchissement.
                  </p>
                  <form
                    className="settings-actions"
                    onSubmit={(e) => {
                      e.preventDefault();
                      if (managerInput.trim()) saveManagerUrl(managerInput, "Adresse de FarfaRomManager enregistrée.");
                    }}
                  >
                    <input
                      className="n-input"
                      type="url"
                      inputMode="url"
                      placeholder="https://manager.exemple.fr"
                      value={managerInput}
                      onChange={(e) => setManagerInput(e.target.value)}
                      spellCheck={false}
                    />
                    <button className="n-btn" type="submit" disabled={!managerInput.trim()}>
                      Enregistrer
                    </button>
                    {manager?.custom && (
                      <button className="n-btn" type="button" onClick={() => saveManagerUrl(null, "Adresse par défaut rétablie.")}>
                        Adresse par défaut
                      </button>
                    )}
                  </form>
                </div>
              </section>
              {drivers && (
                <section className="n-panel">
                  <div className="n-panel-header">Pilotes des manettes</div>
                  <div className="n-panel-body settings-section">
                    <dl className="gd-facts">
                      {PAD_DRIVERS.map((d) => (
                        <Fragment key={d.id}>
                          <dt>{d.name}</dt>
                          <dd>{DRIVER_STATE[drivers[d.id]]}</dd>
                        </Fragment>
                      ))}
                    </dl>
                    <p className="n-hint">
                      Ils font marcher les manettes PlayStation, Switch… dans les jeux PC. Ils s'installent depuis l'onglet Contrôles d'un jeu PC. Si vos manettes marchent mal
                      depuis, commencez par désinstaller HidHide.
                    </p>
                    {PAD_DRIVERS.some((d) => drivers[d.id] !== "absent") && (
                      <div className="settings-actions">
                        {PAD_DRIVERS.filter((d) => drivers[d.id] !== "absent").map((d) => (
                          <button key={d.id} className="n-btn" onClick={() => setRemoving(d)}>
                            Désinstaller {d.name}
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                </section>
              )}
              <section className="n-panel">
                <div className="n-panel-header">Cache et dépannage</div>
                <div className="n-panel-body settings-section">
                  <p className="n-hint">
                    Le cache contient les jaquettes, captures, livrets et la liste des jeux. Le vider ne touche pas aux jeux
                    installés ni aux sauvegardes.
                  </p>
                  <div className="settings-actions">
                    <button
                      className="n-btn"
                      onClick={() =>
                        act(async () => {
                          await backend.clearCache();
                          clearImageMemo();
                          onCacheCleared();
                        }, "Cache vidé.")
                      }
                    >
                      Vider le cache
                    </button>
                    <button className="n-btn" onClick={() => act(() => backend.openLogs())}>
                      Ouvrir les logs
                    </button>
                  </div>
                </div>
              </section>
            </>
          )}
          {tab === "apropos" && (
            <>
              <section className="n-panel">
                <div className="n-panel-header">À propos</div>
                <div className="n-panel-body settings-section">
                  <dl className="gd-facts">
                    <dt>Version</dt>
                    <dd>FaRFa project {version}</dd>
                  </dl>
                  <div className="settings-actions">
                    <button
                      className="n-btn"
                      disabled={checking}
                      onClick={async () => {
                        setChecking(true);
                        setMessage({ kind: "ok", text: await onCheckUpdates() });
                        setChecking(false);
                      }}
                    >
                      {checking ? "Vérification…" : "Vérifier les mises à jour"}
                    </button>
                  </div>
                  {beta !== null && (
                    <>
                      <label className="settings-check">
                        <input
                          type="checkbox"
                          checked={beta}
                          onChange={(e) => {
                            const on = e.target.checked;
                            setBeta(on);
                            act(() => backend.setBetaChannel(on), on ? "Vous recevrez les versions de test." : "Vous ne recevrez plus que les versions stables.");
                          }}
                        />
                        Recevoir les versions de test
                      </label>
                      <p className="n-hint">
                        Les nouveautés arrivent plus tôt, avec parfois des bugs. Vous recevez aussi les versions stables. En décochant, vous gardez la version
                        installée jusqu'à la prochaine version stable.
                      </p>
                    </>
                  )}
                </div>
              </section>
              {/* Dons : cachée si soutien.json est absent, invalide ou désactivé. */}
              <SupportSection />
            </>
          )}
        </main>
        <PcPanel version={version} serverUrl={session.offline ? null : session.serverUrl} />
      </div>

      {removing && (
        <Dialog
          title={`Désinstaller ${removing.name}`}
          onClose={() => !removeBusy && setRemoving(null)}
          actions={
            <>
              <button className="n-btn" disabled={removeBusy} onClick={() => setRemoving(null)}>
                Annuler
              </button>
              <button
                className="n-btn"
                disabled={removeBusy}
                onClick={async () => {
                  setRemoveBusy(true);
                  await act(async () => setDrivers(await backend.removePadDriver(removing.id)), `${removing.name} est désinstallé. Redémarrez l'ordinateur pour terminer.`);
                  setRemoveBusy(false);
                  setRemoving(null);
                }}
              >
                {removeBusy ? "Désinstallation…" : "Désinstaller"}
              </button>
            </>
          }
        >
          <p>{removing.lost}</p>
          <p>D'autres programmes, comme DS4Windows, peuvent aussi s'en servir. Windows demandera votre accord.</p>
        </Dialog>
      )}

      {confirmLogout && (
        <Dialog
          title="Se déconnecter"
          onClose={() => setConfirmLogout(false)}
          actions={
            <>
              <button className="n-btn" onClick={() => setConfirmLogout(false)}>
                Annuler
              </button>
              <button
                className="n-btn"
                onClick={async () => {
                  try {
                    await backend.logout();
                    onLogout(null);
                  } catch (e) {
                    setConfirmLogout(false);
                    setMessage({ kind: "error", text: errorMessage(e) });
                  }
                }}
              >
                Se déconnecter
              </button>
            </>
          }
        >
          <p>Vos jeux installés et vos sauvegardes restent sur cet ordinateur. Il faudra simplement vous reconnecter.</p>
        </Dialog>
      )}
    </div>
  );
}
