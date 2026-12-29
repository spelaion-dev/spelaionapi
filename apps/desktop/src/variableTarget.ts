// What the menu, the card of a variable and the commands need of a field where variables are
// written, whether it is one line (`VariableField`) or the editor (`CodeEditor`).

/** Where something is on the screen. */
export type Spot = Pick<DOMRect, "left" | "top" | "bottom">;

/** A text that is selected, to make a variable of it. */
export type Selected = {
  readonly text: string;
  /** What the field is, for the name of the variable. */
  readonly called: string;
  /** Whether the field is one that hides what is typed. */
  readonly isSecret: boolean;
  /** Whether its field is still there and says the same, to write over it. */
  readonly isThere: () => boolean;
  /** Writes `text` over it, as if it was typed: it can be undone. */
  readonly replace: (text: string) => void;
};

export type FieldTarget = {
  /** What has the focus in it. */
  readonly element: HTMLElement;
  /** What is selected; `null` with nothing. */
  readonly selected: () => Selected | null;
  /** The variable at a point of the window, or without one, where the cursor is. */
  readonly variable: (point?: { readonly x: number; readonly y: number }) => { readonly name: string; readonly spot: Spot } | null;
  /** Writes `text` where the cursor is, over what is selected. */
  readonly insert: (text: string) => void;
};

/** Whether the person can see a field: its tab is in front, and so is its part of the request. */
export function isShown({ element }: FieldTarget): boolean {
  return element.isConnected && element.getClientRects().length > 0;
}

/** Whether a text can be the value of a variable: a value is not read again, so one that has a
 *  variable inside would be sent with its braces. */
export function canBeValue(text: string): boolean {
  return text !== "" && !text.includes("{{");
}
