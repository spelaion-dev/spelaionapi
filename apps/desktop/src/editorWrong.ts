// Where the JSON of a body is wrong, marked in the code editor, and where the cursor goes when a
// body is laid out. The core says both the place and the new text.
import { type Extension, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";

/** Marks the place where it is wrong; `null` when it is right. */
export const wrongAt = StateEffect.define<number | null>();

const MARK = Decoration.mark({ class: "code-wrong" });

/** The mark, and the same for who hears the page: `described` is what says it. */
export function wrongPlace(described: string): Extension {
  const field = StateField.define<DecorationSet>({
    create: () => Decoration.none,
    update: (marks, transaction) => {
      let now = marks.map(transaction.changes);
      for (const effect of transaction.effects) {
        if (!effect.is(wrongAt)) continue;
        const { doc } = transaction.state;
        now = Decoration.none;
        if (effect.value === null || doc.length === 0) continue;
        // One letter has to be there to be marked: the last one of the line at its end.
        const at = Math.min(effect.value, doc.length);
        const line = doc.lineAt(at);
        const from = at < line.to || line.from === line.to ? at : line.to - 1;
        if (from < line.to) now = Decoration.set([MARK.range(from, endOf(line.text, from - line.from) + line.from)]);
      }
      return now;
    },
    provide: (field) => [
      EditorView.decorations.from(field),
      EditorView.contentAttributes.from(field, (marks): Record<string, string> => (marks.size === 0 ? {} : { "aria-invalid": "true", "aria-describedby": described })),
    ],
  });
  return field;
}

/** The end of the word or the quoted text that starts at `from`, or of the letter that is there. */
function endOf(line: string, from: number): number {
  const word = /^(?:"[^"]*"?|[\w.+-]+)/.exec(line.slice(from, from + 64))?.[0].length;
  return from + (word ?? String.fromCodePoint(line.codePointAt(from) ?? 0).length);
}

/** The place in `made`, `text` laid out, that is at the same thing as `at` in `text`: only the
 *  space between things is another. */
export function sameAt(text: string, at: number, made: string): number {
  let things = 0;
  for (let n = 0; n < at; n += 1) if (!isSpace(text.charCodeAt(n))) things += 1;
  let place = 0;
  for (; things > 0 && place < made.length; place += 1) if (!isSpace(made.charCodeAt(place))) things -= 1;
  return place;
}

const isSpace = (code: number) => code === 32 || (code >= 9 && code <= 13);
