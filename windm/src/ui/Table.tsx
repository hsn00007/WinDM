// v2 Table (Figma "Table — header, row, progress cell, status label", node 175033-8354 / -8327):
// 28 px header (12 px, tertiary), 32 px rows (13 px), every cell 8 px side padding and vertically centered; the name
// column takes the free width, the others have the Figma widths and can be dragged wider / narrower (remembered).
// No row lines, no checkboxes: click, Ctrl, Shift, drag select, Ctrl+A (owner's v2 brief). Selected row white 9 %,
// hover white 5 %; row buttons only on the hovered / clicked row. Fluent Table primitives (noNativeElements).
import { memo, useEffect, useRef, useState } from "react";
import { pressed } from "../shortcuts";

type Keys = { key: string; code: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean; target: EventTarget | null; defaultPrevented: boolean; preventDefault: () => void };
/** A page's keyboard shortcuts work wherever the focus is on that page (owner, 2026-11-28: Ctrl+A and Delete did
 *  nothing after a row click): window-level, except in text fields, while a dialog or menu is open, or when the key
 *  was handled already. The latest `handler` is used. */
export function usePageKeys(handler: (e: Keys) => void) {
  const ref = useRef(handler);
  ref.current = handler;
  useEffect(() => {
    const down = (e: KeyboardEvent) => {
      // Blocked only as a browser key (main.tsx: no reload / find bar) is still a WinDM shortcut.
      if (e.defaultPrevented && !(e as KeyboardEvent & { windmBrowserKey?: boolean }).windmBrowserKey) return;
      if (e.target instanceof Element && e.target.closest('input, textarea, [contenteditable="true"]')) return;
      // Enter and Space on a focused button (Tab or a click) press that button, not the list's shortcut (7.02: Space
      // stopped the selected download, Enter opened its download window instead of pressing More).
      const press = (e.key === "Enter" || e.key === " ") && !e.ctrlKey && !e.altKey && !e.metaKey;
      if (press && e.target instanceof Element && e.target.closest('button, a[href], [role="button"], [role="checkbox"], [role="switch"], [role="radio"], [role="tab"], [role="menuitem"], [role="option"]')) return;
      // A message (toast) has the role "dialog" too (Base UI) but blocks nothing: keys keep working while one shows (fix 27).
      if (document.querySelector('[role="dialog"]:not([data-windm-toast]), [role="alertdialog"]:not([data-windm-toast]), [role="menu"]')) return;
      ref.current(e);
    };
    window.addEventListener("keydown", down);
    return () => window.removeEventListener("keydown", down);
  }, []);
}
import { createPortal } from "react-dom";
import { AnimatePresence, motion } from "motion/react";
import { makeStyles, mergeClasses, Table as FluentTable, TableBody, TableCell, TableHeader, TableHeaderCell, TableRow, tokens, Tooltip } from "@fluentui/react-components";
import type { CSSProperties, MouseEvent, ReactElement, ReactNode } from "react";
import { c } from "../theme";
import { I } from "../icons";

export interface Column<T> {
  id: string;
  title: ReactNode;
  /** Width in px (Figma). Leave out for the column that takes the free width (file name). */
  width?: number;
  cell: (row: T) => ReactNode;
  /** Muted text (Figma: size, time left, added). */
  dim?: boolean;
  onHeaderClick?: () => void;
}

const END_DEFAULT = 60; // Figma "Row buttons"
/** The free column's (File name) smallest width. */
const FREE_MIN = 120;

/** Scrolls sideways without showing a horizontal scrollbar (FEEDBACK #105); spread into a makeStyles class. */
export const sideways = { overflowX: "auto", "::-webkit-scrollbar:horizontal": { height: 0 } } as const;

// Rows that come and go while searching (owner, FEEDBACK #94): they fade in / out and the rest slide into place.
const MotionRow = motion.create(TableRow);
const ROW_SPRING = { type: "spring", stiffness: 520, damping: 42 } as const;

