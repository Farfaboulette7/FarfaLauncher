// Rangée d'onglets que la manette change : LB/RB (onglets de l'écran) ou LT/RT (sous-onglets, filtres).
// Les deux boutons s'affichent de part et d'autre dès qu'une manette pilote le launcher, comme sur NieRDeck.
import { ComponentProps, useSyncExternalStore } from "react";
import { onPadDriver, padDriver, TabRow } from "../gamepad";
import { padLabel } from "../padLayouts";

export function PadGlyph({ button }: { button: string }) {
  const layout = useSyncExternalStore(onPadDriver, padDriver);
  return (
    layout && (
      <span className="pad-glyph" aria-hidden="true">
        {padLabel(layout, button)}
      </span>
    )
  );
}

export function PadTabs({ row, children, ...rest }: ComponentProps<"nav"> & { row: TabRow }) {
  return (
    <nav role="tablist" data-pad-tabs={row} {...rest}>
      <PadGlyph button={row === "main" ? "lb" : "lt"} />
      {children}
      <PadGlyph button={row === "main" ? "rb" : "rt"} />
    </nav>
  );
}
