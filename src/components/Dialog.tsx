import { ReactNode, useEffect, useLayoutEffect, useRef } from "react";
import { ghostOnExit } from "../exit";
import "./Dialog.css";

interface Props {
  title: string;
  children: ReactNode;
  /** Absent : les boutons sont dans le contenu (formulaire), et un clic à côté ne ferme pas. */
  actions?: ReactNode;
  onClose?: () => void;
  /** Classe en plus sur la fenêtre (taille propre à une fenêtre). */
  className?: string;
}

/** Fenêtre modale au style YoRHa (Échap ferme si `onClose` est fourni). */
export function Dialog({ title, children, actions, onClose, className }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const root = useRef<HTMLDivElement>(null);
  // Lu au premier rendu, avant qu'un autoFocus de la fenêtre ne prenne le focus.
  const before = useRef(document.activeElement as HTMLElement | null);
  useLayoutEffect(() => ghostOnExit(root.current), []);
  // Focus dans la fenêtre à l'ouverture, rendu à l'élément d'avant à la fermeture
  // (sinon la manette repart de la première carte de la page).
  useEffect(() => {
    const back = before.current;
    if (!box.current?.contains(document.activeElement)) {
      box.current?.querySelector<HTMLElement>("input, textarea, select, button, [tabindex]:not([tabindex='-1'])")?.focus({ preventScroll: true }); // la fenêtre s'ouvre en haut
    }
    return () => back?.focus?.();
  }, []);

  useEffect(() => {
    if (!onClose) return;
    const onKey = (e: KeyboardEvent) => {
      // Une autre fenêtre ou une image ouverte par-dessus se ferme d'abord.
      if ([...document.querySelectorAll("[aria-modal='true']")].pop() !== root.current) return;
      // Une liste déroulante ouverte se ferme d'abord (Choice gère Échap elle-même).
      if (e.key === "Escape" && !(e.target as Element | null)?.closest?.(".choice")?.querySelector(".choice-list")) {
        e.stopImmediatePropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);

  return (
    <div
      ref={root}
      className="dialog-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={title}
      // Clic à côté de la fenêtre : comme « Annuler », sauf si on perdait un texte.
      onClick={(e) => actions !== undefined && e.target === e.currentTarget && onClose?.()}
    >
      <div ref={box} className={`dialog n-panel n-appear${className ? ` ${className}` : ""}`}>
        <div className="n-panel-header">{title}</div>
        <div className="n-panel-body dialog-body">{children}</div>
        {actions && <div className="dialog-actions">{actions}</div>}
      </div>
    </div>
  );
}