const useStyles = makeStyles({
  // Narrow window (owner, FEEDBACK #105): every column stays and the table scrolls sideways (Shift + wheel, touchpad)
  // with no visible horizontal bar; the vertical bar stays as it was.
  wrap: { flex: 1, minHeight: 0, overflowY: "auto", ...sideways, outlineStyle: "none", ":focus-visible": { outlineStyle: "none" } },
  wrapBar: { "::-webkit-scrollbar:horizontal": { height: "10px" } },
  row: {
    display: "grid",
    alignItems: "center",
    borderBottom: "none",
    borderRadius: "8px",
    userSelect: "none",
    transitionProperty: "background-color",
    transitionDuration: tokens.durationFaster,
    ":hover": { backgroundColor: c.hover },
    ":hover .row-end": { visibility: "visible" },
    ":focus-visible": { outlineStyle: "none" },
  },
  body: { minHeight: "32px", fontSize: "13px", lineHeight: "18px", color: c.text },
  // Column dividers show while the header is hovered, like File Explorer (owner, v1.8 test #82: no visible handle).
  // The header stays at the top while the rows scroll (owner, v1.9.8 test), on the list's own background.
  // No shade of its own (owner, 2026-11-28): the header covers the rows under it with exactly the color around it
  // (the area's see-through layer over the window's base), not a second layer on top of the area.
  stickyHead: { position: "sticky", top: 0, zIndex: 2, backgroundColor: c.base, backgroundImage: `linear-gradient(${c.tableArea}, ${c.tableArea})` },
  head: { height: "28px", minHeight: "28px", ":hover": { backgroundColor: "transparent" }, ":hover .col-grip::after": { opacity: 1 } },
  on: { backgroundColor: c.selected, ":hover": { backgroundColor: c.selected } },
  // Several selected rows in a row read as one block (owner, FEEDBACK #50; the grab page's picked rows too, v1.8 #74):
  // inner corners square.
  joinUp: { borderTopLeftRadius: 0, borderTopRightRadius: 0 },
  joinDown: { borderBottomLeftRadius: 0, borderBottomRightRadius: 0 },
  active: { "& .row-end": { visibility: "visible" } },
  cell: {
    display: "flex",
    alignItems: "center",
    alignSelf: "stretch",
    minWidth: 0,
    padding: "0 8px",
    overflow: "hidden",
    whiteSpace: "nowrap",
    textOverflow: "ellipsis",
    fontSize: "13px",
    lineHeight: "18px",
  },
  dim: { color: c.text2 },
  headCell: {
    position: "relative",
    display: "flex",
    alignItems: "center",
    gap: "6px",
    minWidth: 0,
    height: "28px",
    padding: "0 8px",
    fontSize: "12px",
    lineHeight: "16px",
    fontWeight: tokens.fontWeightRegular,
    color: c.text3,
    ":hover": { backgroundColor: "transparent" },
  },
  // drag handle on the right edge of a header cell (double-click: back to the Figma width)
  // 10 px wide, centred on the column edge, so it can be grabbed from either side (#82).
  grip: {
    position: "absolute",
    top: 0,
    bottom: 0,
    // Fluent puts the header's content in an inner button that ends at the cell's 8 px padding: -13 px puts the grab
    // area on the real column edge (it sat 8 px inside the column before, so the edge was hard to grab: FEEDBACK #96).
    right: "-13px",
    width: "10px",
    zIndex: 1,
    cursor: "col-resize",
    "::after": { content: '""', position: "absolute", top: "6px", bottom: "6px", left: "4px", width: "1px", backgroundColor: c.divider, opacity: 0, transitionProperty: "opacity", transitionDuration: tokens.durationFaster },
    ":hover::after": { opacity: 1, backgroundColor: c.text3 },
  },
  rowEnd: { visibility: "hidden", display: "flex", justifyContent: "flex-end", alignItems: "center", gap: "4px", padding: "0 8px" },
  empty: { padding: "48px 0", textAlign: "center", color: c.text2 },
  // Drag-select box, like File Explorer (and the GIFs page): fixed to the window, over everything.
  // See-through, so the rows show through it (owner, 2026-11-29: in Light the hover color was a solid white block).
  band: { position: "fixed", backgroundColor: `color-mix(in srgb, ${c.text} 8%, transparent)`, border: `1px solid color-mix(in srgb, ${c.text} 30%, transparent)`, pointerEvents: "none", zIndex: 1000 },
});

/** Where a press may start a drag-select box: not on anything that does something itself. */
const NOT_BOX = "button, a, input, textarea, select, label, [contenteditable], [role=tab], [role=radio], [role=switch], [role=checkbox], [role=menu], [role=menuitem], [role=separator], [role=columnheader], [role=dialog], [data-row-id], [data-no-box]";

/** Pure selection rule. */
export function nextSelection(ids: string[], current: Set<string>, anchor: string | null, id: string, mod: { ctrl: boolean; shift: boolean }) {
  if (mod.shift && anchor && ids.includes(anchor)) {
    const [a, b] = [ids.indexOf(anchor), ids.indexOf(id)].sort((x, y) => x - y);
    const range = new Set(ids.slice(a, b + 1));
    if (mod.ctrl) current.forEach((x) => range.add(x));
    return range;
  }
  if (mod.ctrl) {
    const next = new Set(current);
    if (!next.delete(id)) next.add(id);
    return next;
  }
  return new Set([id]);
}

