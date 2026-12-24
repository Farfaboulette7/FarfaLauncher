import { useEffect, useRef } from "react";
import { padTarget, scrollBox } from "../gamepad";
import "./PadCursor.css";

/** Durée du glissement d'un élément à l'autre. */
const GLIDE_MS = 220;
/** Vitesse du glissement : plus petit, plus vif. */
const GLIDE_TAU = 40;

/** Navigation à la manette : un cadre et la flèche YoRHa, qui glissent d'un élément à l'autre
 *  (le même curseur que sur le Steam Deck, NierGrid.tsx de NieRDeck). */
export function PadCursor() {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const root = document.documentElement;
    const cursor = ref.current;
    if (!cursor) return;
    let raf = 0;
    let target: HTMLElement | null = null;
    let clip: HTMLElement | null = null;
    let since = 0;
    let prev = 0;
    /** Place affichée [x, y, largeur, hauteur] ; rien : il apparaît sans glisser. */
    let at: number[] | null = null;
    // À chaque image : l'élément bouge aussi quand la liste défile ou que la page change.
    const frame = (now: number) => {
      raf = requestAnimationFrame(frame);
      const el = padTarget();
      if (el !== target) {
        target = el;
        clip = el && scrollBox(el);
        since = now;
        cursor.dataset.arrow = String(!!el?.matches(".card, .pcard"));
      }
      const r = el?.getBoundingClientRect();
      const box = clip?.getBoundingClientRect();
      const middle = r ? r.top + r.height / 2 : 0;
      const shown = !!r && (!box || (middle > box.top && middle < box.bottom));
      cursor.hidden = !shown;
      if (!el || !r || !shown) {
        at = null;
        return;
      }
      // Couleur lue sur l'élément : la visionneuse et la notice gardent celles du mode clair, et le thème peut changer.
      const colors = getComputedStyle(el);
      cursor.style.setProperty("--cursor-ink", colors.getPropertyValue("--nier-low"));
      cursor.style.setProperty("--arrow-ink", colors.getPropertyValue("--nier-ink"));
      const goal = [r.left, r.top, r.width, r.height];
      const pull = now - since > GLIDE_MS ? 1 : 1 - Math.exp(-(now - prev) / GLIDE_TAU);
      prev = now;
      at = at ? at.map((v, i) => v + (goal[i] - v) * pull) : goal;
      cursor.style.transform = `translate(${at[0]}px, ${at[1]}px)`;
      cursor.style.width = `${at[2]}px`;
      cursor.style.height = `${at[3]}px`;
      // Battement du cadre : 3 px de chaque côté, quelle que soit la taille de l'élément.
      cursor.style.setProperty("--aim", `${1 - 6 / (at[2] + 18)}, ${1 - 6 / (at[3] + 18)}`);
    };
    const sync = () => {
      cancelAnimationFrame(raf);
      target = at = null;
      cursor.hidden = true;
      if (root.classList.contains("pad-nav")) raf = requestAnimationFrame(frame);
    };
    let on = false;
    const check = () => {
      if (root.classList.contains("pad-nav") === on) return;
      on = !on;
      sync();
    };
    check();
    const watch = new MutationObserver(check);
    watch.observe(root, { attributes: true, attributeFilter: ["class"] });
    return () => {
      watch.disconnect();
      cancelAnimationFrame(raf);
    };
  }, []);
  return (
    <div className="pad-cursor" ref={ref} aria-hidden="true" hidden>
      <span className="pad-cursor-frame" />
      <span className="pad-cursor-arrow" />
    </div>
  );
}
