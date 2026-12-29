// Speed box in the title bar (Figma title bar "Speed box": white 6 %, 28 px, 14 px icon, 12 px text). On hover it grows
// into the frosted speed pop-up (Figma "§1 Frosted · Speed pop-up", 175034-8317; "grow like the Microsoft Store"):
// the speed and the legend, a smooth chart of the last hour (1 hour ago · peak · now), then Speed / Data used / Status.
// v1.9.9 test #6: rebuilt from the owner's Figma 44-14658 (values at EXPANDED); the clip and spring timing stay.
import { useEffect, useRef, useState } from "react";
import { makeStyles, mergeClasses, tokens } from "@fluentui/react-components";
import { AnimatePresence, motion } from "motion/react";
import { api, formatBytes, SpeedStats } from "./api";
import { c, frost } from "./theme";
import { I } from "./icons";

const COLLAPSED = { w: 104, h: 28 };
// Owner's Figma "Speed pop-up" (44-14658, v1.9.9 test #6): 40 px header, a 120 px chart, three blocks of 22 px rows
// 14 px apart, no lines between them: 40 + (120 + 4 + 14) + 3 × (14 + 4 × 22 + 3 × 2) + 12 = 514.
const EXPANDED = { w: 380, h: 514 };
// Download in the accent color, upload in WinUI's success green (approved speed pop-up).
const DOWN = tokens.colorBrandBackground;
const UP = "var(--windm-success)";

const useStyles = makeStyles({
  upNow: { display: "inline-flex", alignItems: "center", gap: "3px", color: c.text2, fontWeight: tokens.fontWeightRegular },
  slot: { position: "relative", width: `${COLLAPSED.w}px`, height: `${COLLAPSED.h}px`, flexShrink: 0 },
  // A fixed-size box (the open pop-up's size), cut down to the speed box with clip-path while closed (launch review
  // #113): opening only changes the clip, which the GPU draws, instead of springing width / height (a new layout every
  // frame) with a blur on top.
  // The clip sits on each layer, not on this box: a clip on a parent cuts the frost's blur off from the page behind it
  // (Chromium's backdrop root), and the page showed through the pop-up (owner, v1.9.5 test #4).
  card: {
    position: "absolute",
    top: 0,
    right: 0,
    zIndex: 1000,
    width: `${EXPANDED.w}px`,
    height: `${EXPANDED.h}px`,
    boxSizing: "border-box",
    // Closed, this box is still 380 × 476 over the toolbar: only its clipped content takes the pointer.
    pointerEvents: "none",
    fontVariantNumeric: "tabular-nums",
    fontSize: "12px",
    lineHeight: "16px",
  },
  layer: { position: "absolute", inset: 0, borderRadius: "12px", pointerEvents: "none", willChange: "clip-path" },
  fill: { backgroundColor: c.button },
  frost: { ...frost, boxShadow: "none" },
  shadow: { position: "absolute", top: 0, right: 0, width: `${EXPANDED.w}px`, height: `${EXPANDED.h}px`, borderRadius: "12px", boxShadow: tokens.shadow28, pointerEvents: "none", zIndex: 999 },
  content: { position: "absolute", inset: 0, overflow: "hidden", willChange: "clip-path", pointerEvents: "auto" },
  head: { display: "flex", alignItems: "center", gap: "6px", height: `${COLLAPSED.h - 2}px`, padding: "0 10px", justifyContent: "center", whiteSpace: "nowrap" },
  headOpen: { justifyContent: "flex-start", height: "40px", padding: "0 12px", fontSize: "13px", lineHeight: "18px", fontWeight: tokens.fontWeightSemibold },
  body: { padding: "0 12px 12px", width: `${EXPANDED.w}px`, boxSizing: "border-box", display: "flex", flexDirection: "column", gap: "14px" },
  legend: { display: "flex", gap: "12px", alignItems: "center", marginLeft: "auto", fontWeight: tokens.fontWeightRegular, fontSize: "12px", color: c.text2 },
  swatch: { display: "inline-block", width: "10px", height: "2px", borderRadius: "1px", marginRight: "5px", verticalAlign: "middle" },
  chart: { borderRadius: "8px", backgroundColor: c.button, overflow: "hidden" },
  axis: { display: "flex", justifyContent: "space-between", color: c.text3, fontSize: "11px", lineHeight: "14px", paddingTop: "4px" },
  // A block: rows 22 px high, 2 px apart; label 12 px secondary, values 12 px primary, right-aligned in 84 px columns.
  grid: { display: "grid", gridTemplateColumns: "1fr 84px 84px", gridAutoRows: "22px", alignItems: "center", columnGap: "16px", rowGap: "2px" },
  title: { fontWeight: tokens.fontWeightSemibold, color: c.text2 },
  label: { color: c.text2 },
  col: { textAlign: "right", fontSize: "11px", lineHeight: "14px", color: c.text3 },
  right: { textAlign: "right", color: c.text },
  lines: { display: "grid", gridAutoRows: "22px", alignItems: "center", rowGap: "2px" },
  line: { display: "flex", justifyContent: "space-between", gap: "12px", color: c.text2, "& > span:last-child": { color: c.text, textAlign: "right" } },
});

