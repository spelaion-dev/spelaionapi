import { Fragment, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Icon } from "./Icons";

/** One item of a menu; destructive ones come last and read in red. An item either does
 *  something, or holds a submenu that opens beside it. */
export type MenuItem = {
  readonly id: string;
  readonly label: string;
  readonly danger?: boolean;
  readonly disabled?: boolean;
  /** A second line, quieter: why it is disabled, for one. */
  readonly detail?: string;
  /** One of a few that exclude each other, and whether it is the one. */
  readonly checked?: boolean;
  /** A line above it, keeping it apart from the items before. */
  readonly separatorBefore?: boolean;
} & ({ readonly onSelect: () => void; readonly items?: undefined } | { readonly items: readonly MenuItem[]; readonly onSelect?: undefined });

/** The menu's own items that can be chosen, not its submenu's. */
const OWN_ENABLED = ':scope > :is([role="menuitem"], [role="menuitemradio"]):not([aria-disabled="true"])';

/** A context menu at a point of the window (docs/ui-guidelines.md, "Menus"), kept inside it.
 *  The arrows move between items, Enter or a click chooses one, and Escape, a click outside or
 *  the focus leaving closes it, giving the focus back to where it was. A submenu opens beside
 *  its item on a click, → or the pointer resting on it; ← or Escape closes it alone, and
 *  choosing in it closes every menu (`onDone`, which only a submenu is given). */
export function Menu({
  x,
  y,
  label,
  items,
  onClose,
  onDone,
}: {
  x: number;
  y: number;
  label: string;
  items: readonly MenuItem[];
  onClose: () => void;
  onDone?: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const returnTo = useRef<Element | null>(null);
  const [sub, setSub] = useState<{ readonly id: string; readonly x: number; readonly y: number } | null>(null);
  const done = onDone ?? onClose;
  const openSub = (id: string, button: HTMLElement) => {
    const box = button.getBoundingClientRect();
    setSub({ id, x: box.right, y: box.top });
  };

  // Placed where it was asked for, moved back inside the window when it would leave it: also when
  // it gets longer while it is open.
  useLayoutEffect(() => {
    const menu = ref.current;
    if (!menu) return;
    const { width, height } = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(0, Math.min(x, window.innerWidth - width))}px`;
    menu.style.top = `${Math.max(0, Math.min(y, window.innerHeight - height))}px`;
  }, [x, y, items]);

  // Once, while it is open: a parent drawn again (a submenu's) does not move the focus back.
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    returnTo.current = document.activeElement;
    ref.current?.querySelector<HTMLElement>(OWN_ENABLED)?.focus();
    const close = () => closeRef.current();
    const outside = (event: PointerEvent) => {
      if (!ref.current?.contains(event.target as Node)) close();
    };
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("blur", close);
      if (returnTo.current instanceof HTMLElement && returnTo.current.isConnected) returnTo.current.focus();
    };
  }, []);

  const move = (step: number) => {
    setSub(null);
    const enabled = [...(ref.current?.querySelectorAll<HTMLElement>(OWN_ENABLED) ?? [])];
    if (enabled.length === 0) return;
    const at = enabled.indexOf(document.activeElement as HTMLElement);
    enabled[(at + step + enabled.length) % enabled.length]?.focus();
  };

  return (
    <div
      ref={ref}
      className="menu"
      role="menu"
      aria-label={label}
      onKeyDown={(event) => {
        // A submenu's keys are its own.
        if ((event.target as Element).closest('[role="menu"]') !== event.currentTarget) return;
        if (event.key === "Tab") {
          event.preventDefault();
          done();
        } else if (event.key === "Escape" || (event.key === "ArrowLeft" && onDone !== undefined)) {
          event.preventDefault();
          onClose();
        } else if (event.key === "ArrowRight" && event.target instanceof HTMLElement && event.target.dataset.submenu !== undefined) {
          event.preventDefault();
          openSub(event.target.dataset.submenu, event.target);
        } else if (event.key === "ArrowDown") {
          event.preventDefault();
          move(1);
        } else if (event.key === "ArrowUp") {
          event.preventDefault();
          move(-1);
        }
      }}
      onContextMenu={(event) => event.preventDefault()}
    >
      {items.map((item) => (
        <Fragment key={item.id}>
          {item.separatorBefore && <div role="separator" className="menu-separator" />}
          <button
            type="button"
            role={item.checked === undefined ? "menuitem" : "menuitemradio"}
            aria-checked={item.checked}
            className={[item.danger ? "menu-item menu-item-danger" : "menu-item", item.detail === undefined ? "" : "menu-item-detailed"].join(" ").trim()}
            aria-disabled={item.disabled === true}
            aria-haspopup={item.items === undefined ? undefined : "menu"}
            aria-expanded={item.items === undefined ? undefined : sub?.id === item.id}
            data-submenu={item.items === undefined ? undefined : item.id}
            tabIndex={-1}
            onMouseEnter={(event) => {
              if (item.items === undefined || item.disabled) setSub(null);
              else openSub(item.id, event.currentTarget);
            }}
            onClick={(event) => {
              if (item.disabled) return;
              if (item.items !== undefined) {
                openSub(item.id, event.currentTarget);
                return;
              }
              done();
              item.onSelect();
            }}
          >
            {item.detail === undefined ? (
              item.label
            ) : (
              <>
                <span>{item.label}</span>
                <span className="menu-item-detail">{item.detail}</span>
              </>
            )}
            {item.checked === true && (
              <span className="menu-item-more" aria-hidden="true">
                <Icon name="chosen" />
              </span>
            )}
            {item.items !== undefined && (
              <span className="menu-item-more" aria-hidden="true">
                <Icon name="chevronClosed" />
              </span>
            )}
          </button>
          {item.items !== undefined && sub?.id === item.id && (
            <Menu x={sub.x} y={sub.y} label={item.label} items={item.items} onClose={() => setSub(null)} onDone={done} />
          )}
        </Fragment>
      ))}
    </div>
  );
}