/** "Size all columns to fit" (owner, FEEDBACK #157, like File Explorer): each table offers it under its label. */
export interface ColumnFitter {
  /** False when even the smallest widths don't fit: the window is too narrow. */
  canFit: () => boolean;
  fit: () => void;
}
const fitters = new Map<string, ColumnFitter>();
export const columnFitter = (table: string) => fitters.get(table);
/** The smallest width "fit" gives a column (dragging still allows 48). */
const FIT_MIN = 64;

/** Column widths the user dragged, remembered per table. */
function useWidths(key: string) {
  const [w, setW] = useState<Record<string, number>>(() => {
    try {
      return JSON.parse(localStorage.getItem(`windm-widths-${key}`) ?? "{}");
    } catch {
      return {};
    }
  });
  const save = (next: Record<string, number>) => {
    setW(next);
    try {
      localStorage.setItem(`windm-widths-${key}`, JSON.stringify(next));
    } catch {
      /* only a convenience */
    }
  };
  return [w, save] as const;
}

export function Table<T>({
  columns,
  rows,
  rowId,
  selected,
  onSelect,
  onOpen,
  onMenu,
  rowEnd,
  endWidth = END_DEFAULT,
  empty,
  label,
  activeId,
  alwaysShowEnd,
  after,
  wrapHeader,
  pick,
  rowHeight,
  animateKey,
  memoKey,
  live,
  sidewaysBar,
}: {
  /** 1.05 (owner, 2026-12-27): the horizontal scroll bar shows (like the vertical one, when the pointer is near its
   * edge), so a narrow window's hidden columns can be reached with the mouse. */
  sidewaysBar?: boolean;
  /** A hook giving a row's latest version (the task store, M6 part 2): progress shows without the table re-rendering. */
  live?: (row: T) => T;
  /** Set it to skip re-rendering rows whose object didn't change (launch review M6: the engine sends only changed
   * rows, the rest keep their object). Every outside value the cells show must be in this key (search text, missing
   * files…), or those cells won't update. Leave it out for tables whose cells read other state (picked boxes). */
  memoKey?: string;
  /** When this changes (the search text), rows animate in and out for a moment. */
  animateKey?: string;
  columns: Column<T>[];
  rows: T[];
  rowId: (r: T) => string;
  selected: Set<string>;
  /** New selection + the row that was clicked last (the "active" row). */
  onSelect: (sel: Set<string>, active: string | null) => void;
  onOpen?: (r: T) => void;
  onMenu?: (r: T, e: MouseEvent) => void;
  /** Buttons at the end of a row, shown on hover and on the active (clicked) row. */
  rowEnd?: (r: T) => ReactNode;
  /** Width of the row-end area (default 60 px for one or two small buttons; the Error log has two full ones). */
  endWidth?: number;
  /** Shown instead of the header and rows when there are no rows. */
  empty?: ReactNode;
  /** Accessible name; also the key under which dragged column widths are remembered. */
  label: string;
  activeId?: string | null;
  /** Row-end buttons on every row (not only hover / active). */
  alwaysShowEnd?: boolean;
  /** Shown right under the rows (notes). */
  after?: ReactNode;
  /** Picking files (Site grabber, Figma 175036-9440): a click adds / removes a row, like its checkbox; no drag. */
  pick?: boolean;
  /** Row height in px (default 32; the Site grabber files table uses 34 for its thumbnails). */
  rowHeight?: number;
  /** Wraps the header row, e.g. in a right-click menu (column list). */
  wrapHeader?: (header: ReactElement) => ReactElement;
}) {
  const s = useStyles();
  const anchor = useRef<string | null>(null);
  // The row the arrow keys move from: the last one clicked or reached with the keyboard (fix 2.05).
  const cursor = useRef<string | null>(null);
  const drag = useRef<string | null>(null);
  const [widths, setWidths] = useWidths(label);
  const END = endWidth;
  const ids = rows.map(rowId);
  const colIds = columns.map((c) => c.id).join("|");
  const idsRef = useRef(ids);
  idsRef.current = ids;
  const onSelectRef = useRef(onSelect);
  onSelectRef.current = onSelect;
  const selectedRef = useRef(selected);
  selectedRef.current = selected;
  const wrapRef = useRef<HTMLDivElement>(null);
  // Animated only right after the search text changes, so progress updates and sorting stay as quick as before.
  const [hot, setHot] = useState(false);
  const lastKey = useRef(animateKey);
  useEffect(() => {
    if (animateKey === undefined || animateKey === lastKey.current) return;
    lastKey.current = animateKey;
    setHot(true);
    const t = setTimeout(() => setHot(false), 700);
    return () => clearTimeout(t);
  }, [animateKey]);
  const [band, setBand] = useState<{ left: number; top: number; width: number; height: number } | null>(null);

  // Drag-select box (owner, FEEDBACK #90): a press on empty space anywhere on the page (inside or outside the table,
  // not on a row or a control) and a drag picks every row the box touches. Ctrl keeps what was picked. The table
  // scrolls when the box goes past its top or bottom. A plain click on empty space still clears the selection.
  useEffect(() => {
    const wrap = wrapRef.current;
    if (pick || !wrap) return;
    const area = (wrap.closest("main") as HTMLElement | null) ?? wrap;
    const down = (e: globalThis.MouseEvent) => {
      const t = e.target as HTMLElement;
      if (e.button !== 0 || !area.contains(t) || t.closest(NOT_BOX)) return;
      e.preventDefault(); // no text selection
      wrap.focus({ preventScroll: true }); // Ctrl+A / Delete keep working
      const keep = e.ctrlKey || e.metaKey ? new Set(selectedRef.current) : new Set<string>();
      const top0 = wrap.getBoundingClientRect().top;
      const x0 = e.clientX;
      const y0 = e.clientY - top0 + wrap.scrollTop; // in the table's scrolled content, so scrolling keeps the start
      let moved = false;
      let lastY = e.clientY;
      let lastX = e.clientX;
      const update = () => {
        const r = wrap.getBoundingClientRect();
        const yStart = y0 + r.top - wrap.scrollTop;
        const box = { left: Math.min(x0, lastX), top: Math.min(yStart, lastY), width: Math.abs(lastX - x0), height: Math.abs(lastY - yStart) };
        setBand(box);
        const next = new Set(keep);
        const hitsTable = box.left < r.right && box.left + box.width > r.left;
        if (hitsTable)
          wrap.querySelectorAll<HTMLElement>("[data-row-id]").forEach((row) => {
            const rr = row.getBoundingClientRect();
            if (rr.top < box.top + box.height && rr.bottom > box.top) next.add(row.dataset.rowId!);
          });
        onSelectRef.current(next, null);
      };
      const move = (ev: globalThis.MouseEvent) => {
        if (ev.buttons !== 1) return up();
        lastX = ev.clientX;
        lastY = ev.clientY;
        if (!moved && Math.hypot(lastX - x0, lastY - e.clientY) < 4) return;
        moved = true;
        const r = wrap.getBoundingClientRect();
        if (lastY < r.top) wrap.scrollTop -= Math.min(40, (r.top - lastY) / 2);
        else if (lastY > r.bottom) wrap.scrollTop += Math.min(40, (lastY - r.bottom) / 2);
        update();
      };
      const scroll = () => moved && update();
      const up = () => {
        window.removeEventListener("mousemove", move);
        window.removeEventListener("mouseup", up);
        wrap.removeEventListener("scroll", scroll);
        setBand(null);
        if (!moved && !keep.size && selectedRef.current.size) onSelectRef.current(new Set(), null);
      };
      window.addEventListener("mousemove", move);
      window.addEventListener("mouseup", up);
      wrap.addEventListener("scroll", scroll);
    };
    area.addEventListener("mousedown", down);
    return () => area.removeEventListener("mousedown", down);
  }, [pick]);

  const width = (col: Column<T>) => widths[col.id] ?? col.width;

  // Fit: the free column (File name) flexes again with at least FREE_MIN; the others keep their widths, shrinking in
  // proportion (down to FIT_MIN) when the window is narrower than they need.
  const fitter = useRef<ColumnFitter>(null!);
  fitter.current = {
    canFit: () => {
      const avail = (wrapRef.current?.clientWidth ?? 0) - (rowEnd ? END : 0);
      const need = columns.reduce((a, col) => a + (col.width ? Math.min(width(col) ?? FIT_MIN, FIT_MIN) : FREE_MIN), 0);
      return avail > 0 && need <= avail;
    },
    fit: () => {
      if (!fitter.current.canFit()) return;
      const avail = (wrapRef.current?.clientWidth ?? 0) - (rowEnd ? END : 0);
      const fixed = columns.filter((col) => col.width);
      const cur = fixed.map((col) => width(col) ?? FIT_MIN);
      const need = cur.reduce((a, w) => a + w, 0) + (columns.length - fixed.length) * FREE_MIN;
      const room = cur.reduce((a, w) => a + Math.max(0, w - FIT_MIN), 0);
      const excess = Math.max(0, need - avail);
      const next = { ...widths };
      columns.filter((col) => !col.width).forEach((col) => delete next[col.id]);
      fixed.forEach((col, i) => {
        const w = excess && room ? Math.floor(cur[i] - (Math.max(0, cur[i] - FIT_MIN) * excess) / room) : cur[i];
        if (w === col.width) delete next[col.id];
        else next[col.id] = w;
      });
      setWidths(next);
    },
  };
  useEffect(() => {
    const f: ColumnFitter = { canFit: () => fitter.current.canFit(), fit: () => fitter.current.fit() };
    fitters.set(label, f);
    return () => {
      if (fitters.get(label) === f) fitters.delete(label);
    };
  }, [label]);
  // Once the free column (File name) was given a width by dragging, every column keeps its width and the space left
  // over goes after the last column, like File Explorer: making Size narrower no longer widens File name again
  // (owner, FEEDBACK #96). Double-click File name's edge: it takes the free width again.
  const allFixed = columns.every((col) => width(col));
  const grid: CSSProperties = {
    gridTemplateColumns:
      columns.map((col) => (width(col) ? `${width(col)}px` : `minmax(${FREE_MIN}px, 1fr)`)).join(" ") +
      (rowEnd ? (allFixed ? ` minmax(${END}px, 1fr)` : ` ${END}px`) : allFixed ? " 1fr" : ""),
  };
  // The table never gets narrower than its columns: in a narrow window it scrolls sideways instead (FEEDBACK #105).
  const minWidth = columns.reduce((a, col) => a + (width(col) ?? FREE_MIN), 0) + (rowEnd ? END : 0);

  // Drag select: follow the pointer over the rows while the button is held.
  useEffect(() => {
    const move = (e: globalThis.MouseEvent) => {
      if (!drag.current) return;
      if (e.buttons !== 1) return void (drag.current = null);
      const id = (document.elementFromPoint(e.clientX, e.clientY) as HTMLElement | null)?.closest<HTMLElement>("[data-row-id]")?.dataset.rowId;
      if (!id) return;
      const list = idsRef.current;
      const [a, b] = [list.indexOf(drag.current), list.indexOf(id)].sort((x, y) => x - y);
      if (a >= 0) onSelectRef.current(new Set(list.slice(a, b + 1)), id);
    };
    const up = () => (drag.current = null);
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
    return () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
  }, []);

  const down = (id: string, e: MouseEvent) => {
    if (e.button !== 0) return;
    // No native drag (an icon image) or text selection may take over the pointer: drag select needs the moves
    // (FEEDBACK #49). The table keeps the keyboard focus for Ctrl+A / Delete.
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget.closest("[tabindex]") as HTMLElement | null)?.focus({ preventScroll: true });
    const sel = nextSelection(ids, selected, anchor.current, id, { ctrl: !!pick || e.ctrlKey || e.metaKey, shift: e.shiftKey });
    if (!e.shiftKey) anchor.current = id;
    cursor.current = id;
    drag.current = pick || e.shiftKey || e.ctrlKey || e.metaKey ? null : id;
    onSelect(sel, id);
    // Full test N-1: a row's own buttons (Show in folder, ...) are hidden until the pointer is over the row, and a hidden
    // button can't be pressed: without that hover (a touch screen, a tool driving the mouse) the press went to the row
    // and the click to nothing, so "..." needed a second click. A plain press right on such a button presses it too.
    if (pick || e.shiftKey || e.ctrlKey || e.metaKey) return;
    const at = (b: HTMLElement) => {
      const r = b.getBoundingClientRect();
      return e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom;
    };
    const button = [...e.currentTarget.querySelectorAll<HTMLElement>(".row-end button")].find(at);
    if (button) {
      drag.current = null;
      requestAnimationFrame(() => button.click());
    }
  };

  // A column edge let go of beside the edge: the browser sends the click to the title cell, which must not sort
  // (fix 4.05). Set at the end of a drag, cleared once that click has passed.
  const resized = useRef(false);
  const resize = (col: Column<T>, e: MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    const startX = e.clientX;
    // The free column (File name) has no width of its own: it starts from the width it has on screen (#82, #96).
    const start = width(col) ?? (e.currentTarget as HTMLElement).parentElement?.getBoundingClientRect().width ?? 200;
    const min = width(col) ? 48 : 120;
    let last = widths;
    const move = (ev: globalThis.MouseEvent) => {
      last = { ...widths, [col.id]: Math.max(min, Math.round(start + (ev.clientX - startX))) };
      setWidths(last);
    };
    const up = () => {
      setWidths(last);
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      resized.current = true;
      setTimeout(() => (resized.current = false));
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };

  // Q-6 (owner, 2026-12-28): a press on a column title that moves more than a few pixels before it's let go is a
  // drag, not a click, so it doesn't sort (full test: a drag from "Added" to elsewhere sorted the list).
  const titlePress = useRef<{ x: number; y: number } | null>(null);
  const titleClick = (col: Column<T>, e: MouseEvent) => {
    const p = titlePress.current;
    titlePress.current = null;
    if (resized.current || (p && Math.hypot(e.clientX - p.x, e.clientY - p.y) > 4)) return;
    col.onHeaderClick?.();
  };

  const header = (
    <TableHeader className={s.stickyHead}>
      <TableRow className={mergeClasses(s.row, s.head)} style={grid}>
        {columns.map((col) => (
          <TableHeaderCell
            key={col.id}
            className={s.headCell}
            onMouseDown={col.onHeaderClick && ((e) => (titlePress.current = { x: e.clientX, y: e.clientY }))}
            onClick={col.onHeaderClick && ((e) => titleClick(col, e))}
            style={col.onHeaderClick ? { cursor: "pointer" } : undefined}
          >
            {col.title}
            {(col.width || columns.indexOf(col) < columns.length - 1) && (
              <span
                className={mergeClasses("col-grip", s.grip)}
                role="separator"
                aria-orientation="vertical"
                aria-label={`Resize ${typeof col.title === "string" ? col.title : "column"}`}
                onMouseDown={(e) => resize(col, e)}
                onClick={(e) => e.stopPropagation()}
                onDoubleClick={() => {
                  const next = { ...widths };
                  delete next[col.id];
                  setWidths(next);
                }}
              />
            )}
          </TableHeaderCell>
        ))}
        {rowEnd && <span />}
      </TableRow>
    </TableHeader>
  );

  // The rows' event handlers through one stable object, so a row whose data didn't change can skip rendering (M6).
  const act = useRef<RowActions>(null!);
  act.current = {
    down,
    open: (r) => onOpen?.(r),
    menu: (r, id, e) => {
      if (!onMenu) return;
      e.preventDefault();
      if (!selected.has(id)) onSelect(new Set([id]), id);
      onMenu(r, e);
    },
  };

  usePageKeys((e) => {
    if (pressed("selectAll", e)) {
      e.preventDefault();
      onSelect(new Set(ids), anchor.current);
    }
  });

  return (
    <div
      ref={wrapRef}
      className={mergeClasses(s.wrap, sidewaysBar && s.wrapBar)}
      tabIndex={0}
      onDragStart={(e) => e.preventDefault()}
      // A click on empty space clears the selection (owner, FEEDBACK #38): the drag-select box above does it.
      onKeyDown={(e) => {
        if (pressed("selectAll", e)) {
          e.preventDefault();
          onSelect(new Set(ids), anchor.current);
          return;
        }
        // Up / Down / Home / End select the row there, with Shift from the anchor row, like a File Explorer list
        // (fix 2.05). Only while the list has the focus (a row click gives it), so arrows elsewhere stay theirs.
        const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : e.key === "Home" || e.key === "End" ? 0 : null;
        // Keys from a menu opened in the table (columns menu: a portal, its events still bubble here) stay its own.
        if (step === null || pick || e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || !ids.length) return;
        if (!(e.target instanceof Node) || !e.currentTarget.contains(e.target)) return;
        e.preventDefault();
        const from = ids.indexOf(cursor.current ?? anchor.current ?? "");
        const to = e.key === "Home" ? 0 : e.key === "End" ? ids.length - 1 : from < 0 ? (step > 0 ? 0 : ids.length - 1) : Math.min(ids.length - 1, Math.max(0, from + step));
        const id = ids[to];
        if (!e.shiftKey || !anchor.current || !ids.includes(anchor.current)) anchor.current = id;
        cursor.current = id;
        onSelect(nextSelection(ids, selected, anchor.current, id, { ctrl: false, shift: e.shiftKey }), id);
        // Keep the row in view, below the sticky header.
        const wrap = wrapRef.current;
        const row = wrap?.querySelector<HTMLElement>(`[data-row-id="${CSS.escape(id)}"]`);
        if (wrap && row) {
          const w = wrap.getBoundingClientRect();
          const r = row.getBoundingClientRect();
          const top = w.top + (wrap.querySelector<HTMLElement>("[role=columnheader]")?.getBoundingClientRect().height ?? 0);
          if (r.top < top) wrap.scrollTop -= top - r.top;
          else if (r.bottom > w.bottom) wrap.scrollTop += r.bottom - w.bottom;
        }
      }}
    >
      {rows.length === 0 && empty ? (
        <div className={s.empty}>{empty}</div>
      ) : (
        <FluentTable noNativeElements aria-label={label} size="small" style={{ minWidth }}>
          {wrapHeader ? wrapHeader(header) : header}
          <TableBody style={{ position: "relative" }}>
            <AnimatePresence initial={false} mode="popLayout">
            {rows.map((r, i) => {
              const id = rowId(r);
              const on = selected.has(id);
              return (
                <Row
                  key={id}
                  id={id}
                  row={r}
                  hot={hot}
                  on={on}
                  className={mergeClasses(s.row, s.body, on && s.on, on && i > 0 && selected.has(ids[i - 1]) && s.joinUp, on && i < ids.length - 1 && selected.has(ids[i + 1]) && s.joinDown, (alwaysShowEnd || id === activeId) && s.active)}
                  gridTemplate={grid.gridTemplateColumns as string}
                  rowHeight={rowHeight}
                  act={act}
                  columns={columns}
                  rowEnd={rowEnd}
                  memoKey={memoKey}
                  live={live}
                  colIds={colIds}
                  cell={s.cell}
                  dim={s.dim}
                  rowEndClass={`row-end ${s.rowEnd}`}
                />
              );
            })}
            </AnimatePresence>
          </TableBody>
        </FluentTable>
      )}
      {after}
      {band && createPortal(<div className={s.band} style={band} />, document.body)}
    </div>
  );
}

