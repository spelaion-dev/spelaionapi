import { useEffect, useState } from "react";

/** How far the pointer moves before a press on a row becomes a drag, in CSS pixels. */
const DRAG_DISTANCE = 4;

type Drag = { readonly id: number; readonly from: number; readonly y: number; readonly moving: boolean; readonly to: number | null };

/** Dragging one of the `count` rows of a table to where the pointer is over it, as a tab is over
 *  its strip. Each row has its place in `data-row-index`. */
export function useRowDrag(count: number, onMove: (id: number, to: number) => void) {
  const [drag, setDrag] = useState<Drag | null>(null);
  useEffect(() => {
    if (!drag) return;
    const onMovePointer = (event: PointerEvent) => {
      const moving = drag.moving || Math.abs(event.clientY - drag.y) > DRAG_DISTANCE;
      let to: number | null = null;
      if (moving) {
        const over = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>("[data-row-index]");
        if (over) {
          const index = Number(over.dataset.rowIndex);
          const box = over.getBoundingClientRect();
          // The blank row stays the last one.
          to = Math.min(event.clientY < box.top + box.height / 2 ? index : index + 1, count);
        }
      }
      if (moving !== drag.moving || to !== drag.to) setDrag({ ...drag, moving, to });
    };
    const onUp = () => {
      if (drag.moving && drag.to !== null) onMove(drag.id, drag.to > drag.from ? drag.to - 1 : drag.to);
      setDrag(null);
    };
    const onCancel = () => setDrag(null);
    window.addEventListener("pointermove", onMovePointer);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onCancel);
    return () => {
      window.removeEventListener("pointermove", onMovePointer);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
    };
  });
  return {
    isDragging: drag?.moving === true,
    start: (id: number, from: number, y: number) => setDrag({ id, from, y, moving: false, to: null }),
    /** Whether what is dragged would land before the row at `index`, or after it when it is the last one. */
    dropAt: (index: number): "before" | "after" | undefined => {
      if (drag?.moving !== true) return undefined;
      if (drag.to === index && index < count) return "before";
      return drag.to === count && index === count - 1 ? "after" : undefined;
    },
  };
}
