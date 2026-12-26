import { PadTabs } from "../components/PadTabs";
import { getVersion } from "@tauri-apps/api/app";
import { Emblem } from "../components/Emblem";
import { CSSProperties, memo, ReactNode, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AUTH_ERROR_CODES,
  backend,
  errorMessage,
  emulatorReady,
  Game,
  hasUpdate,
  InstalledGame,
  isAvailable,
  isAppError,
  isWaiting,
  LIBRARY_DONE_EVENT,
  LIBRARY_GAME_EVENT,
  LibraryDone,
  LibrarySnapshot,
  Platform,
  SessionInfo,
  UpdateInfo,
  Target,
} from "../api/backend";
import { useCachedImage, useFirstImage } from "../hooks/useCachedImage";
import { myReviews, offeredTrophies, useTrophies } from "../hooks/useTrophies";
import { BoxArt, InkImage } from "../components/BoxArt";
import { Marquee } from "../components/Marquee";
import { loadSounds, play as playSound } from "../sounds";
import { loadMusic, setMusicMuted, setMusicVersion, stopMusic } from "../music";
import { useFavorites } from "../hooks/useFavorites";
import { useInstalls } from "../hooks/useInstalls";
import { GameDetail } from "./GameDetail";
import { Settings } from "./Settings";
import { slideOut, slideTab } from "../exit";
import { reveal, useReveal } from "../reveal";
import { beginAudio } from "../audioGuard";
import "./Library.css";
import "./Hack.css";
import { FullscreenButton } from "../components/FullscreenButton";
import { ThemeButton } from "../components/ThemeButton";
import { ReportsInbox } from "../components/ReportsInbox";
import { FichesButton } from "../components/Fiches";
import { OfflineContext } from "../offline";
import { Downloads, ThinBar } from "../components/Downloads";
import { ReadyToast } from "../components/ReadyToast";
import { PHASE_LABELS } from "./InstallPanel";
import { percent, ShownProgress } from "../progress";
import { RequestGameButton } from "../components/GameRequests";
import { MusicMenu } from "../components/MusicMenu";
import { FriendsMenu } from "../components/FriendsMenu";
import { StatsDialog } from "../components/StatsDialog";
import { UnsortedShots } from "../components/UnsortedShots";
import { TrophyIcon, TrophyNews } from "../components/Trophies";
import { TrophiesTab, TrophySub } from "../components/TrophiesTab";
import { hotkeyNotice, useHotkeys } from "../components/HotkeySetting";
import { announceRefresh } from "../refresh";

type Tab = "recent" | "library" | "trophies" | "favorites";
/** Filtre de la bibliothèque, des favoris et de la recherche. */
type Kind = "all" | "installed" | "recomp" | "emulation";

const KINDS: { id: Kind; label: string }[] = [
  { id: "all", label: "Tous" },
  { id: "installed", label: "Installés" },
  { id: "recomp", label: "Recomp" },
  { id: "emulation", label: "Émulation" },
];

/** Une console, toutes plateformes RomM confondues (`nes` et `nes-hack`). */
interface ConsoleGroup {
  key: string;
  name: string;
  iconUrls: string[];
  /** Plateformes chargées à la demande : leurs jeux ne sont pas dans la liste de départ. */
  lazyIds: number[];
  lazyCount: number;
  hasEmulator: boolean;
}

/** Jeux chargés d'une console. */
interface ConsolePage {
  ids: number[];
  hasMore: boolean;
  loading: boolean;
}

const collator = new Intl.Collator("fr");

/** Comment ce jeu se joue sur ce système : recomp, émulateur, ou les deux. */
function playModes(game: Game): { recomp: boolean; emulation: boolean } {
  if (game.pc) return { recomp: false, emulation: false };
  return { recomp: game.recomp && (isAvailable(game) || !game.detailsLoaded), emulation: emulatorReady(game) };
}

function matchesKind(game: Game, kind: Kind, installed: Map<number, unknown>): boolean {
  if (kind === "installed") return installed.has(game.id);
  if (kind === "all") return true;
  return playModes(game)[kind];
}

/** Durées du passage vers la fiche d'un jeu (doivent suivre Hack.css). */
const HACK_OUT_MS = 380;
const HACK_IN_MS = 420;
/**
 * Filet : chaque moitié du passage se termine à la fin réelle de son animation
 * (`animationend`), au plus tard après sa durée plus ce délai. Sous Linux, le dessin de la
 * fiche retarde le départ de l'animation : un délai fixe la coupait avant la fin (saut, flash).
 */
const HACK_SLACK_MS = 1500;

interface Hack {
  /** Centre de la jaquette cliquée. */
  x: number;
  y: number;
  /** Aller : out puis in ; retour : back-out puis back-in. */
  phase: "out" | "in" | "back-out" | "back-in";
}

const TABS: { id: Tab; label: string }[] = [
  { id: "recent", label: "Récent" },
  { id: "library", label: "Bibliothèque" },
  { id: "trophies", label: "Trophées" },
  { id: "favorites", label: "Favoris" },
];

/** Nombre de jeux affichés dans « Récent ». */
const RECENT_COUNT = 24;
/** Jeux de la rangée « Reprendre » : une seule ligne, même dans la plus petite fenêtre. */
const RESUME_COUNT = 5;
/** Ce qui part et arrive une par une quand on change de vue (`lib-slide`, nier.css). */
const SLIDING = ".card, .pcard, :scope > .lib-empty, :scope > .lib-day > .lib-day-title, .trophy-card, .trophy-won, .trophy-page > :not(section, .dialog-backdrop), .trophy-page > section > :not(.trophy-grid, .trophy-strip, .trophy-people)";
/** Nom donné par le launcher à la plateforme des jeux PC. */
const PC_PLATFORM = "Ordinateur";
/** Distance au bas de la liste à laquelle la page suivante est demandée. */
const LOAD_MORE_MARGIN_PX = 600;
/** Rangées dessinées en plus au-dessus et en dessous de l'écran. */
const OVERSCAN_ROWS = 2;
/** Attente après la dernière frappe avant d'interroger le serveur. */
const SEARCH_DELAY_MS = 300;
/** Un jeu reste « nouveau » (badge « Nouveau », compteur des plateformes) un jour,
 *  ou jusqu'à ce que sa fiche soit ouverte. */
const NEW_FOR_MS = 24 * 3600 * 1000;
/** Jeux nouveaux déjà ouverts : id → date d'ouverture (ms). */
const SEEN_KEY = "farfa.seenGames";

function loadSeen(): Map<number, number> {
  try {
    const raw = JSON.parse(localStorage.getItem(SEEN_KEY) ?? "{}") as Record<string, number>;
    return new Map(Object.entries(raw).map(([id, at]) => [Number(id), at]));
  } catch {
    return new Map();
  }
}

function saveSeen(seen: Map<number, number>) {
  // Au-delà de la durée « nouveau », inutile de s'en souvenir.
  const keep = [...seen].filter(([, at]) => Date.now() - at < NEW_FOR_MS * 2);
  try {
    localStorage.setItem(SEEN_KEY, JSON.stringify(Object.fromEntries(keep)));
  } catch {
    // tant pis : le badge reviendra jusqu'à la fin de la journée
  }
}

function isNew(game: Game, seen: Map<number, number>): boolean {
  if (seen.has(game.id)) return false;
  const t = Date.parse(game.createdAt);
  return !isNaN(t) && Date.now() - t < NEW_FOR_MS;
}

/** Jour d'ajout (« 24.10.2026 »), pour regrouper l'onglet Récent. */
function dayOf(game: Game): string {
  const d = new Date(game.createdAt);
  if (isNaN(d.getTime())) return "Date inconnue";
  return `${String(d.getDate()).padStart(2, "0")}.${String(d.getMonth() + 1).padStart(2, "0")}.${d.getFullYear()}`;
}

interface Props {
  session: SessionInfo;
  /** Déconnexion volontaire (notice = null) ou forcée (token révoqué…). */
  onLogout: (notice: string | null) => void;
  onCheckUpdates: () => Promise<string>;
  /** Nouvelle version sortie pendant que le launcher tourne. */
  update: UpdateInfo | null;
  onUpdate: () => void;
}

