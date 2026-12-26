// Fermeture animée des fenêtres et des menus. React retire l'élément tout de suite, quel que soit
// le bouton qui a fermé : une copie inerte s'efface à sa place, sans retarder ni bloquer la suite.
import { flushSync } from "react-dom";

const EXIT_MS = 140;
/** Départ sur le côté : écart entre deux fenêtres ou deux cartes, et retard de la dernière. */
const WINDOW_STEP_MS = 60;
const CARD_STEP_MS = 15;
const LAST_MS = 180;
/** … et la dernière partie (200 ms, `n-slide-out`, nier.css). */
const SLIDE_MS = LAST_MS + 200;
/** Images laissées au moteur web pour peindre la copie avant de retirer la page qu'elle remplace. */
const DRAW_FRAMES = 2;
/** … au plus tard (fenêtre masquée : le moteur ne donne plus d'images). */
const DRAW_MAX_MS = 150;
/** Place gardée de chaque côté de la page qui part (elle glisse de 28 px). */
const ROOM = 40;

/** Changement de page qui attend que la copie soit peinte. */
let waiting: (() => void) | null = null;

/** Appelle `next` une fois ce qui vient d'être ajouté réellement peint. */
function onceDrawn(next: () => void) {
  let frames = 0;
  const go = () => {
    if (waiting !== go) return;
    waiting = null;
    window.clearTimeout(late);
    next();
  };
  const count = () => (++frames > DRAW_FRAMES ? go() : requestAnimationFrame(count));
  const late = window.setTimeout(go, DRAW_MAX_MS);
  waiting = go;
  requestAnimationFrame(count);
}

function ghost(el: HTMLElement, ms: number | null = EXIT_MS): HTMLElement | undefined {
  if (document.documentElement.classList.contains("motion-low")) return;
  const box = el.getBoundingClientRect();
  if (box.width === 0) return;
  const copy = el.cloneNode(true) as HTMLElement;
  // Ni fenêtre modale, ni focus : la manette et Échap ne doivent pas la voir.
  for (const name of ["role", "aria-modal", "aria-label"]) copy.removeAttribute(name);
  copy.classList.replace("dialog-backdrop", "dialog-ghost");
  copy.setAttribute("aria-hidden", "true");
  copy.inert = true;
  copy.dataset.leaving = "";
  Object.assign(copy.style, { position: "fixed", inset: "auto", left: `${box.left}px`, top: `${box.top}px`, width: `${box.width}px`, height: `${box.height}px`, margin: "0" });
  document.body.append(copy);
  // Une copie repart du haut : même défilement que l'original.
  const twins = copy.querySelectorAll("*");
  copy.scrollTop = el.scrollTop;
  el.querySelectorAll("*").forEach((n, i) => n.scrollTop > 0 && (twins[i].scrollTop = n.scrollTop));
  // … et ses canvas sont vides (pages du livret).
  const drawn = copy.querySelectorAll("canvas");
  el.querySelectorAll("canvas").forEach((c, i) => c.width > 0 && c.height > 0 && drawn[i].getContext("2d")?.drawImage(c, 0, 0));
  if (ms !== null) window.setTimeout(() => copy.remove(), ms);
  return copy;
}

/**
 * Page quittée pour une autre : ses fenêtres (`items`, sinon ses enfants) partent l'une après l'autre
 * sur le côté. `next` change de page, une fois la copie peinte par-dessus l'originale : le moteur web
 * peint en tâche de fond, et changer tout de suite laissait l'écran vide quelques images (clignotement).
 * `to` : 1 vers la droite, -1 vers la gauche.
 */
export function slideOut(el: HTMLElement | null, to: number, next: () => void, items?: string) {
  // Deux changements coup sur coup : le premier se termine d'abord, le second se fait sans départ animé.
  if (waiting) {
    waiting();
    return next();
  }
  if (!el) return next();
  const box = el.getBoundingClientRect();
  const view = el.parentElement?.getBoundingClientRect() ?? box;
  const copy = ghost(el, null);
  if (!copy) return next();
  copy.dataset.leaving = "slide";
  copy.style.setProperty("--slide", String(to));
  // Place de chaque côté pour le glissement ; sans barre de défilement, la largeur est gardée.
  const style = getComputedStyle(el);
  copy.style.overflow = "hidden";
  copy.style.left = `${box.left - ROOM}px`;
  copy.style.width = `${box.width + 2 * ROOM}px`;
  copy.style.paddingLeft = `${parseFloat(style.paddingLeft) + ROOM}px`;
  copy.style.paddingRight = `${parseFloat(style.paddingRight) + el.offsetWidth - el.clientWidth + ROOM}px`;
  // Petite fenêtre : c'est le parent qui défile, la copie ne doit pas dépasser sur l'en-tête.
  copy.style.clipPath = `inset(${Math.max(0, view.top - box.top)}px 0 ${Math.max(0, box.bottom - view.bottom)}px)`;
  const all = (root: HTMLElement) => [...(items ? root.querySelectorAll<HTMLElement>(items) : (root.children as HTMLCollectionOf<HTMLElement>))];
  const step = items ? CARD_STEP_MS : WINDOW_STEP_MS;
  const twins = all(copy);
  let shown = 0;
  all(el).forEach((item, i) => {
    const r = item.getBoundingClientRect();
    if (r.bottom <= view.top || r.top >= view.bottom) return;
    twins[i].dataset.slide = "";
    twins[i].style.setProperty("--slide-delay", `${Math.min(shown++ * step, LAST_MS)}ms`);
    // Pas encore tout à fait arrivée (clics rapides) : elle repart de là où elle en est.
    twins[i].style.setProperty("--from", getComputedStyle(item).opacity);
  });
  // Texte en cours d'écriture (reveal.ts) : personne ne le finira sur la copie, il y est entier.
  copy.querySelectorAll(".n-reveal-copy").forEach((n) => n.remove());
  copy.querySelectorAll<HTMLElement>("[style*='text-fill']").forEach((n) => n.style.removeProperty("-webkit-text-fill-color"));
  // La page s'arrête où la copie l'a prise : les cartes arrivées pendant l'attente disparaîtraient d'un coup.
  const running = el.getAnimations({ subtree: true }).filter((a) => a.playState === "running");
  running.forEach((a) => a.pause());
  onceDrawn(() => {
    flushSync(next);
    if (el.isConnected) running.forEach((a) => a.play());
    copy.dataset.leaving = "gone";
    window.setTimeout(() => copy.remove(), SLIDE_MS);
  });
}

/** Passe d'un onglet à l'autre de `order` : vers un onglet de gauche, tout part à droite (colonnes de NieRTab). `next` reçoit le sens. */
export function slideTab<T>(el: HTMLElement | null, order: T[], from: T, to: T, next: (dir: number) => void, items?: string) {
  const dir = order.indexOf(to) < order.indexOf(from) ? 1 : -1;
  slideOut(el, dir, () => next(dir), items);
}

/** À poser en `ref` sur l'élément : sa disparition est animée. */
export function ghostOnExit(el: HTMLElement | null) {
  return () => {
    if (el?.isConnected) ghost(el);
  };
}