const sp = (n: number) => `${formatBytes(n)}/s`;

// Owner (FEEDBACK #95): opening and closing on hover felt jerky (a CSS size transition, the contents popping in, the
// numbers arriving after it opened). Now: the box springs open and shut (Motion, Animate UI's feel: a little bounce
// open, none closing), the numbers load as the pointer arrives, and the contents fade in with a short blur after the
// box has started to grow and fade out at once when it closes. Launch review #113: the box no longer changes its size;
// a clip opens over it (no layout per frame, no blur filter on the contents).
const OPEN = { type: "spring", stiffness: 380, damping: 32, mass: 0.9 } as const;
const CLOSE = { type: "spring", stiffness: 520, damping: 46, mass: 0.8 } as const;

/** Smooth line through the points (Catmull-Rom → cubic Bézier), like the Figma chart. */
function smooth(pts: [number, number][]) {
  if (pts.length < 2) return pts.length ? `M${pts[0][0]},${pts[0][1]}` : "";
  let d = `M${pts[0][0].toFixed(1)},${pts[0][1].toFixed(1)}`;
  for (let i = 0; i < pts.length - 1; i++) {
    const [p0, p1, p2, p3] = [pts[i - 1] ?? pts[i], pts[i], pts[i + 1], pts[i + 2] ?? pts[i + 1]];
    const c1 = [p1[0] + (p2[0] - p0[0]) / 6, p1[1] + (p2[1] - p0[1]) / 6];
    const c2 = [p2[0] - (p3[0] - p1[0]) / 6, p2[1] - (p3[1] - p1[1]) / 6];
    d += ` C${c1[0].toFixed(1)},${c1[1].toFixed(1)} ${c2[0].toFixed(1)},${c2[1].toFixed(1)} ${p2[0].toFixed(1)},${p2[1].toFixed(1)}`;
  }
  return d;
}

function Chart({ stats }: { stats: SpeedStats }) {
  const s = useStyles();
  const W = 356;
  const H = 120;
  const now = Date.now();
  const pts = stats.samples;
  const max = Math.max(1024, ...pts.map((p) => Math.max(p.down, p.up)));
  const x = (t: number) => Math.max(0, W - ((now - t) / 3_600_000) * W);
  const y = (v: number) => H - 2 - (v / max) * (H - 12);
  const down = smooth(pts.map((p) => [x(p.t), y(p.down)]));
  const up = smooth(pts.map((p) => [x(p.t), y(p.up)]));
  const area = pts.length > 1 ? `${down} L${x(pts[pts.length - 1].t).toFixed(1)},${H} L${x(pts[0].t).toFixed(1)},${H} Z` : "";
  return (
    <div>
      <div className={s.chart}>
        <svg width={W} height={H} viewBox={`0 0 ${W} ${H}`} role="img" aria-label="Download and upload speed in the last hour" style={{ display: "block", width: "100%" }} preserveAspectRatio="none">
          {area && <path d={area} fill={DOWN} opacity={0.18} />}
          <path d={down} fill="none" stroke={DOWN} strokeWidth="1.5" />
          <path d={up} fill="none" stroke={UP} strokeWidth="1.5" />
        </svg>
      </div>
      <div className={s.axis}>
        <span>1 hour ago</span>
        <span>{pts.length ? `peak ${sp(max)}` : "Collecting… (a point every 5 seconds)"}</span>
        <span>now</span>
      </div>
    </div>
  );
}

