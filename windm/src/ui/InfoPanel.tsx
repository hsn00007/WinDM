// v2 Info panel (Figma "Info panel"): icon + name + status label + buttons on top, then equal groups of grey label /
// value rows. White 3 % surface with a divider on top.
import { makeStyles, tokens } from "@fluentui/react-components";
import { motion, useMotionValue, useSpring } from "motion/react";
import { useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { c } from "../theme";
import { I } from "../icons";
import { Button } from "./Button";

const COLLAPSED_KEY = "windm-info-collapsed";
const HEIGHT_KEY = "windm-info-height";
// Owner (v1.8 test #59): every info panel is as tall as the torrent Speed tab (298 px, measured in the app), so it no
// longer jumps between downloads and tabs. Drag its top edge from -25 % to +25 %, with a stop at 298; dragging more
// than 25 % down folds it to its heading row.
export const PANEL_HEIGHT = 298;
const MIN_H = Math.round(PANEL_HEIGHT * 0.75);
const MAX_H = Math.round(PANEL_HEIGHT * 1.25);
// Owner (FEEDBACK #87): the drag must be really smooth with only a subtle stop at the default height. The height is a
// spring (Motion) that follows the pointer, so nothing jumps: near 298 the panel moves slower (a soft detent instead of
// a hard snap), past the limits it gives a little (rubber band) and settles back on release, and folding / unfolding
// animates down to the heading row instead of cutting to it.
const DETENT = 12; // px around the default where the panel moves at a fraction of the pointer's speed
const FOLD_AT = MIN_H - 24; // dragged this far down: folded
const SPRING = { stiffness: 700, damping: 52, mass: 0.5 };
const PAD = 12 + 14 + 1; // root padding top + bottom + the top border
const readHeight = () => {
  try {
    const h = Number(localStorage.getItem(HEIGHT_KEY));
    return h >= MIN_H && h <= MAX_H ? h : PANEL_HEIGHT;
  } catch {
    return PANEL_HEIGHT;
  }
};
const readCollapsed = () => {
  try {
    return localStorage.getItem(COLLAPSED_KEY) === "1";
  } catch {
    return false;
  }
};

const useStyles = makeStyles({
  root: {
    position: "relative",
    boxSizing: "border-box",
    flexShrink: 0,
    backgroundColor: c.infoPanel,
    borderTop: `1px solid ${c.divider}`,
    margin: "0 -12px",
    overflow: "hidden",
    padding: "12px 16px 14px",
    display: "flex",
    flexDirection: "column",
    gap: "12px",
    fontSize: "13px",
    lineHeight: "18px",
  },
  // Figma "Info panel" (175033-8418): heading row gap 10, 20 px icon, 14 px semibold name, pill, buttons on the right
  head: { display: "flex", alignItems: "center", gap: "10px", minWidth: 0 },
  title: { fontSize: "14px", lineHeight: "20px", fontWeight: tokens.fontWeightSemibold, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", minWidth: 0 },
  actions: { marginLeft: "auto", display: "flex", gap: "10px", flexShrink: 0 },
  // three groups, 300 px each, 40 px apart; label column 84 px
  groups: { display: "flex", flexWrap: "wrap", columnGap: "40px", rowGap: "12px" },
  group: { display: "flex", flexDirection: "column", gap: "4px", flex: "0 1 300px", minWidth: "200px" },
  groupTitle: { fontWeight: tokens.fontWeightSemibold, fontSize: "12px", lineHeight: "16px", color: c.text2 },
  row: { display: "flex", gap: "8px", minWidth: 0 },
  label: { width: "84px", flexShrink: 0, color: c.text3, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  value: { flex: 1, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", minWidth: 0 },
  inner: { display: "flex", flexDirection: "column", gap: "12px", minWidth: 0, minHeight: 0, flex: 1 },
  // What's under the heading scrolls inside the fixed height.
  scroll: { display: "flex", flexDirection: "column", gap: "12px", minHeight: 0, flex: 1, overflowY: "auto", overflowX: "hidden" },
  // The top edge is the drag handle (8 px tall, centred on the line); the line shows stronger while hovered.
  grip: {
    position: "absolute",
    top: "-5px",
    left: 0,
    right: 0,
    height: "9px",
    zIndex: 1,
    cursor: "row-resize",
    "::after": { content: '""', position: "absolute", left: 0, right: 0, top: "4px", height: "1px", backgroundColor: "transparent", transitionProperty: "background-color", transitionDuration: tokens.durationFaster },
    ":hover::after": { backgroundColor: c.text3 },
  },
  empty: { color: c.text2 },
});

export interface InfoGroup {
  title: string;
  rows: [string, ReactNode][];
}

/** `motionKey`: when it changes (another download clicked), the content fades in (Motion). */
/** `body`: content under the heading instead of / before the groups (Torrents tabs); `labelWidth`: Torrents 96 px. */
/** `noFold`: no fold arrow (several rows picked, FEEDBACK #91). */
export function InfoPanel({ icon, title, status, actions, groups, body, labelWidth, empty, motionKey, noFold }: { icon?: ReactNode; title?: ReactNode; status?: ReactNode; actions?: ReactNode; groups?: InfoGroup[]; body?: ReactNode; labelWidth?: number; empty?: ReactNode; motionKey?: string; noFold?: boolean }) {
  const s = useStyles();
  // Owner (FEEDBACK #25): a chevron folds the panel to its heading row; remembered.
  const [folded, setFoldedState] = useState(readCollapsed);
  const [height, setHeight] = useState(readHeight);
  const setFolded = (f: boolean) => {
    setFoldedState(f);
    try {
      localStorage.setItem(COLLAPSED_KEY, f ? "1" : "0");
    } catch {
      /* not kept */
    }
  };
  const headRef = useRef<HTMLDivElement>(null);
  const emptyRef = useRef<HTMLSpanElement>(null);
  const foldedHeight = () => (headRef.current?.offsetHeight ?? emptyRef.current?.offsetHeight ?? 32) + PAD;
  // `target` is where the panel should be; `shown` springs after it (what's drawn).
  const target = useMotionValue(folded ? 59 : height);
  const shown = useSpring(target, SPRING);
  // The real folded height is known once the heading is drawn; a folded panel starts there without animating.
  useLayoutEffect(() => {
    if (folded) {
      target.jump(foldedHeight());
      shown.jump(foldedHeight());
    }
  }, []);
  const fold = () => {
    target.set(folded ? height : foldedHeight());
    setFolded(!folded);
  };
  const drag = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    try {
      e.currentTarget.setPointerCapture(e.pointerId); // keeps the drag when the pointer leaves the thin edge
    } catch {
      /* window listeners below still follow it */
    }
    const startY = e.clientY;
    const start = folded ? foldedHeight() : shown.get();
    const low = foldedHeight();
    let raw = start;
    const move = (ev: PointerEvent) => {
      raw = start + (startY - ev.clientY);
      let v = raw;
      if (Math.abs(raw - PANEL_HEIGHT) <= DETENT) v = PANEL_HEIGHT + (raw - PANEL_HEIGHT) * 0.25; // soft stop
      else if (raw > MAX_H) v = MAX_H + Math.min(24, (raw - MAX_H) * 0.25); // gives a little past the top limit
      else if (raw < MIN_H && raw >= FOLD_AT) v = MIN_H - (MIN_H - raw) * 0.4; // resists before it folds
      else if (raw < FOLD_AT) v = Math.max(low, raw); // folding: follows the pointer down to the heading row
      target.set(v);
      setFoldedState(raw < FOLD_AT);
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
      const f = raw < FOLD_AT;
      const h = Math.abs(raw - PANEL_HEIGHT) <= DETENT ? PANEL_HEIGHT : Math.min(MAX_H, Math.max(MIN_H, Math.round(raw)));
      setFolded(f);
      target.set(f ? low : h); // settles on the stop / the limit with the spring
      if (f) return;
      setHeight(h);
      try {
        localStorage.setItem(HEIGHT_KEY, String(h));
      } catch {
        /* not kept */
      }
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  };
  const reset = () => {
    setHeight(PANEL_HEIGHT);
    setFolded(false);
    target.set(PANEL_HEIGHT);
    try {
      localStorage.removeItem(HEIGHT_KEY);
    } catch {
      /* not kept */
    }
  };
  return (
    // data-no-box: a click on the panel's empty space is not "empty space" for the table, so the row stays picked
    // (FEEDBACK #166).
    <motion.section className={s.root} aria-label="Information" style={{ height: shown }} data-no-box="">
      <div className={s.grip} role="separator" aria-orientation="horizontal" aria-label="Resize the information panel" onPointerDown={drag} onDoubleClick={reset} />
      {groups || body ? (
        <motion.div key={motionKey} className={s.inner} initial={{ opacity: 0, y: 3 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.18, ease: "easeOut" }}>
          <div ref={headRef} className={s.head}>
            {icon}
            <span className={s.title}>{title}</span>
            {status}
            <div className={s.actions}>
              {actions}
              {!noFold && <Button look="icon" label={folded ? "Show details" : "Hide details"} aria-expanded={!folded} icon={folded ? <I.ChevronUp size={16} /> : <I.ChevronDown size={16} />} onClick={fold} />}
            </div>
          </div>
          {/* Stays drawn while folded so folding can animate; the panel's edge clips it. */}
          <div className={s.scroll} aria-hidden={folded || undefined} inert={folded || undefined}>
          {body}
          {groups && <div className={s.groups}>
            {groups.map((g) => (
              <div key={g.title} className={s.group}>
                <span className={s.groupTitle}>{g.title}</span>
                {g.rows.map(([k, v]) => (
                  <div key={k} className={s.row}>
                    <span className={s.label} style={labelWidth ? { width: labelWidth } : undefined}>
                      {k}
                    </span>
                    <span className={s.value} title={typeof v === "string" ? v : undefined}>
                      {v}
                    </span>
                  </div>
                ))}
              </div>
            ))}
          </div>}
          </div>
        </motion.div>
      ) : (
        <span ref={emptyRef} className={s.empty}>{empty}</span>
      )}
    </motion.section>
  );
}
