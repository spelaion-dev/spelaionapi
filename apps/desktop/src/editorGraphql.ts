// How a GraphQL document is written, for the editor: what each word is, and how it is indented.
// Whether it is right is not said here.

import { StreamLanguage, type StreamParser } from "@codemirror/language";

type State = {
  /** How many brackets are open. */
  depth: number;
  /** In a text between `"""`, which can have several lines. */
  inText: boolean;
  /** After `...`, where `on` is no name. */
  afterDots: boolean;
};

const STARTS = new Set(["query", "mutation", "subscription", "fragment"]);

export const graphqlParser: StreamParser<State> = {
  name: "graphql",
  startState: () => ({ depth: 0, inText: false, afterDots: false }),
  token(stream, state) {
    if (state.inText) {
      while (!stream.eol()) {
        if (stream.match('\\"""')) continue;
        if (stream.match('"""')) {
          state.inText = false;
          break;
        }
        stream.next();
      }
      return "string";
    }
    if (stream.eatSpace()) return null;
    if (stream.match("...")) {
      state.afterDots = true;
      return null;
    }
    const { afterDots } = state;
    state.afterDots = false;
    if (stream.match('"""')) {
      state.inText = true;
      return "string";
    }
    if (stream.match(/^"(?:[^"\\]|\\.)*"?/)) return "string";
    if (stream.match(/^[$@]\w*/)) return "attributeName";
    if (stream.match(/^-?\d[\w.+-]*/)) return "number";
    if (stream.match(/^#.*/)) return "comment";
    if (stream.match(/^[A-Za-z_]\w*/)) {
      const word = stream.current();
      if (word === "on" && (afterDots || state.depth === 0)) return "tagName";
      if (state.depth === 0 && STARTS.has(word)) return "tagName";
      if (stream.match(/^\s*:/, false)) return "propertyName";
      if (word === "true" || word === "false") return "bool";
      return word === "null" ? "null" : null;
    }
    const sign = stream.next();
    if (sign === "{" || sign === "(" || sign === "[") state.depth += 1;
    if (sign === "}" || sign === ")" || sign === "]") state.depth = Math.max(0, state.depth - 1);
    return null;
  },
  indent({ depth, inText }, after, { unit }) {
    if (inText) return null;
    return unit * Math.max(0, /^\s*[})\]]/.test(after) ? depth - 1 : depth);
  },
  languageData: {
    commentTokens: { line: "#" },
    closeBrackets: { brackets: ["(", "[", "{", '"', '"""'] },
    indentOnInput: /^\s*[})\]]$/,
  },
};

export const graphql = StreamLanguage.define(graphqlParser);