export function SpeedPanel({ speed, upSpeed = 0, showUp = upSpeed > 0, limitKbps, compact }: { speed: number; upSpeed?: number; showUp?: boolean; limitKbps: number; compact?: boolean }) {
  const s = useStyles();
  const [open, setOpen] = useState(false);
  const [stats, setStats] = useState<SpeedStats | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const enter = () => {
    window.clearTimeout(timer.current);
    if (!stats) api.speedStats().then(setStats).catch(() => {}); // ready by the time it opens
    timer.current = window.setTimeout(() => setOpen(true), 150); // not on a quick pass-over
  };
  const leave = () => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setOpen(false), 200);
  };
  useEffect(() => {
    if (!open) return;
    let alive = true;
    const load = () => api.speedStats().then((v) => alive && setStats(v)).catch(() => {});
    load();
    const id = window.setInterval(load, 1000);
    return () => {
      alive = false;
      window.clearInterval(id);
    };
  }, [open]);

  // Wider while a torrent downloads or seeds, so both speeds fit (FEEDBACK #36; v1.9.9 test #6).
  const w = compact ? 36 : showUp ? 184 : COLLAPSED.w;
  const drive = stats?.downloadDir.match(/^[A-Za-z]:\\/)?.[0] ?? stats?.downloadDir;
  const closedClip = `inset(0px 0px ${EXPANDED.h - COLLAPSED.h}px ${EXPANDED.w - w}px round 8px)`;
  const openClip = "inset(0px 0px 0px 0px round 12px)";
  const clip = { clipPath: open ? openClip : closedClip };
  const clipMove = open ? OPEN : CLOSE;
  return (
    <div className={s.slot} style={{ width: w }} onMouseEnter={enter} onMouseLeave={leave} title={compact ? sp(speed) + (showUp ? ` · up ${sp(upSpeed)}` : "") : undefined}>
      {/* The shadow can't sit on the clipped box (the clip would cut it): it fades in once the box is nearly open. */}
      <motion.div className={s.shadow} initial={false} animate={{ opacity: open ? 1 : 0 }} transition={open ? { delay: 0.14, duration: 0.16 } : { duration: 0.06 }} />
      <div className={s.card} role="group" aria-label="Download speed">
        <motion.div className={mergeClasses(s.layer, s.fill)} initial={false} style={{ clipPath: closedClip }} animate={{ opacity: open ? 0 : 1, ...clip }} transition={{ opacity: { duration: 0.12 }, clipPath: clipMove }} />
        {/* Hidden (not only transparent) once closed, so its large background blur isn't redrawn under the title bar. */}
        <motion.div
          className={mergeClasses(s.layer, s.frost)}
          initial={{ opacity: 0, visibility: "hidden", clipPath: closedClip }}
          animate={open ? { opacity: 1, visibility: "visible", ...clip } : { opacity: 0, ...clip, transitionEnd: { visibility: "hidden" } }}
          transition={{ duration: open ? 0.12 : 0.18, clipPath: clipMove }}
        />
        <motion.div className={s.content} initial={false} style={{ clipPath: closedClip }} animate={clip} transition={clipMove}>
        <div className={mergeClasses(s.head, open && s.headOpen)} style={open ? undefined : { marginLeft: EXPANDED.w - w, marginTop: 1, width: w, boxSizing: "border-box" }}>
          <I.Speed size={16} />
          {(!compact || open) && <span>{sp(speed)}</span>}
          {(!compact || open) && showUp && (
            <span className={s.upNow} title="Upload speed (torrents)">
              <I.Upload size={14} />
              {sp(upSpeed)}
            </span>
          )}
          <AnimatePresence>
          {open && (
            <motion.span className={s.legend} initial={{ opacity: 0 }} animate={{ opacity: 1, transition: { delay: 0.08, duration: 0.18 } }} exit={{ opacity: 0, transition: { duration: 0.08 } }}>
              <span>
                <span className={s.swatch} style={{ background: DOWN }} />
                Download
              </span>
              <span>
                <span className={s.swatch} style={{ background: UP }} />
                Upload
              </span>
            </motion.span>
          )}
          </AnimatePresence>
        </div>
        <AnimatePresence>
        {open && (
        <motion.div
          className={s.body}
          initial={{ opacity: 0, y: -6 }}
          animate={{ opacity: 1, y: 0, transition: { delay: 0.06, duration: 0.22, ease: "easeOut" } }}
          exit={{ opacity: 0, transition: { duration: 0.08 } }}
        >
          {stats && (
            <>
              <Chart stats={stats} />
              <div className={s.grid}>
                <span className={s.title}>Speed</span>
                <span className={s.col}>Download</span>
                <span className={s.col}>Upload</span>
                <span className={s.label}>Now</span>
                <span className={s.right}>{sp(stats.downNow)}</span>
                <span className={s.right}>{sp(stats.upNow)}</span>
                <span className={s.label}>Peak (1 h)</span>
                <span className={s.right}>{sp(stats.peakDown)}</span>
                <span className={s.right}>{sp(stats.peakUp)}</span>
                <span className={s.label}>Average (1 h)</span>
                <span className={s.right}>{sp(stats.avgDown)}</span>
                <span className={s.right}>{sp(stats.avgUp)}</span>
              </div>
              <div className={s.grid}>
                <span className={s.title} style={{ gridColumn: "1 / -1" }}>Data used</span>
                <span className={s.label}>Today</span>
                <span className={s.right}>{formatBytes(stats.todayDown)}</span>
                <span className={s.right}>{formatBytes(stats.todayUp)}</span>
                <span className={s.label}>This week</span>
                <span className={s.right}>{formatBytes(stats.weekDown)}</span>
                <span className={s.right}>{formatBytes(stats.weekUp)}</span>
                <span className={s.label}>This month</span>
                <span className={s.right}>{formatBytes(stats.monthDown)}</span>
                <span className={s.right}>{formatBytes(stats.monthUp)}</span>
              </div>
              <div className={s.lines}>
                <span className={s.title}>Status</span>
                <div className={s.line}>
                  <span>Running</span>
                  <span>
                    {stats.downloadsRunning} {stats.downloadsRunning === 1 ? "download" : "downloads"} · {stats.torrentsRunning} {stats.torrentsRunning === 1 ? "torrent" : "torrents"} · {stats.connections} connections
                  </span>
                </div>
                <div className={s.line}>
                  <span>Speed limit</span>
                  {/* The engine's limit in use now (S-17: the settings' own said the normal limit while the scheduled
                      slower speed was used); the settings' number only until the engine answers. */}
                  <span>{(stats.limitKbps ?? limitKbps) > 0 ? `${(stats.limitKbps ?? limitKbps).toLocaleString()} KB/s` : "Off"}</span>
                </div>
                <div className={s.line}>
                  <span>Free space ({drive})</span>
                  <span>{stats.freeSpace != null ? formatBytes(stats.freeSpace) : "—"}</span>
                </div>
              </div>
            </>
          )}
        </motion.div>
        )}
        </AnimatePresence>
        </motion.div>
      </div>
    </div>
  );
}
