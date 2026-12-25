// Navigation à la manette : croix ou stick gauche pour déplacer le focus vers
// l'élément le plus proche dans la direction, A pour valider, B pour revenir
// (comme Échap), LB/RB pour changer d'onglet, LT/RT de sous-onglet ou de filtre,
// stick droit pour défiler, View (Select) pour le plein écran.
// Manettes lues par le Rust (gamepad.rs, SDL).
import { listen } from "@tauri-apps/api/event";
import { backend, GAMEPAD_EVENT, PadEvent, PadInfo, PadLayout } from "./api/backend";
import { confirmButtons } from "./padLayouts";

type Dir = "up" | "down" | "left" | "right";
type Listener = (e: PadEvent) => void;

const listeners = new Set<Listener>();
const layouts = new Map<number, PadLayout>();
let captures = 0;

/** Manette qui pilote le launcher (famille de boutons), ou null à la souris. */
let driver: PadLayout | null = null;
const driverListeners = new Set<() => void>();
export const padDriver = () => driver;
export function onPadDriver(fn: () => void): () => void {
  driverListeners.add(fn);
  return () => driverListeners.delete(fn);
}
function setDriver(to: PadLayout | null) {
  if (to === driver) return;
  driver = to;
  document.documentElement.classList.toggle("pad-nav", to !== null);
  driverListeners.forEach((fn) => fn());
}

/** Évènements bruts des manettes (page « Contrôles »). */
export function onPad(fn: Listener): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

/** Famille de la manette (noms des boutons). */
export function padLayoutOf(pad: number): PadLayout {
  return layouts.get(pad) ?? "generic";
}

/** Suspend la navigation (capture d'un bouton) ; renvoie la fonction de reprise. */
export function capturePad(): () => void {
  captures++;
  let done = false;
  return () => {
    if (!done) captures--;
    done = true;
  };
}

const FOCUSABLE =
  "button:not([disabled]), a[href], input:not([disabled]):not([type='hidden']), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex='-1'])";
const REPEAT_DELAY = 380;
const REPEAT_EVERY = 110;

let held: Dir | null = null;
let repeat: number | undefined;
const stick = { lx: 0, ly: 0, ry: 0 };
let stickDir: Dir | null = null;
let scrolling = false;

function visible(el: HTMLElement): boolean {
  const r = el.getBoundingClientRect();
  if (r.width === 0 || r.height === 0) return false;
  const style = getComputedStyle(el);
  return style.visibility !== "hidden" && style.display !== "none";
}

/** Zone de navigation : la fenêtre modale ouverte, sinon toute la page. */
function scope(): ParentNode {
  const modals = document.querySelectorAll<HTMLElement>("[aria-modal='true'], .dialog-backdrop");
  return modals.length ? modals[modals.length - 1] : document;
}

function candidates(): HTMLElement[] {
  return Array.from(scope().querySelectorAll<HTMLElement>(FOCUSABLE)).filter(visible);
}

/** Élément qui a le curseur de la manette (celui de la fenêtre ouverte, s'il y en a une). */
export function padTarget(): HTMLElement | null {
  const el = document.activeElement as HTMLElement | null;
  if (!el || el === document.body || !visible(el) || !scope().contains(el)) return null;
  return el;
}

function focus(el: HTMLElement) {
  el.focus({ preventScroll: true });
  el.scrollIntoView({ block: "nearest", inline: "nearest" });
}

