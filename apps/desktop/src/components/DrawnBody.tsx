import { type ReactNode, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type CommandError_Serialize as CommandError, type DrawingItem } from "../bindings";
import { errorText } from "../errorText";
import { Icon } from "./Icons";

/** How long something takes before it is said that it goes on. */
const SAID_AFTER_MS = 300;

/** Whether what is drawn is on its way, and since long; or why there is none. */
type Drawing = { readonly kind: "making"; readonly long: boolean } | { readonly kind: "drawn" } | { readonly kind: "notPlayed" } | { readonly kind: "failed"; readonly error: CommandError };
const MAKING: Drawing = { kind: "making", long: false };
const DRAWN: Drawing = { kind: "drawn" };

type Result<T> = { readonly status: "ok"; readonly data: T } | { readonly status: "error"; readonly error: CommandError };

/** Asks for what is drawn, and gives it to its element: it never goes through React's state. */
function useDrawing<T>(ask: () => Promise<Result<T>>, put: (made: T) => void, asked: readonly unknown[]) {
  const [drawing, setDrawing] = useState<Drawing>(MAKING);
  useEffect(() => {
    let gone = false;
    const saying = setTimeout(() => setDrawing({ kind: "making", long: true }), SAID_AFTER_MS);
    void ask().then((result) => {
      clearTimeout(saying);
      if (gone) return;
      if (result.status === "ok") put(result.data);
      setDrawing(result.status === "ok" ? { kind: "drawn" } : { kind: "failed", error: result.error });
    });
    return () => {
      gone = true;
      clearTimeout(saying);
    };
  }, asked);
  return [drawing, setDrawing] as const;
}

function Said({ drawing }: { drawing: Drawing }) {
  const { t } = useTranslation("shell");
  if (drawing.kind === "failed") {
    return (
      <p className="answer-problem" role="alert">
        {errorText(t, drawing.error)}
      </p>
    );
  }
  if (drawing.kind === "notPlayed") {
    return (
      <p className="answer-problem" role="alert">
        {t("answer.notPlayed")}
      </p>
    );
  }
  if (drawing.kind === "drawn" || !drawing.long) return null;
  return (
    <p className="answer-empty" role="status">
      {t("answer.drawing")}
    </p>
  );
}

/** Opens a page of HTML, which is hostile, in a window of its own: one that takes for ever to be
 *  drawn holds that window and not this one. Its button, and what to say of it. */
export function useOpenPage(send: number): { readonly button: ReactNode; readonly said: ReactNode } {
  const { t } = useTranslation("shell");
  const [opening, setOpening] = useState<Drawing>(DRAWN);
  const last = useRef(0);
  useEffect(
    () => () => {
      last.current += 1;
      setOpening(DRAWN);
    },
    [send],
  );
  const open = async () => {
    if (opening.kind === "making") return;
    last.current += 1;
    const mine = last.current;
    setOpening(MAKING);
    const saying = setTimeout(() => mine === last.current && setOpening({ kind: "making", long: true }), SAID_AFTER_MS);
    const result = await commands.openPage(send, t("answer.page.title"));
    clearTimeout(saying);
    if (mine === last.current) setOpening(result.status === "ok" ? DRAWN : { kind: "failed", error: result.error });
  };
  return {
    button: (
      <button type="button" className="button" aria-disabled={opening.kind === "making"} onClick={() => void open()}>
        {t("answer.page.open")}
      </button>
    ),
    said: <Said drawing={opening} />,
  };
}

/** An SVG, as the picture that the core makes of it: the SVG itself is never here. */
function Svg({ send }: { send: number }) {
  const { t } = useTranslation("shell");
  const image = useRef<HTMLImageElement>(null);
  const [drawing] = useDrawing(
    () => commands.readSvg(send, window.devicePixelRatio),
    (made) => {
      if (!image.current) return;
      image.current.width = made.width;
      image.current.src = made.address;
    },
    [send],
  );
  return (
    <>
      <Said drawing={drawing} />
      <div className="body-picture" hidden={drawing.kind !== "drawn"}>
        <img ref={image} className="body-paper" alt={t("answer.pictureAlt")} />
      </div>
    </>
  );
}

