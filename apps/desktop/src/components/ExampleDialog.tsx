import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { sizeText } from "../amounts";
import { type CommandError_Serialize as CommandError, commands, type ProposedItem_Serialize as ProposedItem } from "../bindings";
import { errorText } from "../errorText";
import { alsoWith, type Choice, headersWith, NO_CHOICE, shownWith, whyNotSaved } from "../exampleChoice";
import { BodyRows } from "./BodyView";
import { FormDialog } from "./RequestDialogs";

/** Keeps an answer as an example of its request. What would be written is shown first, as it would
 *  be: the core has taken out what may be secret, and writes that and nothing else. */
export function ExampleDialog({ send, fontSize, onSave, onCancel }: { send: number; fontSize: number; onSave: (proposed: number, name: string) => Promise<string | null>; onCancel: () => void }) {
  const { t, i18n } = useTranslation("shell");
  const id = useId();
  /** `null`: the one that the core proposes, which has nothing of what the server says. */
  const [written, setName] = useState<string | null>(null);
  const field = useRef<HTMLInputElement>(null);
  const [choice, setChoice] = useState<Choice>(NO_CHOICE);
  const [proposed, setProposed] = useState<ProposedItem | null>(null);
  const [problem, setProblem] = useState<CommandError | null>(null);
  /** Whether what is shown is what was chosen last: another one would not be what is saved. */
  const [isLast, setIsLast] = useState(false);
  const [text, setText] = useState("");
  const kept = useRef<number | null>(null);

  useEffect(() => {
    let gone = false;
    setIsLast(false);
    void commands.proposeExample(send, { headers: choice.headers === null ? null : [...choice.headers], shown: [...choice.shown], also: [...choice.also] }).then((result) => {
      if (gone) {
        if (result.status === "ok") void commands.forgetSend(result.data.send);
        return;
      }
      if (result.status === "error") return setProblem(result.error);
      const before = kept.current;
      kept.current = result.data.send;
      setProposed(result.data);
      setProblem(null);
      setIsLast(true);
      if (before !== null) void commands.forgetSend(before);
    });
    return () => {
      gone = true;
    };
  }, [send, choice]);
  useEffect(
    () => () => {
      if (kept.current !== null) void commands.forgetSend(kept.current);
      kept.current = null;
    },
    [],
  );

  const suggested = proposed?.name ?? "";
  const name = written ?? suggested;
  // It comes when the field has the focus already: what is written then takes its place.
  useEffect(() => {
    if (suggested !== "" && document.activeElement === field.current) field.current?.select();
  }, [suggested]);

  const hide = () => {
    setChoice((now) => alsoWith(now, text));
    setText("");
  };
  const whyNot = whyNotSaved({ isLast: proposed !== null && isLast && problem === null, name, text });
  const offered = proposed?.headers.flatMap((header, at) => (header.canGo ? [{ ...header, at }] : [])) ?? [];
  const never = [...new Set(proposed?.headers.flatMap((header) => (header.canGo ? [] : [header.name])))];

  return (
    <FormDialog
      title={t("examples.save.title")}
      description={t("examples.save.help")}
      size="lg"
      confirm={t("examples.save.confirm")}
      ready={whyNot === null}
      onConfirm={async () => (proposed === null ? null : onSave(proposed.send, name))}
      onCancel={onCancel}
    >
      {problem !== null && (
        <p className="field-error" role="alert">
          {errorText(t, problem)}
        </p>
      )}
      {proposed?.guarded != null && <p className="dialog-warning">{t("examples.save.guarded", { name: proposed.guarded })}</p>}
      <div className="field">
        <label htmlFor={`${id}-name`}>{t("dialog.name")}</label>
        <input
          ref={field}
          id={`${id}-name`}
          type="text"
          className="input"
          data-autofocus
          spellCheck={false}
          autoComplete="off"
          value={name}
          onChange={(event) => setName(event.target.value)}
        />
      </div>
      {proposed !== null && (
        <>
          {proposed.headers.length > 0 && (
            <div className="field" role="group" aria-labelledby={`${id}-headers`}>
              <span id={`${id}-headers`} className="field-label">
                {t("answer.headers")}
              </span>
              {offered.map(({ at, name, value, goes }) => (
                <label key={at} className="check-field">
                  <input type="checkbox" className="checkbox" checked={goes} onChange={(event) => setChoice((now) => headersWith(now, proposed.headers, at, event.target.checked))} />
                  <span className="example-header">
                    {name}: {value}
                  </span>
                </label>
              ))}
              {never.length > 0 && <p className="field-help">{t("examples.save.never", { names: never.join(", ") })}</p>}
            </div>
          )}
          {(proposed.hidden.length > 0 || choice.also.length > 0) && (
            <table className="rows rows-framed">
              <caption className="rows-caption">{t("examples.save.hidden")}</caption>
              <thead>
                <tr>
                  <th scope="col">{t("rows.name")}</th>
                  <th scope="col">{t("examples.save.where")}</th>
                  <th scope="col" className="rows-type">
                    <span className="visually-hidden">{t("examples.show")}</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {proposed.hidden.map((place) => {
                  const called = place.name === "" ? t("examples.save.unnamed") : place.name;
                  const act = place.isShown ? "hide" : "show";
                  return (
                    <tr key={place.number}>
                      <th scope="row" className="rows-fixed">
                        {called}
                      </th>
                      <td className="rows-fixed">{t("examples.save.line", { line: place.line })}</td>
                      <td className="rows-fixed">
                        {place.why === "ofTheSend" ? (
                          <p className="field-help">{t("examples.save.ofTheSend")}</p>
                        ) : (
                          <button type="button" className="button" aria-label={t(`examples.save.${act}Of`, { name: called, line: place.line })} onClick={() => setChoice((now) => shownWith(now, place.number, !place.isShown))}>
                            {t(`examples.save.${act}`)}
                          </button>
                        )}
                      </td>
                    </tr>
                  );
                })}
                {choice.also.map((hidden) => {
                  // Until the core has looked for it, nobody knows.
                  const places = proposed.also.find((one) => one.text === hidden)?.places;
                  return (
                    <tr key={`also-${hidden}`}>
                      <th scope="row" className="rows-fixed">
                        {hidden}
                      </th>
                      <td className="rows-fixed">{places !== undefined && t(places === 0 ? "examples.save.nowhere" : "examples.save.places", { count: places })}</td>
                      <td className="rows-fixed">
                        <button type="button" className="button" aria-label={t("examples.save.showText", { text: hidden })} onClick={() => setChoice((now) => ({ ...now, also: now.also.filter((one) => one !== hidden) }))}>
                          {t("examples.save.show")}
                        </button>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          )}
          <div className="field">
            <label htmlFor={`${id}-also`}>{t("examples.save.also")}</label>
            <div className="file-field">
              <input
                id={`${id}-also`}
                type="text"
                className="input file-field-name"
                spellCheck={false}
                autoComplete="off"
                aria-describedby={whyNot !== "text" ? undefined : `${id}-not-hidden`}
                value={text}
                onChange={(event) => setText(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key !== "Enter" || event.nativeEvent.isComposing || event.ctrlKey || event.metaKey || event.altKey) return;
                  // It hides the text, and saves nothing.
                  event.preventDefault();
                  hide();
                }}
              />
              <button type="button" className="button" aria-disabled={text === ""} onClick={hide}>
                {t("examples.save.hide")}
              </button>
            </div>
            {whyNot === "text" && (
              <p id={`${id}-not-hidden`} className="field-help">
                {t("examples.save.notHidden")}
              </p>
            )}
          </div>
          {proposed.body !== null && (
            <div className="field">
              <span className="field-label">{t("answer.bodySection")}</span>
              <div className="example-body">
                <BodyRows key={proposed.send} send={proposed.send} view="raw" size={proposed.body} hasPlaces={false} fontSize={fontSize} views={null} path={null}>
                  {null}
                </BodyRows>
              </div>
            </div>
          )}
          <p className="field-help">{t("examples.save.size", { size: sizeText(proposed.bytes, i18n.language) })}</p>
        </>
      )}
    </FormDialog>
  );
}
