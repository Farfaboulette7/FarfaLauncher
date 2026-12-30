// « Comment ça marche » : l'aide de l'onglet Trophées, aussi ouverte par les liens des fenêtres de
// demande et de proposition. Images : captures de la version de test (docs/trophees.md, « Refaire
// les images de l'aide »).
import { TrophyRank } from "../api/backend";
import { ReactNode, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import cadre from "../assets/aide/cadre.webp";
import captures from "../assets/aide/captures.webp";
import demande from "../assets/aide/demande.webp";
import propositions from "../assets/aide/propositions.webp";
import proposer from "../assets/aide/proposer.webp";
import suivi from "../assets/aide/suivi.webp";
import trophee from "../assets/aide/trophee.webp";
import valider from "../assets/aide/valider.webp";
import { Dialog } from "./Dialog";
import { hotkeyLabel, useHotkeys } from "./HotkeySetting";
import { Lightbox } from "./Lightbox";
import { RANKS, RankTag } from "./TrophyRank";
import "./TrophyHelp.css";

const SECTIONS = {
  bref: "En bref",
  capture: "Prendre une capture",
  obtenir: "Obtenir un trophée",
  rangs: "Les rangs",
  photo: "Changer la photo",
  creer: "Créer un trophée",
  valider: "Valider les demandes de ses amis",
  questions: "Questions fréquentes",
};
export type HelpSection = keyof typeof SECTIONS;

/** Image d'une étape ; un clic l'agrandit. `alt` dit aussi ce que montrent les numéros. */
function Shot({ src, alt }: { src: string; alt: string }) {
  const [zoom, setZoom] = useState(false);
  return (
    <>
      <button className="help-shot" aria-label={`Agrandir : ${alt}`} onClick={() => setZoom(true)}>
        <img src={src} alt={alt} loading="lazy" />
      </button>
      {zoom && <Lightbox urls={[src]} index={0} caption={alt} onIndex={() => undefined} onClose={() => setZoom(false)} />}
    </>
  );
}

export function TrophyHelp({ at }: { at?: HelpSection }) {
  const root = useRef<HTMLDivElement>(null);
  const keys = useHotkeys()?.capture.keys;
  const go = (id: HelpSection) => root.current?.querySelector(`[data-help="${id}"]`)?.scrollIntoView({ block: "start" });
  useEffect(() => {
    if (at) go(at);
  }, [at]);
  const part = (id: HelpSection, children: ReactNode) => (
    <section data-help={id}>
      <h3 className="lib-day-title">{SECTIONS[id]}</h3>
      {children}
    </section>
  );
  return (
    <div className="trophy-help" ref={root}>
      <nav className="help-summary" aria-label="Sommaire">
        {(Object.keys(SECTIONS) as HelpSection[]).map((id) => (
          <button key={id} className="n-link" onClick={() => go(id)}>
            {SECTIONS[id]}
          </button>
        ))}
      </nav>

      {part(
        "bref",
        <>
          <ol className="help-steps">
            <li>Prenez une capture</li>
            <li>Proposez-la</li>
            <li>Elle est validée</li>
            <li>Le trophée garde votre photo</li>
          </ol>
          <p>Un trophée est un défi inventé par un joueur ou un administrateur. Votre photo prouve que vous l'avez réussi.</p>
        </>,
      )}

      {part(
        "capture",
        <>
          <ul>
            <li>
              <strong>Au clavier</strong> : {keys ? <kbd>{hotkeyLabel(keys)}</kbd> : "aucun raccourci n'est réglé sur cet ordinateur"} pendant la partie. Il se change dans les Paramètres.
            </li>
            <li>
              <strong>À la manette</strong> : maintenez Start et Select une seconde, puis choisissez « Prendre une capture » dans le menu.
            </li>
            <li>
              <strong>Sur Steam Deck</strong> : STEAM + R1. La capture arrive quand vous fermez le jeu.
            </li>
            <li>
              <strong>Une ancienne image</strong> : sur la page du jeu, onglet Captures, « Importer des images ».
            </li>
          </ul>
          <p className="n-notice">Vos captures restent sur votre ordinateur. Celle que vous proposez pour un trophée va sur le serveur, visible par tous les joueurs.</p>
          <Shot src={captures} alt="Onglet Captures d'un jeu. 1 : importer une ancienne image. 2 : proposer une capture pour un trophée." />
        </>,
      )}

      {part(
        "obtenir",
        <>
          <p>Ouvrez le trophée, puis « Demander la validation ». Vous pouvez aussi partir de la capture, dans Captures.</p>
          <Shot src={trophee} alt="Trophée ouvert. 1 : le défi à réussir. 2 : le bouton « Demander la validation »." />
          <p>Choisissez la capture qui montre votre réussite.</p>
          <Shot src={demande} alt="Fenêtre de demande. 1 : la capture choisie. 2 : un commentaire si besoin. 3 : le bouton pour l'envoyer." />
          <p>
            <strong>Une vidéo en plus ?</strong> « Ajouter une vidéo », sous la capture. Elle part sur la chaîne YouTube des trophées, non répertoriée, et se regarde ici. Elle peut durer jusqu'à 12 heures.
          </p>
          <p>
            <strong>« Pré-validé »</strong> veut dire que votre demande est partie. L'auteur du trophée ou un administrateur doit encore regarder la photo.
          </p>
          <p>
            <strong>Refusée ?</strong> Lisez la réponse, puis proposez une autre capture. Vous pouvez recommencer autant de fois qu'il faut.
          </p>
          <Shot src={suivi} alt="Partie « Mes trophées ». 1 : une demande pré-validée. 2 : une demande refusée, avec la réponse." />
        </>,
      )}

      {part(
        "rangs",
        <>
          <p>Le rang dit si le défi est difficile. L'auteur le propose, un administrateur peut le corriger.</p>
          <ul className="help-ranks">
            {(Object.keys(RANKS) as TrophyRank[]).map((r) => (
              <li key={r}>
                <RankTag rank={r} word />
                <span>{RANKS[r].hint}</span>
              </li>
            ))}
          </ul>
          <p>La lettre prend sa couleur quand vous avez le trophée. Dans « Chez les autres », triez les joueurs par rang.</p>
        </>,
      )}

      {part(
        "photo",
        <>
          <p>
            Ouvrez votre trophée. « Régler le cadre » déplace et agrandit la photo. « Changer la photo » en propose une autre : l'ancienne reste affichée jusqu'à la validation.
          </p>
          <Shot src={cadre} alt="Réglage du cadre. 1 : la photo, à faire glisser. 2 : les boutons pour zoomer et déplacer." />
        </>,
      )}

      {part(
        "creer",
        <>
          <p>Dans « Mes créations », le bouton « Proposer un trophée » sert à inventer un défi pour vos amis. Un administrateur le lit, puis le publie.</p>
          <Shot src={proposer} alt="Formulaire de proposition. 1 : le jeu. 2 : le titre et la description. 3 : le rang. 4 : le bouton « Proposer »." />
          <dl className="help-examples">
            <div>
              <dt>Bon défi</dt>
              <dd>« Finir le premier niveau sans perdre de vie, avec le compteur visible. » Une photo suffit pour vérifier.</dd>
            </div>
            <div>
              <dt>Mauvais défi</dt>
              <dd>« Être très fort. » Personne ne peut le vérifier.</dd>
            </div>
          </dl>
          <p>La réponse arrive dans « Mes créations ». Refusé ? Corrigez votre proposition et renvoyez-la.</p>
          <Shot src={propositions} alt="Partie « Mes créations ». 1 : une proposition en attente. 2 : une proposition refusée, avec la réponse et le bouton « Corriger »." />
        </>,
      )}

      {part(
        "valider",
        <>
          <p>Une pastille s'affiche sur l'onglet quand un ami propose une photo pour un de vos trophées. Regardez-la, puis validez ou refusez. En cas de refus, dites pourquoi : il pourra recommencer.</p>
          <Shot src={valider} alt="Demande à valider. 1 : la pastille. 2 : la photo de votre ami, un clic l'agrandit. 3 : les boutons « Valider » et « Refuser »." />
          <p>Votre propre réussite, c'est un administrateur qui la valide : c'est plus juste pour tout le monde.</p>
        </>,
      )}

      {part(
        "questions",
        <dl>
          <dt>Est-ce que ce sont les succès RetroAchievements ?</dt>
          <dd>Non. Ceux-là se débloquent tout seuls dans certains jeux. Les trophées sont vos défis, validés à la main.</dd>
          <dt>Le serveur est éteint la nuit, que devient ma demande ?</dt>
          <dd>Elle reste sur votre ordinateur et part toute seule au retour du serveur. Vos propositions aussi. Valider ou refuser demande une connexion.</dd>
          <dt>Ma capture est toute noire.</dt>
          <dd>Certains jeux bloquent les captures en plein écran. Essayez en mode fenêtré, ou importez une image prise autrement.</dd>
          <dt>J'ai réussi ce défi avant que le trophée existe.</dt>
          <dd>Une ancienne capture convient très bien : importez-la, puis proposez-la.</dd>
        </dl>,
      )}
    </div>
  );
}

/** « Comment ça marche ? », dans une fenêtre : elle s'ouvre par-dessus, rien de ce qui est écrit n'est
 *  perdu. À mettre après les champs : une fenêtre donne le focus à son premier élément. */
export function HelpLink({ at }: { at: HelpSection }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" className="n-link help-link" onClick={() => setOpen(true)}>
        Comment ça marche ?
      </button>
      {open && createPortal(
        <Dialog
          title="Comment ça marche"
          className="trophy-dialog"
          onClose={() => setOpen(false)}
          actions={
            <button className="n-btn" onClick={() => setOpen(false)}>
              Fermer
            </button>
          }
        >
          <TrophyHelp at={at} />
        </Dialog>,
        document.body,
      )}
    </>
  );
}

const INVITED = "farfa.trophiesHelp";

/** Invitation montrée une seule fois, à la première ouverture de l'onglet. */
export function HelpInvite({ onOpen }: { onOpen: () => void }) {
  const [shown, setShown] = useState(() => !localStorage.getItem(INVITED));
  useEffect(() => localStorage.setItem(INVITED, "1"), []);
  if (!shown) return null;
  return (
    <div className="n-notice help-invite">
      <span>Première visite ? Tout est expliqué en images.</span>
      <button
        className="n-btn n-btn--sm"
        onClick={() => {
          setShown(false);
          onOpen();
        }}
      >
        Comment ça marche
      </button>
      <button className="n-btn n-btn--sm" onClick={() => setShown(false)}>
        Fermer
      </button>
    </div>
  );
}