export function Library({ session, onLogout, onCheckUpdates, update, onUpdate }: Props) {
  const [appVersion, setAppVersion] = useState<string | null>(null);
  useEffect(() => {
    getVersion().then(setAppVersion).catch(() => undefined);
  }, []);
  const [snapshot, setSnapshot] = useState<LibrarySnapshot | null>(null);
  const [target, setTarget] = useState<Target | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [warning, setWarning] = useState<string | null>(null);
  /** Dernière capture ratée (image noire…) : le joueur le lit en revenant de son jeu. */
  const [shotError, setShotError] = useState<string | null>(null);
  useEffect(() => {
    const off = listen<{ error: { message: string } | null }>("capture", ({ payload }) => setShotError(payload.error?.message ?? null));
    return () => void off.then((f) => f());
  }, []);
  const hotkeys = useHotkeys();
  const hotkeyNotices = hotkeys ? [hotkeyNotice("capture", hotkeys.capture), hotkeyNotice("menu", hotkeys.menu)].filter((n) => n !== null) : [];
  const [query, setQuery] = useState("");
  const [tab, setTab] = useState<Tab>("recent");
  const [consoleKey, setConsoleKey] = useState<string | null>(null);
  const [kind, setKind] = useState<Kind>("all");
  /** Jeux chargés à la demande, hors de la liste de départ. */
  const [extra, setExtra] = useState(new Map<number, Game>());
  const [consolePages, setConsolePages] = useState(new Map<string, ConsolePage>());
  const [searchIds, setSearchIds] = useState<number[]>([]);
  const [searching, setSearching] = useState(false);
  const [recentIds, setRecentIds] = useState<number[]>([]);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  /** Statistiques ouvertes : joueur (`null` : soi), `undefined` : fermées. */
  const [statsFor, setStatsFor] = useState<number | null | undefined>(undefined);
  /** Jeu à lancer dès l'ouverture de sa fiche (raccourci Steam). */
  const [autoPlayId, setAutoPlayId] = useState<number | null>(null);
  const [seen, setSeen] = useState(loadSeen);
  // Paramètres ouverts ; "retroachievements" : ouverts depuis l'onglet Succès, sur cette partie.
  const [showSettings, setShowSettings] = useState<boolean | "retroachievements">(false);
  // Jeu dont on a ouvert les paramètres par « Lier mon compte » : au retour, sa page s'ouvre sur
  // l'onglet Succès.
  const [backToAchievements, setBackToAchievements] = useState<number | null>(null);
  const [hack, setHack] = useState<Hack | null>(null);
  /** Filtre alphabétique (« # » : chiffres, signes, autres alphabets). */
  const [letter, setLetter] = useState<string | null>(null);
  /** Index alphabétique de RomM, par console chargée à la demande. */
  const [charIndexes, setCharIndexes] = useState(new Map<string, { index: Record<string, number>; total: number }>());
  /** Jeux d'une lettre d'une console chargée à la demande : clé `console:lettre`. */
  const [letterPages, setLetterPages] = useState(new Map<string, { ids: number[]; loading: boolean }>());
  /** Centre de la jaquette d'où l'on est parti (point de retour du zoom). */
  const openedFrom = useRef({ x: window.innerWidth / 2, y: window.innerHeight / 2 });
  /** Dernier jeu ouvert : sa jaquette sert de cible au zoom arrière. */
  const lastSelected = useRef<number | null>(null);
  /** … ouvert depuis la rangée « Reprendre ». */
  const fromResume = useRef(false);
  const root = useRef<HTMLDivElement>(null);
  const grid = useRef<HTMLElement>(null);

  /** Erreur d'appel : déconnexion propre si l'accès a été retiré. */
  const handleError = useCallback(
    async (e: unknown): Promise<string> => {
      if (isAppError(e) && AUTH_ERROR_CODES.has(e.code)) {
        await backend.logout().catch(() => undefined);
        onLogout(e.message);
      }
      return errorMessage(e);
    },
    [onLogout],
  );
  const installs = useInstalls(handleError);
  const addExtra = useCallback((games: Game[]) => {
    setExtra((m) => {
      const next = new Map(m);
      for (const g of games) {
        // Ne pas remplacer une fiche complète par une fiche légère de la liste.
        if (g.detailsLoaded || !next.get(g.id)?.detailsLoaded) next.set(g.id, g);
      }
      return next;
    });
  }, []);
  const favorites = useFavorites(handleError, !!session.connected);
  const reloadInstalls = installs.reload;
  const reloadFavorites = favorites.reload;
  // Retour du serveur : les favoris, restés en lecture seule, sont relus.
  const wasOffline = useRef(session.offline);
  useEffect(() => {
    if (wasOffline.current && !session.offline) reloadFavorites();
    wasOffline.current = session.offline;
  }, [session.offline, reloadFavorites]);

  const refresh = useCallback(async () => {
    setLoading(true);
    setError(null);
    setWarning(null);
    try {
      const r = await backend.libraryRefresh();
      // Rafraîchissement déjà en cours sans liste encore reçue : l'autre appel s'en charge.
      if (r.snapshot) setSnapshot(r.snapshot);
      // Les jeux déplacés sur le serveur ont pu être rattachés à leur installation.
      reloadInstalls().catch(() => undefined);
      // Les détails arrivent ensuite par événements ; `loading` retombe sur library-done.
    } catch (e) {
      setError(await handleError(e));
      setLoading(false);
    }
  }, [handleError, reloadInstalls]);

  useEffect(() => {
    const unlisten = [
      listen<Game>(LIBRARY_GAME_EVENT, ({ payload }) =>
        setSnapshot((s) => s && { ...s, games: s.games.map((g) => (g.id === payload.id ? payload : g)) }),
      ),
      listen<LibraryDone>(LIBRARY_DONE_EVENT, ({ payload }) => {
        setLoading(false);
        if (payload.failed.length > 0) {
          setWarning(`Le serveur n'a pas répondu à temps pour : ${payload.failed.join(", ")}. Réessayez plus tard.`);
        }
      }),
    ];
    return () => unlisten.forEach((p) => p.then((f) => f()));
  }, []);

  // Musique : réservée aux utilisateurs connectés, arrêtée à la déconnexion.
  useEffect(() => {
    // Filet de sécurité : son coupé si le lancement précédent s'est figé dessus.
    beginAudio();
    loadMusic();
    return stopMusic;
  }, []);
  // Version 8-bit sur la fiche d'un jeu, normale partout ailleurs.
  useEffect(() => setMusicVersion(selectedId !== null ? "eightBit" : "normal"), [selectedId]);
  // Silence pendant qu'un jeu tourne.
  const gameRunning = installs.running.size > 0;
  useEffect(() => {
    setMusicMuted(gameRunning);
    // Fond et boîte 3D immobiles : la carte graphique est au jeu.
    document.documentElement.classList.toggle("game-running", gameRunning);
  }, [gameRunning]);

  /** « Rafraîchir » : tout se relit, la bibliothèque, ce qui s'est chargé à la demande, et
   * ce que gardent les menus (amis, messages) et la page du jeu ouverte. */
  const [refreshTick, setRefreshTick] = useState(0);
  const selectedRef = useRef<number | null>(null);
  const refreshAll = useCallback(() => {
    void refresh();
    reloadFavorites();
    // Consoles, lettres et index alphabétiques chargés à la demande : relus à la prochaine vue.
    setConsolePages(new Map());
    setCharIndexes(new Map());
    setLetterPages(new Map());
    const open = selectedRef.current;
    if (open !== null) backend.gameDetails(open).then((g) => addExtra([g])).catch(() => undefined);
    backend.flushPlaySessions().catch(() => undefined);
    backend.flushPendingSaves().catch(() => undefined);
    backend.shotsSend().catch(() => undefined);
    backend.statsSync().catch(() => undefined);
    setRefreshTick((t) => t + 1);
    announceRefresh();
  }, [refresh, reloadFavorites, addExtra]);

  useEffect(() => {
    backend.systemTarget().then(setTarget);
    loadSounds();
    // Temps de jeu et sauvegardes restés en attente (serveur injoignable lors d'une
    // session) : envoyés au démarrage et à chaque retour du serveur.
    if (!session.offline) {
      backend.flushPlaySessions().catch((e) => console.warn("sessions en attente non envoyées", e));
      backend.flushPendingSaves().catch((e) => console.warn("sauvegardes en attente non envoyées", e));
      backend.shotsSend().catch(() => undefined);
    }
    // Cache d'abord pour un affichage immédiat, puis rafraîchissement auprès
    // du serveur pour faire apparaître les nouveaux jeux.
    backend
      .libraryCached()
      .then((snap) => {
        if (snap) setSnapshot(snap);
        if (session.offline) {
          setLoading(false);
        } else {
          refresh();
        }
      })
      .catch(async (e) => {
        setError(await handleError(e));
        setLoading(false);
      });
  }, [refresh, handleError, session.offline]);

  const allGames = useMemo(() => snapshot?.games ?? [], [snapshot]);
  const known = useCallback((id: number) => allGames.find((g) => g.id === id) ?? extra.get(id), [allGames, extra]);

  // Raccourci Steam (`--jouer <id>`) : la fiche du jeu s'ouvre et le jeu se lance. Au démarrage
  // (launcher ouvert par Steam), puis à chaque raccourci lancé pendant que le launcher est ouvert.
  const knownLatest = useRef(known);
  knownLatest.current = known;
  /** Ouvre la fiche d'un jeu et le lance (raccourci Steam, message « … est prêt »). */
  const playNow = useCallback(
    (id: number) => {
      if (!knownLatest.current(id)) {
        backend
          .gamesByIds([id])
          .then(addExtra)
          .catch(() => undefined);
      }
      lastSelected.current = id;
      setShowSettings(false);
      setStatsFor(undefined);
      setAutoPlayId(id);
      setSelectedId(id);
    },
    [addExtra],
  );
  useEffect(() => {
    void backend.takePlayRequest().then((id) => id !== null && playNow(id)).catch(() => undefined);
    const off = listen<number>("play-request", () => {
      void backend.takePlayRequest().then((id) => id !== null && playNow(id)).catch(() => undefined);
    });
    return () => {
      void off.then((f) => f());
    };
  }, [playNow]);
  /** Console d'une plateforme : son slug, ou « Ordinateur » pour les jeux PC. */
  const keyOf = useCallback((p: Platform) => (p.name === PC_PLATFORM ? PC_PLATFORM : p.slug), []);
  const pcPlatforms = useMemo(() => new Set((snapshot?.platforms ?? []).filter((p) => p.name === PC_PLATFORM).map((p) => p.id)), [snapshot]);
  /** Nom de la console d'un jeu (garde-fou des demandes de jeux). */
  /** Image de profil du compte RomM, à côté du pseudo. */
  const avatar = useCachedImage(session.avatarUrl);
  const platformName = useCallback((id: number) => snapshot?.platforms.find((p) => p.id === id)?.name ?? "?", [snapshot]);
  /** Consoles du serveur (slug et nom), proposées dans les lignes `jeux:` de l'écran « Admin ». */
  const ficheConsoles = useMemo(() => (snapshot?.platforms ?? []).map((p) => ({ slug: p.slug, name: p.name })), [snapshot]);
  /** Noms des consoles du serveur, proposés dans une demande de jeu. */
  const consoleNames = useMemo(() => Array.from(new Set((snapshot?.platforms ?? []).map((p) => p.name))).sort((a, b) => a.localeCompare(b, "fr")), [snapshot]);
  const gameKey = useCallback((g: Game) => (g.pc || pcPlatforms.has(g.platformId) ? PC_PLATFORM : g.console), [pcPlatforms]);
  const groups = useMemo(() => {
    const byKey = new Map<string, ConsoleGroup>();
    for (const p of snapshot?.platforms ?? []) {
      const key = keyOf(p);
      const group = byKey.get(key) ?? { key, name: p.name, iconUrls: p.iconUrls, lazyIds: [], lazyCount: 0, hasEmulator: false };
      if (key !== PC_PLATFORM) {
        // Le dossier principal de la console donne son nom (`nes`, pas sa variante `nes-hack`).
        if (group.lazyIds.length === 0 || p.fsSlug === p.slug) {
          group.name = p.name;
          group.iconUrls = p.iconUrls;
        }
        group.lazyIds.push(p.id);
        group.lazyCount += p.romCount;
      }
      group.hasEmulator = group.hasEmulator || p.hasEmulator;
      byKey.set(key, group);
    }
    return byKey;
  }, [snapshot, keyOf]);
  // Consoles sans jeu : masquées. Le filtre ne garde que celles qui ont de quoi jouer.
  const platforms = useMemo(
    () =>
      [...groups.values()]
        .map((group) => {
          // Le compteur suit le filtre. Toutes les recomps sont dans la liste de départ ; un
          // jeu chargé à la demande a l'émulateur de sa console, s'il y en a un.
          const own = allGames.filter((g) => gameKey(g) === group.key && matchesKind(g, kind, installs.installed));
          // Les jeux de la liste de départ rangés dans la console (recomps) sont aussi dans son total RomM.
          const counted = allGames.filter((g) => group.lazyIds.includes(g.platformId)).length;
          const rest = Math.max(0, group.lazyCount - counted);
          const lazy = kind === "recomp" || kind === "installed" || (kind === "emulation" && !group.hasEmulator) ? 0 : rest;
          return { group, count: own.length + lazy, fresh: own.filter((g) => isNew(g, seen)).length };
        })
        .filter((p) => p.count > 0)
        .sort((a, b) => collator.compare(a.group.name, b.group.name)),
    [groups, allGames, gameKey, seen, kind, installs.installed],
  );
  const group = consoleKey ? (groups.get(consoleKey) ?? null) : null;

  /** Charge la page suivante d'une console. */
  const loadConsole = useCallback(
    async (target: ConsoleGroup, offset: number) => {
      if (target.lazyIds.length === 0) return;
      setConsolePages((m) => new Map(m).set(target.key, { ids: m.get(target.key)?.ids ?? [], hasMore: m.get(target.key)?.hasMore ?? true, loading: true }));
      try {
        const page = await backend.consoleGames(target.lazyIds, offset);
        addExtra(page.games);
        setConsolePages((m) =>
          new Map(m).set(target.key, { ids: [...(m.get(target.key)?.ids ?? []), ...page.games.map((g) => g.id)], hasMore: page.hasMore, loading: false }),
        );
      } catch (e) {
        setWarning(await handleError(e));
        setConsolePages((m) => new Map(m).set(target.key, { ids: m.get(target.key)?.ids ?? [], hasMore: false, loading: false }));
      }
    },
    [addExtra, handleError],
  );
  /** Avec ce filtre, cette console a-t-elle des jeux à charger ? Sinon, rien n'est demandé. */
  const lazyUseful = !!group && kind !== "recomp" && kind !== "installed" && (kind !== "emulation" || group.hasEmulator);
  // À l'ouverture d'une console : sa première page, une seule fois.
  useEffect(() => {
    if (group && lazyUseful && !consolePages.has(group.key) && !session.offline) loadConsole(group, 0);
  }, [group, lazyUseful, consolePages, loadConsole, session.offline]);

  // Filtre alphabétique : remis à zéro en changeant de vue.
  useEffect(() => setLetter(null), [tab, consoleKey]);
  // Console chargée à la demande : son index alphabétique (une petite requête), pour savoir
  // quelles lettres ont des jeux et où les trouver sans tout charger.
  useEffect(() => {
    if (!group || !lazyUseful || session.offline || charIndexes.has(group.key)) return;
    const key = group.key;
    backend
      .consoleCharIndex(group.lazyIds)
      .then((ci) => setCharIndexes((m) => new Map(m).set(key, ci)))
      .catch((e) => console.warn("index alphabétique non chargé", e));
  }, [group, lazyUseful, session.offline, charIndexes]);
  // Une lettre choisie dans une console pas entièrement chargée : seulement les jeux de cette lettre.
  const letterKey = group && letter ? `${group.key}:${letter}` : null;
  useEffect(() => {
    if (!group || !letter || !letterKey || !lazyUseful || session.offline || letterPages.has(letterKey)) return;
    if (consolePages.get(group.key)?.hasMore === false) return; // déjà toute chargée
    const ci = charIndexes.get(group.key);
    if (!ci) return;
    const target = group;
    setLetterPages((m) => new Map(m).set(letterKey, { ids: [], loading: true }));
    (async () => {
      const ids: number[] = [];
      try {
        for (const r of letterRanges(ci.index, ci.total, letter)) {
          const page = await backend.consoleGamesRange(target.lazyIds, r.offset, r.limit);
          addExtra(page.games);
          ids.push(...page.games.map((g) => g.id));
        }
      } catch (e) {
        setWarning(await handleError(e));
      }
      setLetterPages((m) => new Map(m).set(letterKey, { ids, loading: false }));
    })();
  }, [group, letter, letterKey, lazyUseful, session.offline, letterPages, consolePages, charIndexes, addExtra, handleError]);
  const letterLoading = !!letterKey && !!letterPages.get(letterKey)?.loading;

  // « Récent » : les derniers ajouts de tout RomM, pas seulement les recomps.
  useEffect(() => {
    if (tab !== "recent" || session.offline) return;
    backend
      .recentGames()
      .then((list) => {
        addExtra(list);
        setRecentIds(list.map((g) => g.id));
      })
      .catch((e) => console.warn("derniers ajouts non chargés", e));
  }, [tab, session.offline, addExtra, snapshot?.fetchedAt]);

  // « Reprendre » : les derniers jeux joués, d'après les statistiques du joueur (relues après chaque partie).
  const [playedIds, setPlayedIds] = useState<number[]>([]);
  const lastSession = installs.lastSession;
  useEffect(() => {
    if (tab !== "recent" || session.offline) return;
    let alive = true;
    backend
      .playerStats(null)
      .then((stats) => alive && setPlayedIds((stats?.recent ?? []).map((g) => g.romId)))
      .catch((e) => console.warn("derniers jeux joués non chargés", e));
    return () => {
      alive = false;
    };
  }, [tab, session.offline, lastSession]);
  // Installés seulement : ceux qu'on peut relancer tout de suite.
  const resumeIds = useMemo(() => playedIds.filter((id) => installs.installed.get(id)?.executable).slice(0, RESUME_COUNT), [playedIds, installs.installed]);
  useEffect(() => {
    const missing = resumeIds.filter((id) => !knownLatest.current(id));
    if (missing.length > 0) backend.gamesByIds(missing).then(addExtra).catch((e) => console.warn("derniers jeux joués non chargés", e));
  }, [resumeIds, addExtra]);

  // Favoris hors de la liste de départ : lus sur le serveur.
  const favoriteIds = favorites.ids;
  useEffect(() => {
    if (tab !== "favorites" || session.offline) return;
    const missing = [...favoriteIds].filter((id) => !allGames.some((g) => g.id === id) && !extra.has(id));
    if (missing.length > 0) backend.gamesByIds(missing).then(addExtra).catch((e) => console.warn("favoris non chargés", e));
  }, [tab, favoriteIds, allGames, extra, addExtra, session.offline]);

  // « Installés » : les jeux installés hors de la liste de départ (émulation…), lus sur le serveur.
  // Identifiants négatifs : programmes partagés (émulateurs), sans fiche RomM.
  const installedIds = useMemo(() => [...installs.installed.keys()].filter((id) => id > 0), [installs.installed]);
  useEffect(() => {
    if (tab !== "library" || kind !== "installed" || session.offline) return;
    const missing = installedIds.filter((id) => !allGames.some((g) => g.id === id) && !extra.has(id));
    if (missing.length > 0) backend.gamesByIds(missing).then(addExtra).catch((e) => console.warn("jeux installés non chargés", e));
  }, [tab, kind, installedIds, allGames, extra, addExtra, session.offline]);

  selectedRef.current = selectedId;

  // Manette (B) ou Échap dans les jeux d'une plateforme : retour à toutes les plateformes.
  useEffect(() => {
    if (selectedId !== null || showSettings || tab !== "library" || consoleKey === null) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      if (document.querySelector("[aria-modal='true'], .dialog-backdrop, .lightbox, .music-panel, .friends-panel")) return;
      leaveConsole();
      playSound("retourSelection");
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selectedId, showSettings, tab, consoleKey]);

  /** Sens du dernier changement de vue (onglet, console, filtre, lettre) ; 0 en revenant d'une fiche. */
  const [slide, setSlide] = useState(0);
  useEffect(() => {
    if (selectedId !== null || showSettings) setSlide(0);
  }, [selectedId, showSettings]);
  /** Fait partir la vue affichée (1 : vers la droite), puis `next` : la suivante arrive de l'autre côté. */
  function slidePage(dir: number, next: () => void) {
    slideOut(grid.current, dir, () => {
      setSlide(dir);
      next();
    }, SLIDING);
  }
  /** Paramètres refermés : la liste arrive comme à un changement d'onglet. */
  function closeSettings() {
    if (selectedId === null) {
      setSlide(1);
      listScroll.current = 0;
    }
    setShowSettings(false);
  }
  function changeKind(to: Kind) {
    if (to === kind) return;
    slideTab(grid.current, KINDS.map((k) => k.id), kind, to, (dir) => {
      setSlide(dir);
      listScroll.current = 0;
      setKind(to);
    }, SLIDING);
  }
  function changeLetter(to: string | null) {
    if (to === letter) return;
    slideTab(grid.current, [null, ...LETTERS], letter, to, (dir) => {
      setSlide(dir);
      listScroll.current = 0;
      setLetter(to);
    }, SLIDING);
  }

  // Retour aux plateformes : le focus revient sur celle qu'on quitte.
  const leftConsole = useRef<string | null>(null);
  function leaveConsole() {
    slidePage(1, () => {
      leftConsole.current = consoleKey;
      listScroll.current = 0;
      setLetter(null); // tout de suite : la grille n'est recréée qu'une fois, le focus reste
      setConsoleKey(null);
    });
  }
  useLayoutEffect(() => {
    if (consoleKey !== null || leftConsole.current === null) return;
    const card = document.querySelector<HTMLElement>(`[data-console="${CSS.escape(leftConsole.current)}"]`);
    leftConsole.current = null;
    card?.focus({ preventScroll: true });
    card?.scrollIntoView({ block: "nearest" });
  }, [consoleKey]);
  // Paramètres refermés : le focus revient sur leur bouton (sur une fiche, « Jouer » l'a déjà pris).
  const settingsOpen = useRef(false);
  useEffect(() => {
    if (settingsOpen.current && !showSettings && document.activeElement === document.body) {
      document.querySelector<HTMLElement>("[data-settings]")?.focus({ preventScroll: true });
    }
    settingsOpen.current = !!showSettings;
  }, [showSettings]);

  // Fiche d'un jeu chargé à la demande : ses fichiers, à l'ouverture de sa page.
  useEffect(() => {
    if (selectedId === null || session.offline) return;
    if (allGames.some((g) => g.id === selectedId) || extra.get(selectedId)?.detailsLoaded) return;
    backend
      .gameDetails(selectedId)
      .then((g) => addExtra([g]))
      .catch(async (e) => setWarning(await handleError(e)));
  }, [selectedId, allGames, extra, addExtra, handleError, session.offline]);

  // Recherche sur tout RomM, en plus de ce qui est déjà chargé.
  const term = query.trim();
  useEffect(() => {
    setSearchIds([]);
    if (term.length < 2 || session.offline || tab !== "library") {
      setSearching(false);
      return;
    }
    setSearching(true);
    let alive = true;
    const timer = window.setTimeout(() => {
      backend
        .searchGames(term)
        .then((list) => {
          if (!alive) return;
          addExtra(list);
          setSearchIds(list.map((g) => g.id));
        })
        .catch((e) => console.warn("recherche impossible", e))
        .finally(() => alive && setSearching(false));
    }, SEARCH_DELAY_MS);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [term, tab, session.offline, addExtra]);
  // Écran révélé à chaque retour dessus, la grille à chaque changement de vue.
  useReveal(root, [showSettings, selectedId === null], { screen: true });
  useReveal(grid, [tab, consoleKey, kind, letter, !!snapshot], { skipFirst: true });

  /** Jeux de la vue courante, avant recherche. */
  const viewGames = useMemo(() => {
    if (tab === "recent") {
      const recents = recentIds.map((id) => extra.get(id)).filter((g): g is Game => !!g && !allGames.some((a) => a.id === g.id));
      return [...allGames, ...recents].sort((a, b) => b.createdAt.localeCompare(a.createdAt) || b.id - a.id).slice(0, RECENT_COUNT);
    }
    if (tab === "favorites") return [...favorites.ids].map((id) => known(id)).filter((g): g is Game => !!g);
    // « Installés » : tous les jeux installés, toutes consoles confondues.
    if (kind === "installed" && consoleKey === null)
      return installedIds.map((id) => known(id)).filter((g): g is Game => !!g).sort((a, b) => collator.compare(a.name, b.name));
    const own = consoleKey === null ? allGames : allGames.filter((g) => gameKey(g) === consoleKey);
    const ownIds = new Set(own.map((g) => g.id));
    const lettered = consoleKey && letter ? (letterPages.get(`${consoleKey}:${letter}`)?.ids ?? []) : [];
    const page = consoleKey ? [...new Set([...(consolePages.get(consoleKey)?.ids ?? []), ...lettered])] : [];
    const loaded = page.map((id) => extra.get(id)).filter((g): g is Game => !!g && !ownIds.has(g.id));
    return [...own, ...loaded].sort((a, b) => collator.compare(a.name, b.name));
  }, [tab, allGames, favorites.ids, consoleKey, consolePages, letter, letterPages, extra, recentIds, known, gameKey, kind, installedIds]);

  const q = term.toLocaleLowerCase("fr");
  // « Récent » montre tous les derniers ajouts, sans filtre.
  const shownKind: Kind = tab === "recent" ? "all" : kind;
  // Recherche : dans la vue courante, plus les résultats de RomM (toute la bibliothèque ou la console ouverte).
  const games = useMemo(() => {
    const local = q ? viewGames.filter((g) => g.name.toLocaleLowerCase("fr").includes(q)) : viewGames;
    const localIds = new Set(local.map((g) => g.id));
    const found = q && tab === "library"
      ? searchIds.map((id) => extra.get(id)).filter((g): g is Game => !!g && !localIds.has(g.id) && (consoleKey === null || gameKey(g) === consoleKey))
      : [];
    return [...local, ...found].filter((g) => matchesKind(g, shownKind, installs.installed));
  }, [q, viewGames, tab, searchIds, extra, consoleKey, gameKey, shownKind, installs.installed]);
  const showPlatforms = tab === "library" && consoleKey === null && !q && kind !== "installed";
  const showLetters = !showPlatforms && tab !== "recent" && tab !== "trophies" && !!snapshot;
  // Lettres qui ont des jeux : ceux de la vue, plus l'index de RomM pour une console chargée à la demande.
  const charIndex = group && lazyUseful ? charIndexes.get(group.key) : undefined;
  const lettersWithGames = useMemo(() => {
    const s = new Set(games.map((g) => letterOf(g.name)));
    for (const k of Object.keys(charIndex?.index ?? {})) s.add(letterOf(k));
    return s;
  }, [games, charIndex]);
  const shownGames = useMemo(() => (letter ? games.filter((g) => letterOf(g.name) === letter) : games), [games, letter]);
  const page = consoleKey ? consolePages.get(consoleKey) : undefined;

  const [trophySub, setTrophySub] = useState<TrophySub>("tous");
  function openTrophies(sub: TrophySub) {
    listScroll.current = 0;
    if (grid.current) grid.current.scrollTop = 0;
    setTrophySub(sub);
  }
  function openTab(t: Tab) {
    const open = () => {
      openTrophies("tous");
      setTab(t);
      setConsoleKey(null);
      setQuery("");
    };
    if (t !== tab)
      slideTab(grid.current, TABS.map((x) => x.id), tab, t, (dir) => {
        setSlide(dir);
        open();
      }, `${SLIDING}, .trophies > :not(.trophy-page, .dialog-backdrop)`);
    else if (consoleKey !== null || (tab === "trophies" && trophySub !== "tous")) slidePage(1, open);
    else open();
  }

  /** Joue une transition en deux temps ; `swap` change d'écran entre les deux. */
  function transition(at: { x: number; y: number }, out: Hack["phase"], into: Hack["phase"], swap: () => void) {
    let timer = 0;
    const finish = () => {
      clearTimeout(timer);
      hackNext.current = null;
      setHack(null);
    };
    const enter = () => {
      clearTimeout(timer);
      swap();
      setHack({ ...at, phase: into });
      hackNext.current = finish;
      timer = window.setTimeout(finish, HACK_IN_MS + HACK_SLACK_MS);
    };
    hackNext.current = enter;
    timer = window.setTimeout(enter, HACK_OUT_MS + HACK_SLACK_MS);
    setHack({ ...at, phase: out });
  }
  /** Étape suivante du passage, appelée à la fin de l'animation en cours. */
  const hackNext = useRef<(() => void) | null>(null);

  /** Ouvre la fiche d'un jeu en zoomant vers sa jaquette. */
  const listScroll = useRef(0);
  // Gardés en mémoire pendant qu'une fiche est ouverte : au retour, l'onglet Trophées reprend sa place.
  const trophies = useTrophies().view;
  const toReview = myReviews(trophies).length;
  /** Trophées obtenus et proposés, par jeu. */
  const trophyCounts = useMemo(() => {
    const counts = new Map<number, { won: number; total: number }>();
    for (const t of offeredTrophies(trophies)) {
      const c = counts.get(t.rom) ?? { won: 0, total: 0 };
      counts.set(t.rom, { won: c.won + (trophies?.data?.mine[t.id]?.obtained ? 1 : 0), total: c.total + 1 });
    }
    return counts;
  }, [trophies]);
  useLayoutEffect(() => {
    if (tab === "trophies" && selectedId === null && grid.current) grid.current.scrollTop = listScroll.current;
  }, [tab, selectedId]);
  const openGameLatest = useRef<(id: number, from: HTMLElement) => void>(() => undefined);
  openGameLatest.current = openGame;
  // Identité stable : une carte ne se redessine pas quand une autre change.
  const onOpenCard = useCallback((id: number, el: HTMLElement) => openGameLatest.current(id, el), []);
  function openGame(id: number, from: HTMLElement) {
    if (hack) return;
    // La liste est recréée au retour : elle reprendra à cette position.
    listScroll.current = grid.current?.scrollTop ?? 0;
    const r = from.getBoundingClientRect();
    openedFrom.current = { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    lastSelected.current = id;
    fromResume.current = !!from.closest(".lib-resume");
    if (!seen.has(id)) {
      const next = new Map(seen).set(id, Date.now());
      setSeen(next);
      saveSeen(next);
    }
    setMusicVersion("eightBit"); // le fondu musical part avec le zoom
    transition(openedFrom.current, "out", "in", () => setSelectedId(id));
  }

  /** Retour à la bibliothèque : le même zoom, à l'envers. */
  function closeGame() {
    if (hack) return;
    playSound("retourSelection");
    setMusicVersion("normal");
    transition(openedFrom.current, "back-out", "back-in", () => setSelectedId(null));
  }

  // La bibliothèque vient d'être recréée : on ramène la jaquette du jeu quitté à
  // l'écran et on recentre le zoom arrière sur elle, avant le premier affichage.
  // Elle reprend aussi le focus : la manette et le clavier repartent d'où ils étaient.
  const returningTo = hack?.phase === "back-in" ? lastSelected.current : null;
  useLayoutEffect(() => {
    if (returningTo === null) return;
    const find = () => {
      const cards = [...document.querySelectorAll<HTMLElement>(`[data-game-id="${returningTo}"]`)];
      // Le même jeu peut être dans « Reprendre » et plus bas : celle d'où l'on est parti.
      return cards.find((c) => !!c.closest(".lib-resume") === fromResume.current) ?? cards[0];
    };
    const land = (card: HTMLElement) => {
      card.focus({ preventScroll: true });
      card.scrollIntoView({ block: "nearest" });
    };
    const card = find();
    if (!card) {
      // Longue liste : la rangée du jeu n'est dessinée qu'une fois la position retrouvée.
      const later = requestAnimationFrame(() => {
        const late = find();
        if (late) land(late);
      });
      return () => cancelAnimationFrame(later);
    }
    land(card);
    const r = card.getBoundingClientRect();
    setHack((h) => h && { ...h, x: r.left + r.width / 2, y: r.top + r.height / 2 });
  }, [returningTo]);

  /**
   * Écran courant, animé pendant le passage vers une fiche. L'enveloppe est
   * toujours là : l'ajouter en cours de route remonterait l'écran (défilement perdu).
   */
  function stage(node: ReactNode, over?: ReactNode) {
    const vars = hack ? ({ "--hx": `${hack.x}px`, "--hy": `${hack.y}px` } as CSSProperties) : undefined;
    return (
      <OfflineContext.Provider value={!!session.offline}>
        <div
          className={hack ? `hack-stage hack-stage--${hack.phase}` : "hack-stage"}
          style={vars}
          onAnimationEnd={(e) => {
            if (e.target === e.currentTarget && e.animationName.startsWith("hack-")) hackNext.current?.();
          }}
        >
          {node}
        </div>
        {over}
        <ReadyToast
          ready={installs.ready}
          name={installs.ready ? (known(installs.ready.romId)?.name ?? installs.ready.name) : ""}
          seen={selectedId !== null && selectedId === installs.ready?.romId && !showSettings}
          hidden={gameRunning}
          onPlay={playNow}
        />
        {session.offline && (
          <div className="offline-banner" role="status">
            <strong>Hors ligne</strong> · Serveur injoignable. Les jeux installés restent jouables ; temps de jeu et sauvegardes partiront à son retour.
          </div>
        )}
      </OfflineContext.Provider>
    );
  }

  /** Boutons en haut à droite : les mêmes dans la bibliothèque et sur la page d'un jeu. */
  const headerActions = (
    <>
      {update && (
        <button className="n-btn n-btn--sm lib-update" onClick={onUpdate} title={`Installer la version ${update.version} (le launcher redémarre)`}>
          Mettre à jour ({update.version})
        </button>
      )}
      <Downloads installs={installs} nameOf={(id) => known(id)?.name ?? `Jeu ${id}`} />
      <FriendsMenu
        offline={session.offline}
        onOpenGame={(id, el) => {
          if (!known(id)) return false;
          openGame(id, el);
          return true;
        }}
        onOpenStats={setStatsFor}
      />
      <ReportsInbox offline={session.offline} />
      {/* Administrateurs de RomM seulement : rien ne s'affiche pour les autres comptes. */}
      <FichesButton offline={!!session.offline} account={`${session.serverUrl ?? ""}|${session.username ?? ""}`} consoles={ficheConsoles} />
      <MusicMenu />
      <button
        className="n-btn n-icon-btn"
        title={loading ? "Chargement…" : "Rafraîchir tout"}
        aria-label="Rafraîchir tout"
        onClick={refreshAll}
        disabled={loading || session.offline}
      >
        <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" className={loading ? "is-spinning" : undefined}>
          <path d="M20 12a8 8 0 1 1-2.34-5.66M20 4v5h-5" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinejoin="round" />
        </svg>
      </button>
      <FullscreenButton />
      <button className="n-btn n-icon-btn" title="Paramètres" aria-label="Paramètres" data-settings onClick={() => setShowSettings(true)}>
        <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
          <path d="M4 7h10M18 7h2M4 17h2M10 17h10" fill="none" stroke="currentColor" strokeWidth="1.8" />
          <rect x="14" y="5" width="4" height="4" fill="none" stroke="currentColor" strokeWidth="1.8" />
          <rect x="6" y="15" width="4" height="4" fill="none" stroke="currentColor" strokeWidth="1.8" />
        </svg>
      </button>
      <ThemeButton />
    </>
  );
  const statsDialog = statsFor !== undefined && (
    <StatsDialog
      playerId={statsFor}
      known={known}
      onOpenGame={(id, el) => {
        if (!known(id)) return false;
        openGame(id, el);
        return true;
      }}
      onClose={() => setStatsFor(undefined)}
    />
  );

  if (showSettings) {
    return stage(
      <Settings
        session={session}
        installs={installs}
        onBack={closeSettings}
        focus={showSettings === "retroachievements" ? "retroachievements" : undefined}
        onLogout={onLogout}
        onCheckUpdates={onCheckUpdates}
        onCacheCleared={() => {
          setSnapshot(null);
          if (!session.offline) refresh();
        }}
      />,
    );
  }

  const selected = selectedId === null ? null : (known(selectedId) ?? null);
  if (selected) {
    return stage(
      <GameDetail
        game={selected}
        platform={snapshot?.platforms.find((p) => p.id === selected.platformId) ?? null}
        target={target}
        installs={installs}
        favorite={favorites.ids.has(selected.id)}
        onToggleFavorite={favorites.offline || favorites.needsRelogin ? null : () => favorites.toggle(selected.id)}
        favoriteError={favorites.error}
        onBack={() => {
          setAutoPlayId(null);
          setBackToAchievements(null);
          closeGame();
        }}
        onError={handleError}
        autoPlay={autoPlayId === selected.id}
        onAutoPlayed={() => setAutoPlayId(null)}
        actions={headerActions}
        refreshKey={refreshTick}
        onLinkRetroAchievements={() => {
          setBackToAchievements(selected.id);
          setShowSettings("retroachievements");
        }}
        openOnAchievements={backToAchievements === selected.id}
      />,
      statsDialog,
    );
  }

  const card = (g: Game) => {
    const p = installs.progress.get(g.id);
    return (
      <GameCard
        game={g}
        fresh={isNew(g, seen)}
        inst={installs.installed.get(g.id)}
        busy={p ? busyLabel(p) : null}
        pct={p ? percent(p) : null}
        favorite={favorites.ids.has(g.id)}
        trophies={trophyCounts.get(g.id)?.total ?? 0}
        won={trophyCounts.get(g.id)?.won ?? 0}
        onOpen={onOpenCard}
      />
    );
  };

  const wrapClass = `lib-grid-wrap ${slide ? "lib-slide" : "n-appear"}`;
  const wrapStyle = { "--slide": slide || 1 } as CSSProperties;
  const fetched = snapshot && new Date(snapshot.fetchedAt * 1000).toLocaleString("fr-FR", { dateStyle: "short", timeStyle: "short" });

  return stage(
    <div className="lib" ref={root}>
      <header className="lib-header">
        <div className="lib-brand">
          <p className="n-subtitle lib-brand-name">
            <Emblem className="brand-logo" />
            FaRFa project
            {appVersion && <span className="lib-version">v{appVersion}</span>}
          </p>
          <PadTabs row="main" className="lib-tabs">
            {TABS.map((t) => (
              <button
                key={t.id}
                role="tab"
                className="lib-tab"
                aria-selected={tab === t.id}
                onClick={() => openTab(t.id)}
              >
                {t.label}
                {t.id === "trophies" && toReview > 0 && (
                  <span className="n-new lib-tab-new" title="Demandes à valider">
                    {toReview}
                  </span>
                )}
              </button>
            ))}
          </PadTabs>
        </div>
        {/* Colonne de droite : le joueur, puis ses actions (même hauteur que les onglets en face). */}
        <div className="lib-status">
          <span className={`lib-user${session.offline ? " is-offline" : ""}`}>
            {avatar.src && <img className="lib-avatar" src={avatar.src} alt="" draggable={false} />}
            {/* Hors ligne : le dernier compte connu, gardé par le launcher. */}
            {session.username}
          </span>
          <div className="lib-actions">{headerActions}</div>
        </div>
      </header>
      {statsDialog}
      <div className="n-rule lib-rule" />

      <div className="lib-toolbar">
        <div className="lib-toolbar-start">
          {tab === "library" && group && (
            <button
              className="n-link"
              onClick={leaveConsole}
            >
              ← Plateformes
            </button>
          )}
          <h2 className="n-section-title lib-view-title">{viewTitle(tab, group)}</h2>
        </div>
        <div className="lib-search-wrap">
          <input
            className="n-input lib-search n-input--soft"
            type="search"
            placeholder={tab === "trophies" ? "Rechercher un trophée…" : "Rechercher un jeu…"}
            aria-label={tab === "trophies" ? "Rechercher un trophée" : "Rechercher un jeu"}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <RequestGameButton offline={!!session.offline} consoles={consoleNames} platformName={platformName} />
        </div>
        {tab !== "trophies" && <span className="n-hint lib-count">
          {(searching || letterLoading) && <span className="n-spinner" />}
          {snapshot && !showPlatforms && `${shownGames.length} jeu${shownGames.length > 1 ? "x" : ""}${page?.hasMore && !letter ? "+" : ""}`}
          {snapshot && showPlatforms && `${platforms.length} plateforme${platforms.length > 1 ? "s" : ""}`}
          {fetched && ` · mis à jour ${fetched}`}
        </span>}
      </div>

      {tab !== "recent" && tab !== "trophies" && (
        <PadTabs row="sub" className="lib-kinds" role="group" aria-label="Type de jeu">
          {KINDS.map((k) => (
            <button key={k.id} className="n-btn lib-kind" aria-pressed={kind === k.id} onClick={() => changeKind(k.id)}>
              {k.label}
            </button>
          ))}
        </PadTabs>
      )}

      {error && <p className="n-alert lib-msg" role="alert">{error}</p>}
      {warning && <p className="n-notice lib-msg">{warning}</p>}
      {shotError && (
        <div className="n-notice lib-msg lib-msg--row" role="alert">
          <span>{shotError}</span>
          <button className="n-btn n-btn--sm" onClick={() => setShotError(null)}>
            Fermer
          </button>
        </div>
      )}
      {hotkeyNotices.map((n) => (
        <p key={n} className="n-notice lib-msg">
          {n} Vous pouvez en changer dans les Paramètres.
        </p>
      ))}
      <UnsortedShots />
      <TrophyNews
        onCreations={() => {
          openTab("trophies");
          setTrophySub("creations");
        }}
      />
      {tab === "favorites" && favorites.error && (
        <div className="n-notice lib-msg lib-msg--row">
          <span>{favorites.error}</span>
          {favorites.needsRelogin && (
            <button
              className="n-btn"
              onClick={async () => {
                await backend.logout().catch(() => undefined);
                onLogout("Reconnectez-vous pour activer les favoris (une seule fois).");
              }}
            >
              Se reconnecter
            </button>
          )}
        </div>
      )}

      <div className="lib-body">
      {tab === "trophies" ? (
      <main className={wrapClass} style={wrapStyle} ref={grid}>
        <TrophiesTab query={q} sub={trophySub} onSub={openTrophies} onSlide={slidePage} />
      </main>
      ) : (
      <main className={wrapClass} style={wrapStyle} key={`${tab}:${consoleKey}:${kind}:${letter ?? ""}`} ref={grid}>
        {!snapshot && loading && (
          <p className="lib-empty">
            <span className="n-spinner" /> Chargement de la bibliothèque…
          </p>
        )}
        {/* Rien à montrer : dire pourquoi, avec de quoi réessayer. */}
        {!loading && !snapshot && shownGames.length === 0 && (
          <EmptyLibrary
            text={session.offline ? "Aucune liste de jeux gardée sur cet ordinateur. Elle se chargera dès que le serveur répondra." : "La liste des jeux n'a pas pu être chargée."}
            onRefresh={session.offline ? null : refreshAll}
          />
        )}
        {showPlatforms && snapshot && !loading && platforms.length === 0 && (
          <EmptyLibrary text={emptyMessage(tab, q, false, kind)} onRefresh={kind === "all" && !session.offline ? refreshAll : null} />
        )}
        {tab === "recent" && !q && resumeIds.some((id) => known(id)) && (
          <section className="lib-day lib-resume">
            <h3 className="lib-day-title">Reprendre</h3>
            <ul className="lib-grid">
              {resumeIds.map((id) => {
                const g = known(id);
                return g && <li key={id}>{card(g)}</li>;
              })}
            </ul>
          </section>
        )}
        {showPlatforms && snapshot && (
          <ul className="lib-platforms">
            {platforms.map(({ group: g, count, fresh }) => (
              <li key={g.key}>
                <PlatformCard group={g} count={count} fresh={fresh} onOpen={() => {
                  slidePage(-1, () => {
                    listScroll.current = 0;
                    setConsoleKey(g.key);
                  });
                }} />
              </li>
            ))}
          </ul>
        )}
        {!showPlatforms && snapshot && shownGames.length === 0 && !page?.loading && !searching && !letterLoading && (
          <EmptyLibrary
            text={letter ? `Aucun jeu à la lettre ${letter}.` : emptyMessage(tab, q, favorites.loading, shownKind)}
            onRefresh={allGames.length === 0 && !loading && !session.offline ? refreshAll : null}
          />
        )}
        {!showPlatforms && tab !== "recent" && (
          <VirtualGrid
            games={shownGames}
            initialScroll={listScroll}
            renderCard={card}
          />
        )}
        {!showPlatforms &&
          tab === "recent" &&
          groupByDay(games).map(({ day, games: list }) => (
            <section key={day ?? "all"} className="lib-day">
              {day && (
                <h3 className="lib-day-title">
                  {day}
                  <span className="lib-day-count">
                    {list.length} jeu{list.length > 1 ? "x" : ""} ajouté{list.length > 1 ? "s" : ""}
                  </span>
                </h3>
              )}
              <ul className="lib-grid">
                {list.map((g) => (
                  <li key={g.id}>
                    {card(g)}
                  </li>
                ))}
              </ul>
            </section>
          ))}
        {!showPlatforms && !q && !letter && group && lazyUseful && page?.hasMore && (
          <LoadMore loading={page.loading} onVisible={() => !page.loading && loadConsole(group, page.ids.length)} />
        )}
      </main>
      )}
      {showLetters && (
        <nav className="lib-letters" aria-label="Filtrer par lettre">
          <button className="lib-letter lib-letter--all" aria-pressed={letter === null} onClick={() => changeLetter(null)} title="Toutes les lettres">
            Tout
          </button>
          {LETTERS.map((l) => (
            <button
              key={l}
              className="lib-letter"
              aria-pressed={letter === l}
              disabled={letter !== l && !lettersWithGames.has(l)}
              title={l === "#" ? "Chiffres, signes et autres alphabets" : `Jeux en ${l}`}
              onClick={() => changeLetter(letter === l ? null : l)}
            >
              {l}
            </button>
          ))}
        </nav>
      )}
      </div>
    </div>,
  );
}

/** Lettres du filtre alphabétique, sur le côté de la grille. */
const LETTERS = ["#", ..."ABCDEFGHIJKLMNOPQRSTUVWXYZ"];

/** Lettre d'un nom pour le filtre : sa première lettre sans accent, sinon « # » (chiffres, signes, japonais…). */
function letterOf(name: string): string {
  const c = name.trim().normalize("NFD").replace(/[̀-ͯ]/g, "").charAt(0).toUpperCase();
  return c >= "A" && c <= "Z" ? c : "#";
}

/**
 * Tranches de la liste triée par nom de RomM dont le premier caractère tombe sous cette lettre,
 * d'après son index alphabétique (caractère → position du premier jeu). Tranches voisines fusionnées.
 */
function letterRanges(index: Record<string, number>, total: number, letter: string): { offset: number; limit: number }[] {
  const entries = Object.entries(index).sort((a, b) => a[1] - b[1]);
  const ranges: { offset: number; limit: number }[] = [];
  entries.forEach(([key, start], i) => {
    const end = i + 1 < entries.length ? entries[i + 1][1] : total;
    if (end <= start || letterOf(key) !== letter) return;
    const last = ranges[ranges.length - 1];
    if (last && last.offset + last.limit === start) last.limit += end - start;
    else ranges.push({ offset: start, limit: end - start });
  });
  return ranges;
}

function viewTitle(tab: Tab, group: ConsoleGroup | null): string {
  if (tab === "recent") return "Derniers ajouts";
  if (tab === "favorites") return "Mes favoris";
  if (tab === "trophies") return "Trophées";
  return group ? group.name : "Plateformes";
}

function emptyMessage(tab: Tab, q: string, favoritesLoading: boolean, kind: Kind): string {
  if (q) return "Aucun jeu ne correspond.";
  if (kind === "installed") return "Aucun jeu installé.";
  if (kind === "recomp") return "Aucune recomp ici.";
  if (kind === "emulation") return "Aucun jeu avec un émulateur ici.";
  if (tab === "favorites") return favoritesLoading ? "Chargement des favoris…" : "Aucun favori pour l'instant : ouvrez un jeu et cliquez « ☆ Favori ».";
  return "Aucun jeu sur le serveur.";
}

/** Page sans rien à montrer : la raison et, si ça peut aider, « Rafraîchir ». */
function EmptyLibrary({ text, onRefresh }: { text: string; onRefresh: (() => void) | null }) {
  return (
    <div className="lib-empty">
      <p>{text}</p>
      {onRefresh && (
        <button className="n-btn" onClick={onRefresh}>
          Rafraîchir
        </button>
      )}
    </div>
  );
}

/** Installation en cours, en un mot ou deux sur la carte : « Téléchargement 42 % », « En pause ». */
function busyLabel(p: ShownProgress): string {
  if (isWaiting(p.phase)) return PHASE_LABELS[p.phase];
  const pct = percent(p);
  return `${p.phase === "download" ? "Téléchargement" : "Installation"}${pct === null ? "…" : ` ${Math.floor(pct)} %`}`;
}

/** Jeux déjà triés du plus récent au plus ancien → un groupe par jour d'ajout. */
function groupByDay(games: Game[]): { day: string; games: Game[] }[] {
  const groups: { day: string; games: Game[] }[] = [];
  for (const g of games) {
    const day = dayOf(g);
    const last = groups[groups.length - 1];
    if (last?.day === day) last.games.push(g);
    else groups.push({ day, games: [g] });
  }
  return groups;
}

/**
 * Grille où seules les rangées proches de l'écran existent : une console compte des
 * milliers de jeux, et les recréer tous au retour d'une fiche figerait la fenêtre.
 * Les rangées absentes sont remplacées par une marge de la même hauteur.
 */
function VirtualGrid({ games, initialScroll, renderCard }: { games: Game[]; initialScroll: { current: number }; renderCard: (g: Game) => ReactNode }) {
  const list = useRef<HTMLUListElement>(null);
  const [metrics, setMetrics] = useState<{ cols: number; rowH: number } | null>(null);
  const [top, setTop] = useState(0);
  const [viewH, setViewH] = useState(window.innerHeight);
  const restored = useRef(false);

  useLayoutEffect(() => {
    const ul = list.current;
    const scroller = ul?.closest(".lib-grid-wrap");
    if (!ul || !scroller) return;
    const measure = () => {
      const first = ul.firstElementChild as HTMLElement | null;
      if (!first) return;
      const style = getComputedStyle(ul);
      const cols = Math.max(1, style.gridTemplateColumns.split(" ").length);
      const rowH = first.offsetHeight + (parseFloat(style.rowGap) || 0);
      setMetrics((m) => (m && m.cols === cols && m.rowH === rowH ? m : { cols, rowH }));
      setViewH(scroller.clientHeight);
    };
    const update = () => setTop(Math.max(0, scroller.scrollTop - ul.offsetTop));
    let frame = 0;
    const onScroll = () => {
      if (!frame) {
        frame = requestAnimationFrame(() => {
          frame = 0;
          update();
        });
      }
    };
    const ro = new ResizeObserver(measure);
    ro.observe(ul);
    ro.observe(scroller);
    scroller.addEventListener("scroll", onScroll, { passive: true });
    measure();
    update();
    return () => {
      ro.disconnect();
      scroller.removeEventListener("scroll", onScroll);
      cancelAnimationFrame(frame);
    };
  }, []);

  const rows = metrics ? Math.ceil(games.length / metrics.cols) : 0;
  let start = 0;
  let end = games.length;
  if (metrics && metrics.rowH > 0) {
    const firstRow = Math.max(0, Math.floor(top / metrics.rowH) - OVERSCAN_ROWS);
    const lastRow = Math.min(rows, Math.ceil((top + viewH) / metrics.rowH) + OVERSCAN_ROWS);
    start = firstRow * metrics.cols;
    end = Math.min(games.length, lastRow * metrics.cols);
  } else {
    // Avant la mesure : juste de quoi mesurer une carte.
    end = Math.min(games.length, 1);
  }
  const before = metrics ? Math.floor(start / metrics.cols) * metrics.rowH : 0;
  const after = metrics ? Math.max(0, (rows - Math.ceil(end / metrics.cols)) * metrics.rowH) : 0;

  // Retour d'une fiche : la position d'avant, une fois la hauteur de la liste connue.
  useLayoutEffect(() => {
    if (restored.current || !metrics) return;
    const scroller = list.current?.closest(".lib-grid-wrap");
    if (!scroller) return;
    restored.current = true;
    // Les cartes n'existent que depuis la mesure : c'est maintenant qu'elles arrivent une par une.
    if (scroller.classList.contains("lib-slide")) reveal(scroller);
    if (initialScroll.current > 0 && games.length > 0) {
      scroller.scrollTop = initialScroll.current;
      setTop(Math.max(0, scroller.scrollTop - (list.current?.offsetTop ?? 0)));
    }
  }, [metrics, games.length, initialScroll]);

  return (
    <ul className="lib-grid" ref={list} style={{ paddingTop: before, paddingBottom: after }}>
      {games.slice(start, end).map((g) => (
        <li key={g.id}>{renderCard(g)}</li>
      ))}
    </ul>
  );
}

/** Page suivante d'une console, chargée quand le bas de la liste arrive à l'écran. */
function LoadMore({ loading, onVisible }: { loading: boolean; onVisible: () => void }) {
  const el = useRef<HTMLDivElement>(null);
  const latest = useRef({ loading, onVisible });
  latest.current = { loading, onVisible };
  // Position relue à chaque défilement et à la fin de chaque page : une page peut laisser le bas
  // encore à l'écran, sans qu'aucun changement ne soit signalé.
  const check = useCallback(() => {
    const node = el.current;
    const scroller = node?.closest(".lib-grid-wrap");
    if (!node || !scroller || latest.current.loading) return;
    if (node.getBoundingClientRect().top < scroller.getBoundingClientRect().bottom + LOAD_MORE_MARGIN_PX) latest.current.onVisible();
  }, []);
  useEffect(() => {
    const scroller = el.current?.closest(".lib-grid-wrap");
    scroller?.addEventListener("scroll", check, { passive: true });
    return () => scroller?.removeEventListener("scroll", check);
  }, [check]);
  useEffect(() => {
    if (!loading) requestAnimationFrame(check);
  }, [loading, check]);
  return (
    <div className="lib-more" ref={el}>
      {loading && <span className="n-spinner" />}
    </div>
  );
}

function PlatformCard({ group, count, fresh, onOpen }: { group: ConsoleGroup; count: number; fresh: number; onOpen: () => void }) {
  const { src } = useFirstImage(group.iconUrls);
  return (
    <button className="pcard n-marquee-host" data-console={group.key} onClick={onOpen} title={group.name}>
      <span className="pcard-icon">{src ? <InkImage ink src={src} /> : <span className="pcard-glyph">◆</span>}</span>
      <span className="pcard-name">{group.name}</span>
      <span className="pcard-foot">
        <span className="pcard-count">
          {count} jeu{count > 1 ? "x" : ""}
        </span>
        {fresh > 0 && (
          <span className="pcard-new">
            <span className="n-new">
              {fresh} nouveau{fresh > 1 ? "x" : ""}
            </span>
          </span>
        )}
      </span>
    </button>
  );
}

/** Comment jouer à ce jeu, s'il n'est pas installé. */
function playBadge(game: Game): { label: string; cls: string } | null {
  if (game.pc) return !isAvailable(game) && game.detailsLoaded ? { label: "Non disponible", cls: "card-badge--muted" } : null;
  const modes = playModes(game);
  if (modes.recomp && modes.emulation) return { label: "Recomp · Émulation", cls: "card-badge--recomp" };
  if (modes.recomp) return { label: "Recomp", cls: "card-badge--recomp" };
  if (modes.emulation) return { label: "Émulation", cls: "card-badge--emu" };
  if (game.recomp) return { label: "Non disponible", cls: "card-badge--muted" };
  return { label: "Pas d'émulateur disponible", cls: "card-badge--muted" };
}

const GameCard = memo(function GameCard({
  game,
  fresh,
  inst,
  busy,
  pct,
  favorite,
  trophies,
  won,
  onOpen,
}: {
  game: Game;
  fresh: boolean;
  inst: InstalledGame | undefined;
  /** Installation en cours : ce que dit l'étiquette (`null` : aucune). */
  busy: string | null;
  pct: number | null;
  favorite: boolean;
  /** Trophées proposés sur ce jeu (0 : pas de compteur) et, parmi eux, ceux du joueur. */
  trophies: number;
  won: number;
  onOpen: (id: number, el: HTMLElement) => void;
}) {
  const badge = busy
    ? { label: busy, cls: "" }
    : hasUpdate(game, inst)
      ? { label: "Mise à jour disponible", cls: "" }
      : inst?.executable
        ? { label: "Installé", cls: "card-badge--ok" }
        : playBadge(game);
  const [kind, setKind] = useState<"box" | "flat" | null>(null);
  return (
    <button className={`card n-marquee-host${kind === "box" ? " card--box3d" : ""}${fresh ? " card--new" : ""}`} data-sound-hover="game" data-game-id={game.id} onClick={(e) => onOpen(game.id, e.currentTarget)} title={game.variant ? `${game.name} · ${game.variant}` : game.name}>
      <div className="card-cover">
        <BoxArt game={game} ink onKind={setKind} />
        {kind === null && !game.boxFaces && <span className="card-placeholder">{game.name}</span>}
        {fresh && <span className="n-new card-new">Nouveau</span>}
        {(game.variant || badge) && (
          <div className="card-tags">
            {game.variant && <span className="card-variant">{game.variant}</span>}
            {badge && <span className={`card-badge ${badge.cls}`}>{badge.label}</span>}
          </div>
        )}
        {trophies > 0 && (
          <span className="card-trophies" title={`Trophées obtenus : ${won} sur ${trophies}`}>
            <TrophyIcon />
            {won}/{trophies}
          </span>
        )}
        {pct !== null && <ThinBar pct={pct} />}
        {favorite && (
          <span className="card-fav" title="Favori">
            ★
          </span>
        )}
      </div>
      <Marquee className="card-name" text={game.name} onHover />
    </button>
  );
});
