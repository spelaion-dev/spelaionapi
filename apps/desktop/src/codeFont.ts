// The font that code is written with: the one that the person chooses goes before the app's own
// (`--font-chosen`, `styles.css`), which is what is seen when this computer does not have it.
import { useSyncExternalStore } from "react";

const PROPERTY = "--font-chosen";
let chosen = "";
const listeners = new Set<() => void>();

/** A font's name as a style says it. The core has checked it; here a quote ends nothing either. */
export function quoted(name: string): string {
  return `"${name.replace(/["\\\n\r\f]/g, "")}"`;
}

/** Writes code with the font `name` from now on; with none, with the app's own. */
export function chooseCodeFont(name: string): void {
  if (name === chosen) return;
  chosen = name;
  const { style } = document.documentElement;
  if (name === "") style.removeProperty(PROPERTY);
  else style.setProperty(PROPERTY, quoted(name));
  for (const tell of listeners) tell();
}

function listen(tell: () => void): () => void {
  listeners.add(tell);
  return () => listeners.delete(tell);
}

/** The chosen font, for what measures its letters and has to do it again with another. */
export function useCodeFont(): string {
  return useSyncExternalStore(listen, () => chosen);
}

/** Whether this computer has the font `name`: without it, a text is as wide as what it falls back
 *  to, whatever that is. `width` measures a text with a list of fonts. */
export function hasFont(name: string, width: (fonts: string) => number): boolean {
  return ["monospace", "serif", "sans-serif"].some((other) => width(`${quoted(name)}, ${other}`) !== width(other));
}

/** Measures with this window's fonts. */
export function widthHere(fonts: string): number {
  const context = document.createElement("canvas").getContext("2d");
  if (context === null) return 0;
  context.font = `72px ${fonts}`;
  return context.measureText("mmmMMMwwwlliii0123456789@#").width;
}
