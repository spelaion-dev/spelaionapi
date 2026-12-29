import { useTranslation } from "react-i18next";
import type { BodyViewItem, SizeItem, StreamItem_Serialize as StreamItem } from "../bindings";
import { BodyRows, sizeInBytes } from "./BodyView";
import { Segmented } from "./Segmented";

/** How the body of a stream is shown. */
export type EventsShown = Extract<BodyViewItem, "events" | "joined" | "raw" | "bytes">;

const sizeIn = ({ events, joined, raw }: StreamItem, shown: EventsShown): SizeItem | null => {
  switch (shown) {
    case "events":
      return events;
    case "joined":
      return joined;
    case "raw":
      return raw;
    case "bytes":
      return sizeInBytes(raw.length);
    default: {
      const unknown: never = shown;
      return unknown;
    }
  }
};

/** An answer that is a stream, while it comes and once it has: its events, the text that a
 *  language model says in them, or the body as it came. */
export function EventsView({
  send,
  stream,
  coming,
  wanted,
  fontSize,
  onShown,
}: {
  send: number;
  stream: StreamItem;
  coming: boolean;
  /** How the tab shows streams. One without that text shows its events. */
  wanted: EventsShown;
  fontSize: number;
  onShown: (shown: EventsShown) => void;
}) {
  const { t } = useTranslation("shell");
  const shown = wanted === "joined" && stream.joined === null ? "events" : wanted;
  const size = sizeIn(stream, shown);
  const options: (readonly [EventsShown, string])[] = [["events", t("answer.events")]];
  if (stream.joined !== null) options.push(["joined", t("answer.joined")]);
  options.push(["raw", t("answer.raw")], ["bytes", t("answer.bytes")]);
  const views = <Segmented label={t("answer.views")} value={shown} options={options} onChange={onShown} />;
  return (
    <BodyRows send={send} view={shown} size={size?.rows === 0 ? null : size} hasPlaces={false} coming={coming} fontSize={fontSize} views={views} path={null}>
      {size?.rows === 0 && <p className="answer-empty">{t(coming ? "answer.noEventsYet" : "answer.noEvents")}</p>}
    </BodyRows>
  );
}
