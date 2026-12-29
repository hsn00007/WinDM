// Search box in the sidebar (owner, FEEDBACK #94: "something should happen when I type"). Owner's choices
// (2026-11-26): the page's rows animate in / out (ui/Table.tsx `animateKey`), the matching letters are highlighted,
// a result count sits in the box ("Nothing found" when empty), and a drop-down under the box finds matches on every
// page (downloads, torrents, saved sites, GIFs), grouped by page. Arrow keys move in it, Enter opens, Esc closes
// (a second Esc clears the box).
import { makeStyles, mergeClasses, Portal, tokens } from "@fluentui/react-components";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { c, frost, size } from "./theme";
import { I } from "./icons";
import { Field } from "./ui/Field";
import { Keys } from "./ui/Keys";
import { keysOf, useShortcuts } from "./shortcuts";

const useStyles = makeStyles({
  after: { display: "flex", alignItems: "center", gap: "2px", color: c.text3, fontSize: "12px", whiteSpace: "nowrap" },
  count: { display: "inline-block", fontVariantNumeric: "tabular-nums" },
  none: { color: c.text2 },
  clear: {
    display: "flex",
    alignItems: "center",
    justifyContent: "center",
    width: "20px",
    height: "20px",
    border: "none",
    borderRadius: "4px",
    padding: 0,
    color: c.text3,
    backgroundColor: "transparent",
    cursor: "pointer",
    ":hover": { backgroundColor: c.hover, color: c.text },
  },
  mark: { backgroundColor: `color-mix(in srgb, ${tokens.colorBrandBackground} 30%, transparent)`, color: "inherit", borderRadius: "3px", padding: "0 1px", margin: "0 -1px" },
  drop: { ...frost, fontFamily: tokens.fontFamilyBase, position: "fixed", zIndex: 1100, borderRadius: size.radius, padding: "4px", maxHeight: "60vh", overflowY: "auto", boxSizing: "border-box" },
  // Spacing of WinDM's Animate UI menus (owner, v1.9.5 test #5): the group name as their label (px-1.5 py-1, 12 px,
  // medium, muted), rows as their items (px-2 py-1.5, 6 px corners, gap 8), a line between groups as their separator.
  group: { display: "flex", alignItems: "center", justifyContent: "space-between", padding: "4px 6px", fontSize: "12px", lineHeight: "16px", fontWeight: tokens.fontWeightMedium, color: c.text3 },
  divider: { height: "1px", margin: "4px -4px", backgroundColor: c.divider },
  item: {
    display: "flex",
    alignItems: "center",
    gap: "8px",
    minHeight: "32px",
    padding: "6px 8px",
    borderRadius: "6px",
    cursor: "pointer",
    fontSize: "13px",
    lineHeight: "18px",
    color: c.text,
  },
  itemOn: { backgroundColor: c.hover },
  itemIcon: { display: "flex", flexShrink: 0 },
  itemText: { display: "flex", flexDirection: "column", minWidth: 0, flex: 1 },
  name: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  sub: { fontSize: "12px", lineHeight: "16px", color: c.text3, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  more: { padding: "2px 8px 6px", fontSize: "12px", color: c.text3 },
  empty: { padding: "12px 8px", fontSize: "13px", color: c.text2 },
});

/** `text` with every case-insensitive match of `q` highlighted. */
export function Highlight({ text, q }: { text: string; q: string }) {
  const s = useStyles();
  const needle = q.trim().toLowerCase();
  if (!needle) return <>{text}</>;
  const parts: ReactNode[] = [];
  const low = text.toLowerCase();
  let at = 0;
  for (let i = low.indexOf(needle); i >= 0; i = low.indexOf(needle, at)) {
    if (i > at) parts.push(text.slice(at, i));
    parts.push(
      <mark key={i} className={s.mark}>
        {text.slice(i, i + needle.length)}
      </mark>,
    );
    at = i + needle.length;
  }
  parts.push(text.slice(at));
  return <>{parts}</>;
}

export interface SearchItem {
  key: string;
  name: string;
  sub?: ReactNode;
  icon?: ReactNode;
}
export interface SearchGroup {
  id: string;
  label: string;
  items: SearchItem[];
}

const PER_GROUP = 5;

export function SearchBox({
  value,
  onChange,
  placeholder,
  here,
  groups,
  onPick,
  className,
}: {
  value: string;
  onChange: (q: string) => void;
  placeholder: string;
  /** How many match on this page (the count in the box). */
  here: number | null;
  groups: SearchGroup[];
  onPick: (group: string, key: string) => void;
  className?: string;
}) {
  const s = useStyles();
  const box = useRef<HTMLDivElement>(null);
  const [focused, setFocused] = useState(false);
  useShortcuts(); // the hint follows a changed key
  const [closed, setClosed] = useState(false); // Esc / Enter hid the drop-down until the next key
  const [cursor, setCursor] = useState(-1);
  const [place, setPlace] = useState<{ left: number; top: number; width: number } | null>(null);
  const q = value.trim();
  const open = focused && !closed && q.length > 0;
  const flat = groups.flatMap((g) => g.items.slice(0, PER_GROUP).map((it) => ({ g: g.id, it })));

  useEffect(() => setCursor(-1), [q]);
  useLayoutEffect(() => {
    if (!open || !box.current) return;
    const r = box.current.getBoundingClientRect();
    // At least 340 px wide (the sidebar is 220): it may reach over the page.
    setPlace({ left: r.left, top: r.bottom + 4, width: Math.max(340, r.width) });
  }, [open]);

  const pick = (g: string, key: string) => {
    onPick(g, key);
    setClosed(true);
  };
  const keys = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") {
      if (open) setClosed(true);
      else onChange("");
      e.preventDefault();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (!open) return setClosed(false);
      e.preventDefault();
      const n = flat.length;
      if (n) setCursor((i) => (e.key === "ArrowDown" ? (i + 1) % n : (i - 1 + n) % n));
    } else if (e.key === "Enter") {
      if (open && cursor >= 0 && flat[cursor]) pick(flat[cursor].g, flat[cursor].it.key);
      else setClosed(true);
    } else setClosed(false);
  };

  const countText = here === null ? null : here === 0 ? "Nothing found" : `${here} found`;
  let i = -1;
  return (
    <div ref={box} className={className} onKeyDown={keys}>
      <Field
        search
        style={{ width: "100%" }}
        placeholder={placeholder}
        value={value}
        onChange={(_, d) => {
          setClosed(false); // new text: the drop-down shows again (also for pasted text)
          onChange(d.value);
        }}
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        aria-label={placeholder}
        aria-expanded={open}
        aria-controls="windm-search-results"
        role="combobox"
        contentAfter={
          q ? (
            <span className={s.after}>
              <AnimatePresence mode="popLayout" initial={false}>
                {countText && (
                  <motion.span
                    key={countText}
                    className={mergeClasses(s.count, here === 0 && s.none)}
                    initial={{ opacity: 0, y: 6, filter: "blur(2px)" }}
                    // "Nothing found" gives a small shake.
                    animate={here === 0 ? { opacity: 1, y: 0, filter: "blur(0px)", x: [0, -3, 3, -2, 0] } : { opacity: 1, y: 0, filter: "blur(0px)" }}
                    exit={{ opacity: 0, y: -6, filter: "blur(2px)" }}
                    transition={{ duration: 0.2, ease: "easeOut" }}
                    aria-live="polite"
                  >
                    {countText}
                  </motion.span>
                )}
              </AnimatePresence>
              <button type="button" className={s.clear} aria-label="Clear search" onMouseDown={(e) => e.preventDefault()} onClick={() => onChange("")}>
                <I.Close size={12} />
              </button>
            </span>
          ) : !focused ? (
            // A small hint of the shortcut, nothing more (owner, 2026-11-28 late: "make it minimal").
            <Keys keys={keysOf("search")} hint />
          ) : undefined
        }
      />
      {/* Fluent's portal, so the theme's fonts and colors reach the drop-down. */}
      <Portal>
        <AnimatePresence>
          {open && place && (
            <motion.div
              id="windm-search-results"
              role="listbox"
              className={s.drop}
              style={place}
              initial={{ opacity: 0, y: -6, scale: 0.98 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: -4, scale: 0.98, transition: { duration: 0.1 } }}
              transition={{ type: "spring", stiffness: 420, damping: 32 }}
              // Clicks inside don't take the focus from the box (it would close first).
              onMouseDown={(e) => e.preventDefault()}
            >
              {groups.every((g) => g.items.length === 0) ? (
                <div className={s.empty}>Nothing matches “{q}” on any page.</div>
              ) : (
                groups
                  .filter((g) => g.items.length)
                  .map((g, n) => (
                    <div key={g.id}>
                      {n > 0 && <div className={s.divider} role="separator" />}
                      <div className={s.group}>
                        <span>{g.label}</span>
                        <span>{g.items.length}</span>
                      </div>
                      {g.items.slice(0, PER_GROUP).map((it) => {
                        i += 1;
                        const on = i === cursor;
                        return (
                          <div key={it.key} role="option" aria-selected={on} className={mergeClasses(s.item, on && s.itemOn)} onMouseEnter={((n) => () => setCursor(n))(i)} onClick={() => pick(g.id, it.key)} data-cuelume-select="" data-cuelume-emphasis="subtle">
                            {it.icon && <span className={s.itemIcon}>{it.icon}</span>}
                            <span className={s.itemText}>
                              <span className={s.name}>
                                <Highlight text={it.name} q={q} />
                              </span>
                              {it.sub && <span className={s.sub}>{it.sub}</span>}
                            </span>
                          </div>
                        );
                      })}
                      {g.items.length > PER_GROUP && <div className={s.more}>{g.items.length - PER_GROUP} more on this page</div>}
                    </div>
                  ))
              )}
            </motion.div>
          )}
        </AnimatePresence>
      </Portal>
    </div>
  );
}

// ---------------------------------------------------------------- jumping to a picked row

/** A row picked in the drop-down waits here until its page is drawn (the page may not be open yet). */
let pending: string | null = null;
const EVENT = "windm-reveal";

export function revealRow(id: string) {
  pending = id;
  window.dispatchEvent(new Event(EVENT));
}

/** Pages with a table: `pick(id)` selects the row; this then scrolls it into view. `pick` returns false when the row
 *  isn't on its page: the note then waits for the page that has it (1.01: the page being left took it first). */
export function useReveal(pick: (id: string) => boolean) {
  const ref = useRef(pick);
  ref.current = pick;
  useEffect(() => {
    const take = () => {
      if (!pending) return;
      const id = pending;
      if (!ref.current(id)) return;
      pending = null;
      setTimeout(() => document.querySelector(`[data-row-id="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "nearest", behavior: "smooth" }), 80);
    };
    take();
    window.addEventListener(EVENT, take);
    return () => window.removeEventListener(EVENT, take);
  }, []);
}
