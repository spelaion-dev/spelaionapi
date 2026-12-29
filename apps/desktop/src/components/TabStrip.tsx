import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type Draft, isChanged, placeFor, type Tabs } from "../drafts";
import { tabName } from "../tabNames";
import { Icon } from "./Icons";
import { Menu, type MenuItem } from "./Menu";

/** How far the pointer moves before a press on a tab becomes a drag, in CSS pixels. */
const DRAG_DISTANCE = 4;

type Drag = { readonly id: number; readonly x: number; readonly moving: boolean; readonly to: number | null };

/** The strip of tabs, one per open request. A middle click closes a tab; dragging one reorders
 *  it; its menu (right click, the menu key or Shift+F10) has what is done with it. The ones that
 *  are pinned go first, with a pin instead of the close button: a middle click or closing the
 *  others leaves them. The arrows move between tabs; with Shift they move the tab. It draws no tablist while there is no tab:
 *  an empty one is a list of nothing to assistive technology. */
export function TabStrip({
  tabs,
  onActivate,
  onClose,
  onMove,
  onCopyCurl,
  onCopyCode,
  onShowSent,
  onDuplicate,
  onPin,
  onReopen,
}: {
  tabs: Tabs;
  onActivate: (id: number) => void;
  onClose: (ids: readonly number[]) => void;
  onMove: (id: number, to: number) => void;
  onCopyCurl: (id: number) => void;
  onCopyCode: (id: number) => void;
  /** Shows in the history what its saved request sent. */
  onShowSent: (id: number) => void;
  onDuplicate: (id: number) => void;
  /** Pins it, or not any more. */
  onPin: (id: number) => void;
  /** Opens again the last one closed; `null` when there is none. */
  onReopen: (() => void) | null;
}) {
  const { t } = useTranslation("shell");
  const [menu, setMenu] = useState<{ readonly tab: Draft; readonly x: number; readonly y: number } | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);

  // With more tabs than fit, the one in front is always in sight.
  const front = useRef<HTMLDivElement>(null);
  const order = tabs.tabs.findIndex((tab) => tab.id === tabs.active);
  useEffect(() => {
    // Braces: newer browsers return a promise here, which React would take for a cleanup.
    front.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [tabs.active, order]);

  // Dragging a tab moves it to where the pointer is over the strip.
  useEffect(() => {
    if (!drag) return;
    const onMovePointer = (event: PointerEvent) => {
      const moving = drag.moving || Math.abs(event.clientX - drag.x) > DRAG_DISTANCE;
      let to: number | null = null;
      if (moving) {
        const over = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>("[data-tab-index]");
        if (over) {
          const index = Number(over.dataset.tabIndex);
          const box = over.getBoundingClientRect();
          to = event.clientX < box.left + box.width / 2 ? index : index + 1;
          // Shown where it can go: with those that are pinned, or after them.
          const from = tabs.tabs.findIndex((tab) => tab.id === drag.id);
          const place = placeFor(tabs, drag.id, to > from ? to - 1 : to);
          to = place >= from ? place + 1 : place;
        }
      }
      if (moving !== drag.moving || to !== drag.to) setDrag({ ...drag, moving, to });
    };
    const onUp = () => {
      if (drag.moving && drag.to !== null) {
        const from = tabs.tabs.findIndex((tab) => tab.id === drag.id);
        onMove(drag.id, drag.to > from ? drag.to - 1 : drag.to);
      }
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

  if (tabs.tabs.length === 0) return <div className="tab-strip tab-strip-empty" />;

  const nameOf = (tab: Draft) => tabName(t, tab);
  const menuItems = (tab: Draft): MenuItem[] => {
    const others = tabs.tabs.filter((other) => other.id !== tab.id && !other.pinned).map((other) => other.id);
    return [
      { id: "copyCurl", label: t("tabs.copyCurl"), onSelect: () => onCopyCurl(tab.id) },
      { id: "copyCode", label: t("tabs.copyCode"), onSelect: () => onCopyCode(tab.id) },
      { id: "sent", label: t("tabs.sent"), disabled: tab.place.kind !== "saved", onSelect: () => onShowSent(tab.id) },
      { id: "duplicate", label: t("tabs.duplicate"), onSelect: () => onDuplicate(tab.id) },
      { id: "pin", label: t(tab.pinned ? "tabs.unpin" : "tabs.pin"), onSelect: () => onPin(tab.id) },
      { id: "closeOthers", separatorBefore: true, label: t("tabs.closeOthers"), disabled: others.length === 0, onSelect: () => onClose(others) },
      { id: "close", label: t("tabs.closeTab"), onSelect: () => onClose([tab.id]) },
      { id: "reopen", label: t("tabs.reopen"), disabled: onReopen === null, onSelect: () => onReopen?.() },
    ];
  };
  const focusTab = (id: number) => requestAnimationFrame(() => document.getElementById(`tab-${id}`)?.focus());
  const goTo = (tab: Draft | undefined) => {
    if (!tab) return;
    onActivate(tab.id);
    focusTab(tab.id);
  };

  const onKey = (event: KeyboardEvent, tab: Draft, index: number) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const count = tabs.tabs.length;
    switch (event.key) {
      case "ArrowLeft":
      case "ArrowRight": {
        event.preventDefault();
        const step = event.key === "ArrowRight" ? 1 : -1;
        if (event.shiftKey) {
          onMove(tab.id, index + step);
          focusTab(tab.id);
        } else {
          goTo(tabs.tabs[(index + step + count) % count]);
        }
        return;
      }
      case "Home":
        event.preventDefault();
        goTo(tabs.tabs[0]);
        return;
      case "End":
        event.preventDefault();
        goTo(tabs.tabs[count - 1]);
        return;
      case "ContextMenu":
      case "F10": {
        if (event.key === "F10" && !event.shiftKey) return;
        event.preventDefault();
        const box = event.currentTarget.getBoundingClientRect();
        setMenu({ tab, x: box.left, y: box.bottom });
        return;
      }
    }
  };

  return (
    <div className="tab-strip" role="tablist" aria-label={t("tabs.label")} data-dragging={drag?.moving || undefined}>
      {tabs.tabs.map((tab, index) => {
        const active = tab.id === tabs.active;
        const name = nameOf(tab);
        const close = t("tabs.close", { name });
        const unpin = t("tabs.unpinOf", { name });
        const dropBefore = drag?.moving && drag.to === index;
        const dropAfter = drag?.moving && drag.to === index + 1 && index === tabs.tabs.length - 1;
        return (
          <div
            key={tab.id}
            ref={active ? front : undefined}
            className="tab"
            data-active={active}
            data-tab-index={index}
            data-drop={dropBefore ? "before" : dropAfter ? "after" : undefined}
            onContextMenu={(event) => {
              event.preventDefault();
              setMenu({ tab, x: event.clientX, y: event.clientY });
            }}
          >
            <button
              type="button"
              role="tab"
              id={`tab-${tab.id}`}
              className="tab-label"
              aria-selected={active}
              aria-controls={`tab-panel-${tab.id}`}
              tabIndex={active ? 0 : -1}
              title={name}
              onClick={() => onActivate(tab.id)}
              onKeyDown={(event) => onKey(event, tab, index)}
              onPointerDown={(event) => {
                if (event.button === 0) setDrag({ id: tab.id, x: event.clientX, moving: false, to: null });
              }}
              onAuxClick={(event) => {
                if (event.button === 1 && !tab.pinned) onClose([tab.id]);
              }}
            >
              <Icon name="request" />
              <span className="tab-name">{name}</span>
              {tab.place.kind === "saved" && isChanged(tab) && <span className="tab-changed" role="img" aria-label={t("tabs.changed")} title={t("tabs.changed")} />}
            </button>
            {tab.pinned ? (
              <button type="button" className="icon-button tab-pin" aria-label={unpin} title={unpin} onClick={() => onPin(tab.id)}>
                <Icon name="pin" />
              </button>
            ) : (
              <button type="button" className="icon-button tab-close" aria-label={close} title={close} onClick={() => onClose([tab.id])}>
                <Icon name="close" />
              </button>
            )}
          </div>
        );
      })}
      {menu && <Menu x={menu.x} y={menu.y} label={t("tabs.actions", { name: nameOf(menu.tab) })} items={menuItems(menu.tab)} onClose={() => setMenu(null)} />}
    </div>
  );
}