/** Élément le plus proche dans la direction : écart sur l'axe, puis décalage sur l'autre. */
function move(dir: Dir) {
  const from = padTarget();
  const all = candidates();
  if (!all.length) {
    // Fenêtre sans bouton (visionneuse de captures) : elle écoute les flèches.
    key({ left: "ArrowLeft", right: "ArrowRight", up: "ArrowUp", down: "ArrowDown" }[dir]);
    return;
  }
  if (!from) {
    // Premier appui : le bouton Jouer ou Installer d'une fiche, sinon la première carte, sinon le premier élément.
    const first = all.find((e) => e.matches(".gd-actions .n-btn--primary")) ?? all.find((e) => e.closest(".gd-actions-body") ?? e.classList.contains("card")) ?? all[0];
    focus(first);
    return;
  }
  // Curseur de volume : gauche et droite le règlent, haut et bas en sortent.
  if (from instanceof HTMLInputElement && from.type === "range" && (dir === "left" || dir === "right")) {
    if (dir === "right") from.stepUp();
    else from.stepDown();
    from.dispatchEvent(new Event("input", { bubbles: true }));
    return;
  }
  const a = from.getBoundingClientRect();
  // Liste défilée au stick droit : on repart de ce qui est à l'écran, pas de l'élément resté loin.
  const view = scrollBox(from)?.getBoundingClientRect();
  if (view && (a.bottom <= view.top || a.top >= view.bottom)) {
    const seen = all.find((e) => {
      const r = e.getBoundingClientRect();
      return scrollBox(e) === scrollBox(from) && r.top >= view.top && r.bottom <= view.bottom;
    });
    if (seen) return focus(seen);
  }
  let best: HTMLElement | null = null;
  let bestScore = Infinity;
  for (const el of all) {
    if (el === from || el.contains(from) || from.contains(el)) continue;
    const b = el.getBoundingClientRect();
    let gap: number;
    let side: number;
    if (dir === "down" || dir === "up") {
      gap = dir === "down" ? b.top - a.bottom : a.top - b.bottom;
      if ((dir === "down" ? b.top + b.height / 2 <= a.top + a.height / 2 : b.top + b.height / 2 >= a.top + a.height / 2) || gap < -a.height / 2) continue;
      side = Math.max(0, b.left - a.right, a.left - b.right);
      side += Math.abs(b.left + b.width / 2 - (a.left + a.width / 2)) / 10;
    } else {
      gap = dir === "right" ? b.left - a.right : a.left - b.right;
      if ((dir === "right" ? b.left + b.width / 2 <= a.left + a.width / 2 : b.left + b.width / 2 >= a.left + a.width / 2) || gap < -a.width / 2) continue;
      side = Math.max(0, b.top - a.bottom, a.top - b.bottom);
      side += Math.abs(b.top + b.height / 2 - (a.top + a.height / 2)) / 10;
    }
    const score = Math.max(0, gap) + side * 3;
    if (score < bestScore) {
      bestScore = score;
      best = el;
    }
  }
  if (best) focus(best);
}

function press(dir: Dir) {
  held = dir;
  window.clearTimeout(repeat);
  move(dir);
  const again = (delay: number) => {
    repeat = window.setTimeout(() => {
      if (held !== dir) return;
      move(dir);
      again(REPEAT_EVERY);
    }, delay);
  };
  again(REPEAT_DELAY);
}

function release(dir: Dir) {
  if (held !== dir) return;
  held = null;
  window.clearTimeout(repeat);
}

function key(name: string) {
  const target = document.activeElement ?? document.body;
  target.dispatchEvent(new KeyboardEvent("keydown", { key: name, code: name, bubbles: true }));
}

/** Rangée d'onglets : `main` (onglets de l'écran) avec LB/RB, `sub` (sous-onglets, filtres) avec LT/RT. */
export type TabRow = "main" | "sub";

/** Onglet précédent ou suivant de la rangée (PadTabs.tsx) ; rien si l'écran n'en a pas. */
function switchTab(row: TabRow, step: number) {
  const list = Array.from(scope().querySelectorAll<HTMLElement>(`[data-pad-tabs="${row}"]`)).find((l) => visible(l) && !l.closest("[data-leaving]"));
  if (!list) return;
  const tabs = Array.from(list.querySelectorAll<HTMLButtonElement>("button:not([disabled])"));
  const at = tabs.findIndex((t) => t.matches("[aria-selected='true'], [aria-pressed='true']"));
  const next = tabs[(at + step + tabs.length) % tabs.length];
  if (next) {
    next.click();
    focus(next);
  }
}

/** Zone qui défile autour d'un élément, s'il y en a une. */
export function scrollBox(el: Element | null): HTMLElement | null {
  for (let e = el; e && e !== document.body; e = e.parentElement) {
    const s = getComputedStyle(e);
    if (/(auto|scroll)/.test(s.overflowY) && e.scrollHeight > e.clientHeight) return e as HTMLElement;
  }
  return null;
}

function scrollParent(el: Element | null): HTMLElement {
  return scrollBox(el) ?? document.querySelector<HTMLElement>(".lib-grid-wrap, .gd-content") ?? (document.scrollingElement as HTMLElement);
}

/** View / Select : bascule plein écran / fenêtre (comme F11). */
function toggleFullscreen() {
  backend
    .isFullscreen()
    .then((on) => backend.setFullscreen(!on))
    .catch(() => undefined);
}

function scrollLoop() {
  if (Math.abs(stick.ry) < 0.2) {
    scrolling = false;
    return;
  }
  scrollParent(document.activeElement).scrollBy(0, stick.ry * 18);
  requestAnimationFrame(scrollLoop);
}