type RowActions = {
  down: (id: string, e: MouseEvent) => void;
  open: (r: any) => void;
  menu: (r: any, id: string, e: MouseEvent) => void;
};

type RowProps = Omit<CellsProps, "row"> & {
  id: string;
  row: unknown;
  hot: boolean;
  on: boolean;
  className: string;
  gridTemplate: string;
  rowHeight?: number;
  act: { current: RowActions };
};

/** One table row. With `memoKey` set it renders again only when its data, look or columns change: while a download
 * runs, only its own row re-renders (launch review M6: every animated row re-rendering each tick cost ~100 ms). */
const Row = memo(
  function Row({ id, row, hot, on, className, gridTemplate, rowHeight, act, ...cells }: RowProps) {
    const style: CSSProperties = rowHeight ? { gridTemplateColumns: gridTemplate, minHeight: rowHeight } : { gridTemplateColumns: gridTemplate };
    return (
      <MotionRow
        layout={hot ? "position" : false}
        initial={hot ? { opacity: 0, y: -6 } : false}
        animate={{ opacity: 1, y: 0 }}
        exit={hot ? { opacity: 0, transition: { duration: 0.12 } } : undefined}
        transition={ROW_SPRING}
        data-row-id={id}
        aria-selected={on}
        className={className}
        style={style}
        onMouseDown={(e: MouseEvent) => act.current.down(id, e)}
        onDoubleClick={() => act.current.open(row)}
        onContextMenu={(e: MouseEvent) => act.current.menu(row, id, e)}
      >
        <Cells row={row} {...cells} />
      </MotionRow>
    );
  },
  (a, b) =>
    a.memoKey !== undefined &&
    a.memoKey === b.memoKey &&
    a.row === b.row &&
    a.hot === b.hot &&
    a.on === b.on &&
    a.className === b.className &&
    a.gridTemplate === b.gridTemplate &&
    a.rowHeight === b.rowHeight &&
    a.colIds === b.colIds &&
    a.cell === b.cell,
);