/** A sound or a video. It plays when the person says so. */
function Media({ send, isVideo }: { send: number; isVideo: boolean }) {
  const { t } = useTranslation("shell");
  const player = useRef<HTMLVideoElement & HTMLAudioElement>(null);
  const [drawing, setDrawing] = useDrawing(
    () => commands.readMedia(send),
    (address) => {
      if (player.current) player.current.src = address;
    },
    [send],
  );
  const Player = isVideo ? "video" : "audio";
  return (
    <>
      <Said drawing={drawing} />
      <div className="body-picture" hidden={drawing.kind !== "drawn"}>
        <Player ref={player} controls preload="metadata" aria-label={t(isVideo ? "answer.videoAlt" : "answer.soundAlt")} onError={() => setDrawing({ kind: "notPlayed" })} />
      </div>
    </>
  );
}

/** The most that a page of a PDF is seen at, in pixels of the page: as in `styles.css`. */
const PDF_W = 900;

/** The pages of a PDF, one at a time: the core draws each one when it is asked for. */
function Pdf({ send }: { send: number }) {
  const { t, i18n } = useTranslation("shell");
  const host = useRef<HTMLDivElement>(null);
  const image = useRef<HTMLImageElement>(null);
  const [page, setPage] = useState(0);
  const [pages, setPages] = useState<number | null>(null);
  const width = () => Math.round(Math.min(host.current?.parentElement?.clientWidth ?? PDF_W, PDF_W) * window.devicePixelRatio);
  const [drawing] = useDrawing(
    () => commands.readPdfPage(send, page, width()),
    (made) => {
      setPages(made.pages);
      if (image.current) image.current.src = made.address;
      host.current?.scrollTo(0, 0);
    },
    [send, page],
  );
  const which = pages === null ? "" : t("answer.pdf.page", { page: (page + 1).toLocaleString(i18n.language), pages: pages.toLocaleString(i18n.language) });
  return (
    <>
      {pages !== null && pages > 1 && (
        <div className="body-pages">
          <button type="button" className="icon-button" aria-label={t("answer.pdf.previous")} title={t("answer.pdf.previous")} disabled={page === 0} onClick={() => setPage(page - 1)}>
            <Icon name="previous" />
          </button>
          <button type="button" className="icon-button" aria-label={t("answer.pdf.next")} title={t("answer.pdf.next")} disabled={page === pages - 1} onClick={() => setPage(page + 1)}>
            <Icon name="next" />
          </button>
          <p className="body-search-outcome" role="status">
            {which}
          </p>
        </div>
      )}
      <Said drawing={drawing} />
      <div ref={host} className="body-pdf" role="region" aria-label={t("answer.pdf.label")} tabIndex={0} hidden={pages === null || drawing.kind === "failed"}>
        <img ref={image} className="body-paper" alt={which} />
      </div>
    </>
  );
}

/** What is drawn in the answer's panel: all but a page (`useOpenPage`). */
export type DrawnHere = Exclude<DrawingItem, "page">;

/** An answer's body as it is drawn. `views` is where another way of seeing it is chosen. */
export function DrawnBody({ send, drawing, views }: { send: number; drawing: DrawnHere; views: ReactNode }) {
  const drawn = () => {
    switch (drawing) {
      case "svg":
        return <Svg key={send} send={send} />;
      case "pdf":
        return <Pdf key={send} send={send} />;
      case "sound":
      case "video":
        return <Media key={send} send={send} isVideo={drawing === "video"} />;
      default: {
        const unknown: never = drawing;
        return unknown;
      }
    }
  };
  return (
    <div className="body-panel">
      <div className="body-bar">{views}</div>
      {drawn()}
    </div>
  );
}