function onStick() {
  const { lx, ly } = stick;
  const mag = Math.max(Math.abs(lx), Math.abs(ly));
  const dir: Dir | null = mag > 0.6 ? (Math.abs(lx) > Math.abs(ly) ? (lx > 0 ? "right" : "left") : ly > 0 ? "down" : "up") : mag < 0.4 ? null : stickDir;
  if (dir === stickDir) return;
  if (stickDir) release(stickDir);
  stickDir = dir;
  if (dir) press(dir);
}

function navigate(e: PadEvent) {
  if (e.kind === "axis") {
    if (e.axis === "lx" || e.axis === "ly") {
      stick[e.axis] = e.value;
      onStick();
    } else if (e.axis === "ry") {
      stick.ry = e.value;
      if (!scrolling && Math.abs(e.value) >= 0.2) {
        scrolling = true;
        requestAnimationFrame(scrollLoop);
      }
    }
    return;
  }
  if (e.kind !== "button") return;
  if (e.button === "up" || e.button === "down" || e.button === "left" || e.button === "right") {
    if (e.pressed) press(e.button);
    else release(e.button);
    return;
  }
  if (!e.pressed) return;
  const { confirm, back } = confirmButtons(layouts.get(e.pad) ?? "generic");
  if (e.button === confirm) {
    const el = padTarget();
    if (el) el.click();
    else move("down");
    return;
  }
  if (e.button === back) {
    key("Escape");
    return;
  }
  switch (e.button) {
    case "lb":
      switchTab("main", -1);
      break;
    case "rb":
      switchTab("main", 1);
      break;
    case "lt":
      switchTab("sub", -1);
      break;
    case "rt":
      switchTab("sub", 1);
      break;
    case "select":
      toggleFullscreen();
      break;
  }
}

/** Manettes connues (pour la page « Contrôles »), dans l'ordre de branchement. */
export async function listPads(): Promise<PadInfo[]> {
  return backend.gamepads().catch(() => []);
}

const ARROWS: Record<string, Dir> = { ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right" };

/** Flèches du clavier : d'un élément à l'autre, comme la croix de la manette. */
function onArrow(e: KeyboardEvent) {
  const dir = ARROWS[e.key];
  if (!dir || !e.isTrusted || e.defaultPrevented || captures > 0 || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
  const el = e.target instanceof HTMLElement ? e.target : null;
  if (el?.isContentEditable || el?.matches("textarea, select, input:not([type='checkbox']):not([type='radio']):not([type='range'])")) return;
  const side = dir === "left" || dir === "right";
  // Gauche et droite servent déjà : pages du livret, visionneuse, curseur de volume.
  if (document.querySelector(".pdf--full") || (side && (el?.matches("input[type='range']") || document.querySelector(".pdf-stage")))) return;
  if (!candidates().length) return;
  e.preventDefault();
  move(dir);
}

/** À appeler au démarrage. */
export function startGamepad() {
  window.addEventListener("keydown", onArrow);
  // Entrée gardée appuyée sur une jaquette : la fiche s'ouvre avec le focus sur « Installer », la
  // répétition de la touche ne doit pas l'actionner.
  window.addEventListener("keydown", (e) => e.repeat && e.key === "Enter" && e.target instanceof HTMLButtonElement && e.preventDefault());
  // Curseur (PadCursor.tsx) visible seulement en navigation à la manette.
  // (mousemove sans déplacement : envoyé par le moteur après un défilement.)
  const mouse = (e: MouseEvent) => (e.type === "mousedown" || e.movementX || e.movementY) && setDriver(null);
  window.addEventListener("mousemove", mouse, { passive: true });
  window.addEventListener("mousedown", mouse, { passive: true });
  const dispatch = (payload: PadEvent) => {
    if (payload.kind === "connected" || payload.kind === "layout") layouts.set(payload.pad, payload.layout);
    if (payload.kind === "layout") return;
    listeners.forEach((fn) => fn(payload));
    if (captures > 0 || payload.kind === "connected" || payload.kind === "disconnected") return;
    // Un stick usé qui frémit ne prend pas la main sur la souris.
    if (payload.kind !== "axis" || Math.abs(payload.value) > 0.4) setDriver(padLayoutOf(payload.pad));
    navigate(payload);
  };
  backend
    .gamepads()
    .then((list) => list.forEach((p) => layouts.set(p.pad, p.layout)))
    .catch(() => undefined);
  listen<PadEvent>(GAMEPAD_EVENT, ({ payload }) => dispatch(payload));
}