type CellsProps = {
  row: unknown;
  live?: (row: any) => any;
  columns: Column<any>[];
  rowEnd?: (r: any) => ReactNode;
  memoKey?: string;
  colIds: string;
  cell: string;
  dim: string;
  rowEndClass: string;
};

/** A row's cells. With `memoKey` set they render again only when the row's object, the columns or the key change. */
const Cells = memo(
  function Cells({ row: given, live, columns, rowEnd, cell, dim, rowEndClass }: CellsProps) {
    // The same table always passes `live` or never does, so the hook order stays the same.
    const row = live ? live(given) : given;
    return (
      <>
        {columns.map((col) => (
          <TableCell key={col.id} className={mergeClasses(cell, col.dim && dim)}>
            {col.cell(row)}
          </TableCell>
        ))}
        {rowEnd && (
          <div className={rowEndClass} onMouseDown={(e) => e.stopPropagation()}>
            {rowEnd(row)}
          </div>
        )}
      </>
    );
  },
  (a, b) => a.memoKey !== undefined && a.memoKey === b.memoKey && a.row === b.row && a.colIds === b.colIds && a.cell === b.cell && a.dim === b.dim,
);

// ---------------------------------------------------------------- cells

const useCellStyles = makeStyles({
  sort: { display: "inline-flex", alignItems: "center", gap: "4px" },
  // Figma "Progress cell": 116 × 16, 5 px corners, white 6 % with a white 7 % line; label 11 px semibold.
  bar: {
    position: "relative",
    height: "16px",
    width: "116px",
    maxWidth: "100%",
    borderRadius: "5px",
    backgroundColor: c.button,
    border: `1px solid ${c.divider}`,
    overflow: "hidden",
    boxSizing: "border-box",
  },
  text: {
    position: "absolute",
    top: 0,
    left: 0,
    height: "14px",
    width: "100%",
    display: "flex",
    alignItems: "center",
    justifyContent: "center",
    fontSize: "11px",
    lineHeight: "14px",
    fontWeight: tokens.fontWeightSemibold,
    whiteSpace: "nowrap",
    color: c.text,
  },
  fill: { position: "absolute", left: 0, top: 0, bottom: 0, overflow: "hidden" },
  // Figma "Status label": 20 px pill, 10 px corners, 12 px text, its color at 16 %.
  label: {
    display: "inline-flex",
    alignItems: "center",
    height: "20px",
    padding: "0 8px",
    borderRadius: "10px",
    fontSize: "12px",
    lineHeight: "16px",
    whiteSpace: "nowrap",
    flexShrink: 0,
  },
  // `shrink`: the pill may narrow, its words end in "…" (S-29, the Scheduler's header).
  labelShrink: { flexShrink: 1, minWidth: 0, maxWidth: "100%" },
  labelText: { minWidth: 0, overflow: "hidden", textOverflow: "ellipsis" },
});

