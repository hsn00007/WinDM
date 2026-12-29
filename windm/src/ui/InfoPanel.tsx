// v2 Info panel (Figma "Info panel"): icon + name + status label + buttons on top, then equal groups of grey label /
// value rows. White 3 % surface with a divider on top.
import { makeStyles, tokens } from "@fluentui/react-components";
import { motion, useMotionValue, useSpring } from "motion/react";
import { useEffect, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { c, uiZoom } from "../theme";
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
  // 1.05 (narrow window): when name + buttons don't fit on one row, the buttons go to a second row (right-aligned)
  // instead of pushing the name out and the last buttons past the window's edge; a wide window looks as before.
  head: { display: "flex", alignItems: "center", gap: "10px", minWidth: 0, flexWrap: "wrap", rowGap: "8px" },
  headMain: { display: "flex", alignItems: "center", gap: "10px", minWidth: 0, flex: "1 1 200px" },
  title: { fontSize: "14px", lineHeight: "20px", fontWeight: tokens.fontWeightSemibold, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", minWidth: 0 },
  actions: { marginLeft: "auto", display: "flex", gap: "10px", flexShrink: 0, flexWrap: "wrap", justifyContent: "flex-end", rowGap: "8px", maxWidth: "100%" },
  // T-7 (owner, 2026-12-29: the split from what each group needs). Measured in the app (2026-12-29, 1536 px wide
  // window, 1264 px for the groups): the first two groups need at most ~245 px (label + gap + widest value: torrent
  // Peers "↓ 12.3 MB/s · ↑ 1.23 MB/s" 96 + 8 + 140; Downloader Progress 84 + 8 + 110; several picked: Size 84 + 8 +
  // 146), the third far more (info hash 96 + 8 + 272 = 376, then the save path, 540-630 px, which wraps). So the
  // groups share the row 25 % / 25 % / 50 % (40 px apart), the first two at least 250 px so they never get tight, the
  // third at least 380 px; when they don't fit side by side they go onto more rows (a narrow window stacks them).
  groups: { display: "flex", flexWrap: "wrap", columnGap: "40px", rowGap: "12px" },
  group: { display: "flex", flexDirection: "column", gap: "4px", flex: "1 1 0", minWidth: "min(250px, 100%)", ":last-child": { flexGrow: 2, minWidth: "min(380px, 100%)" } },
  groupTitle: { fontWeight: tokens.fontWeightSemibold, fontSize: "12px", lineHeight: "16px", color: c.text2 },
  row: { display: "flex", gap: "8px", minWidth: 0 },
  label: { width: "84px", flexShrink: 0, color: c.text3, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  // 2.06 (owner, 2026-12-27): a long value wraps onto more lines (a path or link without spaces breaks anywhere)
  // instead of ending in "…" at the group's edge.
  value: { flex: 1, minWidth: 0, whiteSpace: "normal", overflowWrap: "anywhere" },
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
  // Heights are kept in Normal-size pixels. 8.03 (owner, 2026-12-27): at Settings › Size Larger / Large the page is
  // zoomed (WebView2), so the panel is drawn `k` times as tall in page pixels: it keeps its share of the window and its
  // bigger text scrolls inside, instead of the panel growing and leaving the list one row.
  const k = 1 / uiZoom();
  const P = PANEL_HEIGHT * k, minH = MIN_H * k, maxH = MAX_H * k, foldAt = FOLD_AT * k;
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
  const target = useMotionValue(folded ? 59 : height * k);
  const shown = useSpring(target, SPRING);
  // The real folded height is known once the heading is drawn; a folded panel starts there without animating.
  useLayoutEffect(() => {
    if (folded) {
      target.jump(foldedHeight());
      shown.jump(foldedHeight());
    }
  }, []);
  // The Size setting changed while the panel is open: it takes its new height.
  useEffect(() => {
    if (!folded) target.set(height * k);
  }, [k]);
  const fold = () => {
    target.set(folded ? height * k : foldedHeight());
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
      if (Math.abs(raw - P) <= DETENT) v = P + (raw - P) * 0.25; // soft stop
      else if (raw > maxH) v = maxH + Math.min(24, (raw - maxH) * 0.25); // gives a little past the top limit
      else if (raw < minH && raw >= foldAt) v = minH - (minH - raw) * 0.4; // resists before it folds
      else if (raw < foldAt) v = Math.max(low, raw); // folding: follows the pointer down to the heading row
      target.set(v);
      setFoldedState(raw < foldAt);
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
      const f = raw < foldAt;
      const h = Math.abs(raw - P) <= DETENT ? P : Math.min(maxH, Math.max(minH, Math.round(raw)));
      setFolded(f);
      target.set(f ? low : h); // settles on the stop / the limit with the spring
      if (f) return;
      setHeight(h / k);
      try {
        localStorage.setItem(HEIGHT_KEY, String(Math.round(h / k)));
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
    target.set(P);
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
            <div className={s.headMain}>
              {icon}
              <span className={s.title}>{title}</span>
              {status}
            </div>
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
