import { ReactNode, useEffect } from "react";
import { createPortal } from "react-dom";
import { useCachedImage } from "../hooks/useCachedImage";

/** Images en plein écran (du serveur, ou fournies avec le launcher : adresse en « / »), une à la fois : flèches pour naviguer, Échap ou clic pour fermer. */
export function Lightbox({ urls, index, caption, onIndex, onClose }: { urls: string[]; index: number; caption?: ReactNode; onIndex: (i: number) => void; onClose: () => void }) {
  const own = urls[index].startsWith("/");
  const cached = useCachedImage(own ? null : urls[index]);
  const { src, failed } = own ? { src: urls[index], failed: false } : cached;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      if (e.key === "ArrowRight") onIndex((index + 1) % urls.length);
      if (e.key === "ArrowLeft") onIndex((index - 1 + urls.length) % urls.length);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [index, urls.length, onIndex, onClose]);

  // Au niveau de la page : dans un onglet, le panneau du jeu la couperait.
  return createPortal(
    <div className="lightbox" onClick={onClose} role="dialog" aria-modal="true">
      {src ? <img src={src} alt="" onClick={(e) => e.stopPropagation()} /> : failed ? <span className="lightbox-count">Image indisponible.</span> : <span className="n-spinner" />}
      {caption && <span className="lightbox-count">{caption}</span>}
      <span className="lightbox-count">
        {urls.length > 1 && `${index + 1} / ${urls.length} · ← → pour naviguer · `}Retour pour fermer
      </span>
    </div>,
    document.body,
  );
}