/** Progress bar with the label centered; the text changes color where the bar is filled. */
/** `width`: Figma Downloader 116 px (default), Torrents 102 px; "fill" = the cell's width, so the bar grows and shrinks
 * with its column (owner, FEEDBACK #86; at the column's default width it's the Figma size). */
export function ProgressCell({ p, label, fill, on, width }: { p: number; label: string; fill: string; on: string; width?: number | "fill" }) {
  const s = useCellStyles();
  return (
    <div className={s.bar} style={width === "fill" ? { width: "100%" } : width ? { width } : undefined} role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(p * 100)} aria-label={label}>
      <span className={s.text}>{label}</span>
      {p > 0 && (
        <div className={s.fill} style={{ width: `${p * 100}%`, backgroundColor: fill }}>
          <span className={s.text} style={{ width: `${100 / p}%`, color: on }}>
            {label}
          </span>
        </div>
      )}
    </div>
  );
}

/** Q-8 (owner, 2026-12-28): a name cut off with "…" shows its full text in a tooltip on hover; a name that fits
 *  shows none. `full` is the whole text (the children may highlight a search inside it). "inaccessible": the name
 *  is already read out from the cell, and no hidden copy is kept per row (lists of 1,000 downloads). */
export function CutText({ full, className, style, children }: { full: string; className?: string; style?: CSSProperties; children?: ReactNode }) {
  const ref = useRef<HTMLSpanElement>(null);
  const [show, setShow] = useState(false);
  return (
    <Tooltip content={full} relationship="inaccessible" withArrow visible={show} onVisibleChange={(_, d) => setShow(d.visible && !!ref.current && ref.current.scrollWidth > ref.current.clientWidth)}>
      <span ref={ref} className={className} style={style}>
        {children ?? full}
      </span>
    </Tooltip>
  );
}

