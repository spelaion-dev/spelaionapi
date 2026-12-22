// The build's checks catch what they are for, and let the shell's own code through.
import assert from "node:assert/strict";
import { test } from "node:test";
import postcss from "postcss";
import { directCommands } from "./check-commands.mjs";
import { localeProblems, missingKeys } from "./check-i18n.mjs";
import { writtenTexts } from "./check-ui-text.mjs";
import { codeViolations, cssViolations } from "./check-ui-tokens.mjs";

const en = { shell: { title: "Connections", nested: { hide: "Hide {{what}}" } } };
const es = { shell: { title: "Conexiones", nested: { hide: "Ocultar {{what}}" } } };

test("locales that match have no problems", () => {
  assert.deepEqual(localeProblems({ en, es }), []);
});

test("a key missing in Spanish is a problem", () => {
  const partial = { shell: { nested: { hide: "Ocultar {{what}}" } } };
  assert.deepEqual(localeProblems({ en, es: partial }), ["es: missing shell:title"]);
});

test("a key missing in English is a problem", () => {
  const extra = { shell: { ...es.shell, more: "Más" } };
  assert.deepEqual(localeProblems({ en, es: extra }), ["en: missing shell:more"]);
});

test("a missing namespace, an empty text and different placeholders are problems", () => {
  assert.deepEqual(localeProblems({ en, es: {} }), [
    "es: missing namespace shell",
    "es: missing shell:nested.hide",
    "es: missing shell:title",
  ]);
  assert.deepEqual(localeProblems({ en, es: { shell: { title: " ", nested: { hide: "Ocultar {{que}}" } } } }), [
    "es: placeholders differ from en in shell:nested.hide",
    "es: empty shell:title",
  ]);
});

test("a key the code asks for must exist", () => {
  const code = `const { t } = useTranslation("shell"); t("title"); t("nested.hide"); t("shell:gone"); t("absent");`;
  assert.deepEqual(missingKeys(code, en), ["shell:gone", "absent"]);
});

test("a function given t asks for keys of the namespace its type names, and a group exists", () => {
  const code = `type Say = TFunction<"shell">; const say = (t: Say) => t("title") + t("nested", { returnObjects: true }) + t("absent");`;
  assert.deepEqual(missingKeys(code, en), ["absent"]);
});

test("texts written in a component are found", () => {
  const code = `
    export const A = () => (
      <div title="Close tab" aria-label={"Sessions"}>
        Hello
        {"Written"}
        {t("key")}
        <span title={t("x")} className="not-text">:</span>
      </div>
    );`;
  assert.deepEqual(writtenTexts("A.tsx", code).map((f) => f.text), [
    'title="Close tab"',
    'aria-label="Sessions"',
    "Hello",
    "Written",
  ]);
});

test("translated texts pass", () => {
  const code = `export const A = () => <p className="empty-title" aria-hidden="true">{t("a")} {count}</p>;`;
  assert.deepEqual(writtenTexts("A.tsx", code), []);
});

const blocks = `:root { --bg: #fff; --space: 4px; --shadow: 0 1px 2px rgba(0,0,0,.2); }
:root[data-theme="dark"] { --bg: #000; }
[hidden] { display: none !important; }`;

test("tokens inside their blocks pass, and so does a rule that only uses them", () => {
  const css = postcss.parse(`${blocks}
    .a { color: var(--bg); padding: var(--space) 0; width: 100%; border: 0; border-radius: initial; font-weight: 600; }`);
  assert.deepEqual(cssViolations(css), []);
});

test("literal colors, sizes, radii, shadows, z-indexes and durations are found", () => {
  const css = postcss.parse(`${blocks}
    .a { color: #333; }
    .b { background: white; }
    .c { padding: 4px; }
    .d { font-size: 1.2em; }
    .e { border-radius: 3px; }
    .f { box-shadow: 0 0 2px var(--bg); }
    .g { z-index: 3; }
    .h { transition: color 120ms; }
    .i { font-weight: bold; }
    .j { line-height: 1.5; }
    .k { display: block !important; }`);
  assert.deepEqual(cssViolations(css).map((v) => v.text.replace(/.*\((.*)\)$/, "$1")), [
    "color", "color", "size", "size", "radius", "shadow", "z-index", "duration", "font weight", "size", "!important",
  ]);
});

test("a token block that is missing is an error", () => {
  assert.throws(() => cssViolations(postcss.parse(":root { --a: 1px; }")), /Missing token block/);
});

test("colors, lengths and literal styles in code are found", () => {
  const code = `
    const c = "#ff0000";
    const s = "12px";
    export const A = () => (
      <>
        <Icon size={20} />
        <div style={{ padding: 4, width: "var(--sidebar-w)", color: "red" }} />
      </>
    );`;
  assert.deepEqual(codeViolations("A.tsx", code).map((v) => v.text), [
    '"#ff0000" (color)',
    '"12px" (size)',
    "size={20} (size)",
    "4 (style)",
    '"red" (style)',
  ]);
});

test("a command declared with Tauri's or specta's attribute is found, #[command] and comments pass", () => {
  const code = [
    "#[command]",
    "async fn fine() -> CmdResult<()> { Ok(()) }",
    "/// Not `#[tauri::command]`: it would not answer when it panics.",
    "#[tauri::command]",
    "fn direct() {}",
    "#[ ::tauri::command(rename_all = \"snake_case\")]",
    "#[specta::specta]",
  ].join("\n");
  assert.deepEqual(directCommands(code).map((f) => f.line), [4, 6, 7]);
});
