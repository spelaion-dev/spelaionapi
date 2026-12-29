import type { KeyboardEvent, PointerEvent as ReactPointerEvent } from "react";

/** The line between two parts laid side by side (`row`) or one above the other (`column`): dragged,
 *  or moved with the arrows along its axis, it changes how much each one has, and a double click
 *  puts it back. After SpelaionSSH's (`a854f14`). */
export function Splitter({
  direction,
  label,
  value,
  onMove,
  onEnd,
  onStep,
  onReset,
}: {
  direction: "row" | "column";
  label: string;
  value: { readonly now: number; readonly min: number; readonly max: number };
  /** How many pixels it has moved since it was pressed. */
  onMove: (moved: number) => void;
  onEnd: () => void;
  /** An arrow key: `-1` left or up, `1` right or down. */
  onStep: (step: -1 | 1) => void;
  onReset: () => void;
}) {
  const down = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    const { currentTarget: line, pointerId } = event;
    const at = (moving: { clientX: number; clientY: number }) => (direction === "row" ? moving.clientX : moving.clientY);
    const start = at(event);
    line.setPointerCapture(pointerId);
    const move = (moving: PointerEvent) => onMove(at(moving) - start);
    const up = () => {
      line.removeEventListener("pointermove", move);
      line.removeEventListener("lostpointercapture", up);
      onEnd();
    };
    line.addEventListener("pointermove", move);
    line.addEventListener("lostpointercapture", up);
  };
  const key = (event: KeyboardEvent) => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const [back, forward] = direction === "row" ? ["ArrowLeft", "ArrowRight"] : ["ArrowUp", "ArrowDown"];
    if (event.key !== back && event.key !== forward) return;
    event.preventDefault();
    onStep(event.key === back ? -1 : 1);
  };
  return (
    <div
      className={`splitter splitter-${direction}`}
      role="separator"
      aria-orientation={direction === "row" ? "vertical" : "horizontal"}
      aria-label={label}
      aria-valuenow={value.now}
      aria-valuemin={value.min}
      aria-valuemax={value.max}
      tabIndex={0}
      onPointerDown={down}
      onKeyDown={key}
      onDoubleClick={onReset}
    />
  );
}