/** How a list is sorted: by a column, newest / biggest first (`desc`) or the other way; null = the list's own order. */
export type Sort<K> = { key: K; desc: boolean } | null;
/** A click on a column title: first big-to-small, then small-to-big, then back to the list's own order (the lists'
 *  rule since v1.5). */
export const nextSort = <K,>(o: Sort<K>, key: K): Sort<K> => (o?.key === key ? (o.desc ? { key, desc: false } : null) : { key, desc: true });

/** A sortable column title: its name, with ⌄ (big to small) or ⌃ when the list is sorted by it (Torrents list's
 *  "Down ⌄", also the Torrents panel's Trackers and Peers tables, §19 E). */
export function SortTitle({ title, on, desc }: { title: ReactNode; on: boolean; desc?: boolean }) {
  return (
    <span className={useCellStyles().sort}>
      {title}
      {on && (desc ? <I.ChevronDown size={10} /> : <span style={{ display: "flex", transform: "rotate(180deg)" }}><I.ChevronDown size={10} /></span>)}
    </span>
  );
}

export type Tone = "accent" | "success" | "caution" | "critical" | "neutral";
const toneColor: Record<Tone, string> = { accent: tokens.colorBrandForeground1, success: c.success, caution: c.caution, critical: c.critical, neutral: c.text2 };

/** Status pill ("Downloading · 62%", "Seen again"). */
/** `shrink`: it may get narrower than its words, which then end in "…" (the full words are its tooltip). */
export function StatusLabel({ tone = "accent", children, shrink }: { tone?: Tone; children: ReactNode; shrink?: boolean }) {
  const color = toneColor[tone];
  const s = useCellStyles();
  return (
    <span
      className={shrink ? mergeClasses(s.label, s.labelShrink) : s.label}
      style={{ color, backgroundColor: `color-mix(in srgb, ${color} 16%, transparent)` }}
      title={shrink && typeof children === "string" ? children : undefined}
    >
      {shrink ? <span className={s.labelText}>{children}</span> : children}
    </span>
  );
}
