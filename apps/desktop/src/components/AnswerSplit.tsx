import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type AnswerPlace, dragged, placeIn, SIZES, stepped, USUAL_SIZE } from "../answerPlace";
import { entryOf } from "../regions";
import { Splitter } from "./Splitter";

/** Where the person wants the answers, and how much of its tab one has in each place, in percent. */
export type AnswerLayout = { readonly place: AnswerPlace } & { readonly [place in AnswerPlace]: number };

/** Which of the two is in sight alone; `null` for both. */
export type Alone = "request" | "answer" | null;

/** The parts of a request and what it got, one below the other or side by side. The request goes
 *  first in both, so the keys go through them in the same order. */
export function AnswerSplit({
  request,
  answer,
  alone,
  layout,
  onSize,
}: {
  request: ReactNode;
  /** `null` before anything was sent. */
  answer: ReactNode | null;
  alone: Alone;
  layout: AnswerLayout;
  /** Keeps what the answer has in `place`. */
  onSize: (place: AnswerPlace, percent: number) => void;
}) {
  const { t } = useTranslation("shell");
  const both = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<AnswerPlace>("below");
  const chosen = layout.place;
  useEffect(() => {
    const element = both.current;
    if (element === null) return;
    // A tab that is not in front has no width: it stays as it was.
    const measure = () => element.clientWidth > 0 && setPlace(placeIn(element.clientWidth, chosen));
    measure();
    const watching = new ResizeObserver(measure);
    watching.observe(element);
    return () => watching.disconnect();
  }, [chosen]);

  /** What was just chosen, until the settings say it. */
  const [mine, setMine] = useState<{ readonly place: AnswerPlace; readonly percent: number } | null>(null);
  const kept = layout[place];
  const size = mine?.place === place ? mine.percent : kept;
  useEffect(() => setMine((now) => (now?.place === place && now.percent === kept ? null : now)), [place, kept]);
  const from = useRef<number | null>(null);
  /** What it has now, drawn or not yet. */
  const last = useRef(size);
  last.current = size;
  const show = (percent: number) => {
    last.current = percent;
    setMine({ place, percent });
  };
  const resize = (percent: number) => {
    show(percent);
    onSize(place, percent);
  };

  // The focus is never left in what is not in sight.
  useEffect(() => {
    const element = both.current;
    const focused = document.activeElement;
    if (alone === null || element === null || element.clientWidth === 0) return;
    if (focused === document.body || (focused !== null && element.contains(focused) && focused.closest("[hidden]") !== null)) entryOf(element)?.focus();
  }, [alone]);

  // What has the focus in an answer goes with it when it is sent again: the next answer takes it.
  // There is none while a send is got ready, so these two hold it until then: never a field of the
  // request, where the next key would write. What goes from an answer that stays is of `keepFocus`.
  const got = useRef<HTMLDivElement>(null);
  const left = got.current?.contains(document.activeElement) === true ? document.activeElement?.closest(".answer") : null;
  useLayoutEffect(() => {
    const element = both.current;
    if (element === null) return;
    const lost = left?.isConnected === false && document.activeElement === document.body;
    if (lost || document.activeElement === element) (element.querySelector<HTMLElement>(".answer") ?? element).focus({ preventScroll: true });
  });

  const shared = answer !== null && alone === null;
  // With only one of them in sight, it has it all.
  const [requestShare, answerShare] = shared ? [100 - size, size] : [];
  const direction = place === "beside" ? "row" : "column";
  return (
    <div ref={both} className="answer-split" data-place={place} tabIndex={-1}>
      <div className="request-parts" hidden={answer !== null && alone === "answer"} style={{ flexGrow: requestShare }}>
        {request}
      </div>
      {shared && (
        <Splitter
          direction={direction}
          label={t("answer.resize")}
          value={{ now: size, ...SIZES }}
          onMove={(moved) => {
            const element = both.current;
            if (element === null) return;
            from.current ??= last.current;
            show(dragged(from.current, moved, place === "beside" ? element.clientWidth : element.clientHeight));
          }}
          onEnd={() => {
            if (from.current !== null && last.current !== from.current) onSize(place, last.current);
            from.current = null;
          }}
          onStep={(step) => resize(stepped(last.current, step))}
          onReset={() => resize(USUAL_SIZE)}
        />
      )}
      {answer !== null && (
        <div ref={got} className="answer-part" hidden={alone === "request"} style={{ flexGrow: answerShare }}>
          {answer}
        </div>
      )}
    </div>
  );
}
