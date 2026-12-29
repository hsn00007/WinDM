// The download window (v2, Figma "WinDM v2.2 – Download flow": simple top with details shown / hidden,
// Speed and When done flyouts, "Download complete"; "§11" paused / failed with copy + Change). A real window of its
// own: Close / Cancel close only the window, the download stays in the list (owner, FEEDBACK #8).
import { useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { emit, listen } from "@tauri-apps/api/event";
import { makeStyles, mergeClasses, tokens } from "@fluentui/react-components";
import { Checkbox, Switch } from "./ui/Toggles";
import { api, closeFlyoutsOnPress, formatBytes, hostOf, normalizeUrl, onFlyoutHidden, Segments, Settings, Task, TaskOptions, timeLeft, TorrentFile } from "./api";
import { I } from "./icons";
import { Button } from "./ui/Button";
import { Field } from "./ui/Field";
import { SpeedField } from "./settings";
import { Grow } from "./ui/Card";
import { DetailRow, DetailsCard, useQuiet, WindowBody, WindowFooter } from "./ui/Window";
import { Shine } from "@animate-ui/react/primitives/effects/shine";
import { NameIcon } from "./fileicon";
import { c, uiZoom } from "./theme";
import { PreSpeed, readPreSpeed, SPEED_WIDTH, writePreSpeed } from "./startfooter";
import { bySystem } from "./platform";

const useStyles = makeStyles({
  progress: { display: "flex", flexDirection: "column", gap: "8px" },
  title: { display: "flex", alignItems: "center", gap: "12px", fontSize: "14px", lineHeight: "20px", fontWeight: 600, whiteSpace: "nowrap" },
  name: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", color: c.text },
  pieces: { display: "flex", gap: "3px", height: "6px" },
  piece: { flex: 1, minWidth: 0, borderRadius: "3px", overflow: "hidden", backgroundColor: c.divider, position: "relative" },
  fill: { position: "absolute", top: 0, bottom: 0, left: 0 },
  amount: { display: "flex", gap: "8px", fontSize: "13px", lineHeight: "18px", color: c.text3, whiteSpace: "nowrap", fontVariantNumeric: "tabular-nums" },
  flyout: { borderRadius: "10px" },
  speed: { width: `${SPEED_WIDTH}px`, boxSizing: "border-box", padding: "12px 14px", display: "flex", flexDirection: "column", gap: "10px", fontSize: "13px", lineHeight: "18px" },
  flyRow: { display: "flex", alignItems: "center", gap: "8px" },
  // T-8 (owner, 2026-12-29): in the row menu's Speed limit dialog the dialog's own padding is the box's edge: every row
  // starts at the title's left edge, the checkbox lines up with the labels, and nothing adds a band above Done.
  speedDialog: { width: "100%", padding: 0, gap: "12px" },
  dialogCheck: { alignSelf: "flex-start", color: c.text2 },
  when: { width: "270px", boxSizing: "border-box", padding: "4px", display: "flex", flexDirection: "column" },
  whenHead: { padding: "6px 10px 4px", fontSize: "12px", lineHeight: "16px", color: c.text3 },
  option: { height: "30px", paddingInline: "10px", borderRadius: "8px", display: "flex", alignItems: "center", ":hover": { backgroundColor: c.hover } },
  checkLabel: { fontSize: "13px", lineHeight: "18px", paddingBlock: 0, paddingInlineEnd: 0, paddingInlineStart: "10px", color: c.text },
  checkIndicator: { margin: 0, alignSelf: "center" },
  open: { backgroundColor: c.segmentOn },
  result: { display: "flex", alignItems: "center", gap: "10px" },
  resultTitle: { fontSize: "14px", lineHeight: "20px", fontWeight: 600, color: c.text },
  resultSub: { fontSize: "13px", lineHeight: "18px", color: c.text3 },
  // Download complete heading (Figma 23:12807): icon 32, name 14/20 semibold, line 12/16 secondary, 100% at the right.
  doneHead: { display: "flex", alignItems: "center", gap: "12px", minWidth: 0 },
  doneText: { flex: 1, minWidth: 0, display: "flex", flexDirection: "column", gap: "2px", "& > span": { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } },
  doneSub: { fontSize: "12px", lineHeight: "16px", color: c.text2 },
  change: { fontSize: "12px", lineHeight: "16px" },
  // Torrent window: the files with their own progress (scrolls when there are many).
  files: { display: "flex", flexDirection: "column", gap: "4px", maxHeight: "132px", overflowY: "auto", width: "100%" },
  fileRow: { display: "flex", alignItems: "center", gap: "8px", minWidth: 0 },
  fileName: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  fileBar: { position: "relative", width: "72px", height: "4px", borderRadius: "2px", overflow: "hidden", backgroundColor: c.divider, flexShrink: 0 },
  fileSize: { width: "64px", textAlign: "right", color: c.text3, flexShrink: 0, fontVariantNumeric: "tabular-nums" },
});

const SPEED_MIN = 8; // KB/s, the box's own limits
const SPEED_MAX = 1024 * 1024;

/** The Speed flyout's content (Figma 175012-4758): limit switch, maximum, the app limit (#56), remember for the site.
 * Shown in a window of its own under the Speed button (smallwindow.tsx, kind "speed"; "prespeed" before the download
 * exists, from a start window's footer). */
function SpeedControls({
  on,
  limit,
  remember,
  host,
  appLimitKbps,
  onOn,
  onLimit,
  onRemember,
  inDialog,
}: {
  inDialog?: boolean;
  on: boolean;
  limit: number;
  remember: boolean;
  host: string;
  appLimitKbps: number;
  onOn: (on: boolean) => void;
  onLimit: (v: number) => void;
  onRemember: (v: boolean) => void;
}) {
  const s = useStyles();
  // T-9: KB/s | MB/s are two buttons in the row, so nothing hangs under the box and the flyout never grows (the
  // 3.03 / phase C growing for a drop-down list is gone).
  return (
    <div className={mergeClasses(s.speed, inDialog && s.speedDialog)}>
      <div className={s.flyRow}>
        <span style={{ flex: 1 }}>Limit this download</span>
        <Switch checked={on} onChange={(_, d) => onOn(!!d.checked)} aria-label="Limit this download" />
      </div>
      <div className={s.flyRow}>
        <span style={{ flex: 1, color: c.text3 }}>Maximum</span>
        {/* 3.03 (owner, 2026-12-27): the KB/s or MB/s box of Settings › Speed (its unit is remembered for the flyout);
            a typed number keeps to the limits (fix 3.01) and a comma is a decimal point (6.10). */}
        <SpeedField id="flyout" kbps={limit} min={SPEED_MIN} max={SPEED_MAX} onChange={onLimit} unitButtons />
      </div>
      {/* The app limit covers all downloads together, so the lower one is used (owner, v1.8 test #56). */}
      {appLimitKbps > 0 && (
        <span style={{ color: c.text3 }}>
          App limit: {appLimitKbps} KB/s.{on && limit > appLimitKbps ? " The lower one is used." : ""}
        </span>
      )}
      {/* No site yet (an empty Add window): nothing to remember it for (S-14: it said "Remember for" alone). */}
      {host && inDialog && (
        <Checkbox className={s.dialogCheck} label={`Remember for ${host}`} checked={remember} onChange={(_, d) => onRemember(!!d.checked)} />
      )}
      {host && !inDialog && (
        <Checkbox
          className={s.option}
          style={{ height: "auto", padding: 0 }}
          indicator={{ className: s.checkIndicator }}
          label={{ className: s.checkLabel, style: { paddingInlineStart: 8, color: c.text2 }, children: `Remember for ${host}` }}
          checked={remember}
          onChange={(_, d) => onRemember(!!d.checked)}
        />
      )}
    </div>
  );
}

export function SpeedFlyout({ task, appLimitKbps, siteLimits }: { task: Task; appLimitKbps: number; siteLimits?: Record<string, number> }) {
  const [limit, setLimit] = useState(task.speedLimitKbps || 512);
  // Ticked when the site's limit is already remembered (fix 18); the key is the engine's `host_of` (lowercase host).
  const [remember, setRemember] = useState(() => {
    try {
      return !!siteLimits?.[new URL(task.url).hostname.toLowerCase()];
    } catch {
      return false;
    }
  });
  const options = (change: Partial<TaskOptions>) => {
    const o: TaskOptions = {
      speedLimitKbps: task.speedLimitKbps,
      openWhenDone: task.openWhenDone,
      revealWhenDone: task.revealWhenDone,
      shutdownWhenDone: task.shutdownWhenDone,
      ...change,
    };
    // Fix 18: a ticked box saves the new limit; only unticking it forgets the site's limit, nothing else does.
    if (o.rememberForSite === undefined && remember && o.speedLimitKbps > 0) o.rememberForSite = true;
    return api.setTaskOptions(task.id, o);
  };
  return (
    <SpeedControls
      on={!!task.speedLimitKbps}
      limit={limit}
      remember={remember}
      host={hostOf(task.url) ?? ""}
      appLimitKbps={appLimitKbps}
      onOn={(on) => options({ speedLimitKbps: on ? limit : 0 })}
      onLimit={(v) => {
        setLimit(v);
        if (task.speedLimitKbps) options({ speedLimitKbps: v });
      }}
      onRemember={(v) => {
        setRemember(v);
        options({ rememberForSite: v });
      }}
    />
  );
}

/** 2.08 (owner, 2026-12-27): the row menu's Speed limit, with the Speed box's choices (Limit this download, Maximum in
 *  KB/s or MB/s, Remember for the site), for one or several selected downloads (torrents left out: their engine limits
 *  all torrents together). `tasks` are the live rows, so the box follows what the engine saved. */
export function RowSpeed({ tasks }: { tasks: Task[] }) {
  const [app, setApp] = useState<{ limit: number; sites: Record<string, number> }>({ limit: 0, sites: {} });
  useEffect(() => {
    api
      .getState()
      .then((st) => setApp({ limit: st.settings.speedLimitKbps, sites: st.settings.siteLimits ?? {} }))
      .catch(() => {});
  }, []);
  const files = tasks.filter((t) => t.kind !== "torrent");
  const hosts = [...new Set(files.map((t) => hostOf(t.url) ?? ""))];
  const host = hosts.length === 1 ? hosts[0] : ""; // one site: it can be remembered for it
  const on = files.length > 0 && files.every((t) => t.speedLimitKbps > 0);
  const [limit, setLimit] = useState(() => files.find((t) => t.speedLimitKbps)?.speedLimitKbps || 512);
  const [remember, setRemember] = useState(() => !!host && !!app.sites[host.toLowerCase()]);
  useEffect(() => {
    if (host && app.sites[host.toLowerCase()]) setRemember(true);
  }, [host, app.sites]);
  const set = (change: Partial<TaskOptions>) =>
    files.forEach((t) => {
      const o: TaskOptions = { speedLimitKbps: t.speedLimitKbps, openWhenDone: t.openWhenDone, revealWhenDone: t.revealWhenDone, shutdownWhenDone: t.shutdownWhenDone, ...change };
      if (o.rememberForSite === undefined && remember && host && o.speedLimitKbps > 0) o.rememberForSite = true;
      api.setTaskOptions(t.id, o).catch(() => {});
    });
  return (
    <SpeedControls
      inDialog
      on={on}
      limit={limit}
      remember={remember}
      host={host}
      appLimitKbps={app.limit}
      onOn={(v) => set({ speedLimitKbps: v ? limit : 0 })}
      onLimit={(v) => {
        setLimit(v);
        if (on) set({ speedLimitKbps: v });
      }}
      onRemember={(v) => {
        setRemember(v);
        set({ rememberForSite: v });
      }}
    />
  );
}

/** Speed ▾ of a start window (pop-ups plan part 2): the same flyout before the download exists. The choice is kept
 * under the start window's id and applied when the download is added (`startfooter.tsx`). */
export function PreSpeedFlyout({ id, appLimitKbps }: { id: string; appLimitKbps: number }) {
  const [v, setV] = useState<PreSpeed>(() => ({ on: false, limit: 512, remember: false, host: "", ...readPreSpeed(id) }));
  // Built before the start window wrote its site (2026-11-28): follow what it writes.
  useEffect(() => {
    const sync = () => setV((old) => ({ ...old, ...readPreSpeed(id) }));
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
  }, [id]);
  const set = (change: Partial<PreSpeed>) =>
    setV((old) => {
      const next = { ...old, ...change };
      writePreSpeed(id, next);
      return next;
    });
  return (
    <SpeedControls
      on={v.on}
      limit={v.limit}
      remember={v.remember}
      host={v.host}
      appLimitKbps={appLimitKbps}
      onOn={(on) => set({ on })}
      onLimit={(limit) => set({ limit })}
      onRemember={(remember) => set({ remember })}
    />
  );
}

const WHEN_WIDTH = 270;
const WHEN_HEIGHT = 4 + 26 + 4 * 30 + 4; // heading + four options
/** "Close this window" is the download window's own choice; the flyout (another window) sets it here. */
const closeKey = (id: string) => `windm-close-when-done-${id}`;
/** Fix I-4 (part B): the flyout also says it with an event. Its localStorage write reached the download window only
 *  after the flyout hid: with When done left open, a finished torrent showed Download complete instead of closing. */
const CLOSE_EVENT = "windm-close-when-done";
const closeNow = new Map<string, boolean>();
const readClose = (id: string) => {
  const said = closeNow.get(id);
  if (said !== undefined) return said;
  try {
    return localStorage.getItem(closeKey(id)) === "1";
  } catch {
    return false;
  }
};
/** "Close this window" as the flyout sets it, followed live (storage and the flyout's event). */
function useCloseWhenDone(id: string) {
  const [on, setOn] = useState(() => readClose(id));
  useEffect(() => {
    const sync = (e: StorageEvent) => e.key === closeKey(id) && setOn(e.newValue === "1");
    window.addEventListener("storage", sync);
    const un = listen<{ id: string; on: boolean }>(CLOSE_EVENT, (e) => {
      if (e.payload.id !== id) return;
      closeNow.set(id, e.payload.on);
      setOn(e.payload.on);
    });
    return () => {
      window.removeEventListener("storage", sync);
      un.then((f) => f());
    };
  }, [id]);
  return on;
}

/** The When done flyout's content (Figma "When done"), in a window of its own under its button like Speed
 * (owner, v1.9.2, FEEDBACK #102: it sat inside the window). */
export function WhenDoneFlyout({ task }: { task: Task }) {
  const s = useStyles();
  const [closeWhenDone, setCloseWhenDone] = useState(() => readClose(task.id));
  const options = (change: Partial<TaskOptions>) =>
    api.setTaskOptions(task.id, {
      speedLimitKbps: task.speedLimitKbps,
      openWhenDone: task.openWhenDone,
      revealWhenDone: task.revealWhenDone,
      shutdownWhenDone: task.shutdownWhenDone,
      ...change,
    });
  const setClose = (v: boolean) => {
    setCloseWhenDone(v);
    try {
      localStorage.setItem(closeKey(task.id), v ? "1" : "0");
    } catch {
      /* this window only */
    }
    emit(CLOSE_EVENT, { id: task.id, on: v }).catch(() => {});
  };
  return (
    <div className={s.when}>
      <span className={s.whenHead}>When this download finishes</span>
      {(
        [
          ["Open the file", task.openWhenDone, (v: boolean) => options({ openWhenDone: v })],
          [bySystem("Show it in File Explorer", "Show it in the file manager"), task.revealWhenDone, (v: boolean) => options({ revealWhenDone: v })],
          ["Close this window", closeWhenDone, setClose],
          ["Shut down the PC (60 s to cancel)", task.shutdownWhenDone, (v: boolean) => options({ shutdownWhenDone: v })],
        ] as const
      ).map(([label, on, set]) => (
        <Checkbox key={label} className={s.option} label={{ className: s.checkLabel, children: label }} checked={on} onChange={(_, d) => set(!!d.checked)} />
      ))}
    </div>
  );
}

/** Fix 4.02: the folder a torrent is saved in. Its path is `<that folder>\<torrent name>`, but the torrent library writes
 *  a torrent of several files straight into the folder (no folder of the torrent's name), so the path itself may not
 *  exist; the torrent panel's "Save path" is this same folder. */
const torrentFolder = (t: Task) => t.path.replace(/[\\/][^\\/]*$/, "");

const pctOf = (t: Task) => (t.status === "completed" ? 1 : t.total ? Math.min(1, t.downloaded / t.total) : 0);

function stateText(t: Task, connections: number) {
  const conn = connections > 1 ? ` · ${connections} connections` : "";
  switch (t.status) {
    case "downloading":
      // A stage other than "Connecting" says more ("Waiting for the network…", "The file changed…", FEEDBACK #45, #46).
      if (t.stage && t.stage !== "Connecting" && t.stage !== "Downloading") return t.stage;
      return (t.kind === "file" ? (t.downloaded ? "Receiving data" : "Connecting…") : t.stage || "Downloading") + conn;
    case "queued":
      return "Waiting in the queue";
    case "paused":
      // Fix 3.16: no connection works while it's stopped; the resume file still holds the count from before Stop
      // (`DownloadState.active`, "only shown while downloading").
      return "Paused";
    case "failed":
      return `Failed: ${t.error ?? "unknown error"}`;
    default:
      return t.status;
  }
}

/** The smallest piece a connection gets (`DownloadOptions::min_segment_size`, 2 MB): a small file uses fewer
 *  connections, so it shows fewer dashes. */
const MIN_PIECE = 2 * 1024 * 1024;

/** How many dashes the bar has: the connections the download was set to, as many as its first pieces (the engine's
 *  `plan_segments`). Fixed while it runs: a connection taking over half of another piece adds no dash (§19 C). */
export const dashCount = (connections: number, total: number) => Math.max(1, Math.min(Math.max(1, connections), Math.floor(total / MIN_PIECE)));

/** How full each of `n` equal parts of the file is (0..1), from the downloaded bytes of every piece (each piece's
 *  bytes run from its start). Bytes only ever add, so a dash never empties (owner, 2026-12-19: "always 8, fill in"). */
export function dashFills(segs: { start: number; end: number; downloaded: number }[], total: number, n: number): number[] {
  const size = total / n;
  const fills = new Array<number>(n).fill(0);
  for (const g of segs) {
    let [from, to] = [g.start, g.start + Math.min(g.downloaded, g.end - g.start + 1)];
    while (from < to) {
      const i = Math.min(n - 1, Math.floor(from / size));
      const edge = i === n - 1 ? to : Math.min(to, (i + 1) * size);
      fills[i] += edge - from;
      from = edge;
    }
  }
  return fills.map((f, i) => Math.min(1, f / ((i === n - 1 ? total - i * size : size) || 1)));
}

/** A small icon button inside the details card (28 px, 16 px icon). */
/** The bar: one dash per connection (owner's decision 3, 2026-11-28), each a fixed part of the file (§19 C). While downloading, Animate UI's Shine sweeps
 * once across the whole row every ~1.6 s, lit only where the pieces are filled (owner's pick A; one sweep across all).
 * Shine follows Windows' "Animation effects" off (reduced motion) by itself. */
function PiecesBar({ pieces, fill, shine }: { pieces: number[]; fill: string; shine: boolean }) {
  const s = useStyles();
  const n = pieces.length;
  // Where each piece starts: pieces share the width equally with 3 px between them (`pieces` style).
  const w = `((100% - ${3 * (n - 1)}px) / ${n})`;
  const at = (i: number, part = 0) => `calc(${i} * (${w} + 3px) + ${part} * ${w})`;
  const mask = `linear-gradient(to right, ${pieces.map((f, i) => `transparent ${at(i)}, #000 ${at(i)}, #000 ${at(i, f)}, transparent ${at(i, f)}`).join(", ")})`;
  return (
    <div className={s.pieces} style={{ position: "relative" }} aria-hidden>
      {pieces.map((f, i) => (
        <span key={i} className={s.piece}>
          <span className={s.fill} style={{ width: `${f * 100}%`, backgroundColor: fill }} />
        </span>
      ))}
      {shine && <Shine loop duration={1200} loopDelay={400} color="#ffffff" opacity={0.5} style={{ position: "absolute", inset: 0, maskImage: mask, WebkitMaskImage: mask }} />}
    </div>
  );
}

const CardButton = ({ label, icon, onClick }: { label: string; icon: JSX.Element; onClick: () => void }) => <Button look="icon" label={label} icon={icon} onClick={onClick} />;

/** Download complete (Figma 23:12807, owner's decision 4): file heading + full green bar, the address and where it
 * was saved; "Don't show this again" (left) turns off Settings → "Show Download complete"; Close · Open folder · Open. */
function Done({ task, settings, onClose }: { task: Task; settings?: Settings; onClose: () => void }) {
  const s = useStyles();
  const quiet = useQuiet();
  const [hide, setHide] = useState(false);
  return (
    <WindowBody>
      <div className={s.doneHead}>
        <NameIcon name={task.fileName} category={task.category} size={32} />
        <span className={s.doneText}>
          <span className={s.resultTitle} title={task.fileName}>
            {task.fileName}
          </span>
          <span className={s.doneSub}>{formatBytes(task.total ?? task.downloaded)} · Download complete</span>
        </span>
        <span className={s.resultTitle}>100%</span>
      </div>
      <PiecesBar pieces={[1]} fill={c.success} shine={false} />
      <DetailsCard>
        <DetailRow label="Address" value={task.url}>
          <CardButton label="Copy address" icon={<I.Copy size={16} />} onClick={() => navigator.clipboard.writeText(task.url).catch(() => {})} />
        </DetailRow>
        <DetailRow label="Saved to" value={task.kind === "torrent" ? torrentFolder(task) : task.path}>
          <CardButton label="Open folder" icon={<I.Folder size={16} />} onClick={() => api.open(task.id, true)} />
        </DetailRow>
      </DetailsCard>
      <WindowFooter>
        {settings && (
          <Checkbox
            label="Don't show this again"
            checked={hide}
            onChange={(_, d) => {
              setHide(!!d.checked);
              api.setSettings({ ...settings, showCompleteWindow: !d.checked }).catch(() => {});
            }}
          />
        )}
        <Grow />
        <Button look="subtle" className={quiet} onClick={onClose}>
          Close
        </Button>
        <Button onClick={() => api.open(task.id, true).then(onClose)}>Open folder</Button>
        <Button look="primary" style={{ minWidth: 64 }} onClick={() => api.open(task.id, false).then(onClose)}>
          Open
        </Button>
      </WindowFooter>
    </WindowBody>
  );
}

/** The torrent download window (owner, v1.9.2 #89): the same design as a file's. Name, one bar, size and speed; peers
 * and seeds ("Finding peers" until one connects); the torrent's files with their own progress in the details; When
 * done, Pause / Resume, Cancel. No Speed button: the torrent engine limits all torrents together, not one (owner's
 * choice, 2026-11-26: leave it out). */
function TorrentWindow({ task, onClose }: { task: Task; onClose: () => void }) {
  const s = useStyles();
  const quiet = useQuiet();
  const [collapsed, setCollapsed] = useState(false);
  const [files, setFiles] = useState<TorrentFile[]>([]);
  const when = useWhenFlyout(task, onClose);
  useEffect(() => {
    let alive = true;
    const load = () => api.torrentFiles(task.id).then((f) => alive && f && setFiles(f)).catch(() => {});
    load();
    const timer = setInterval(load, 2000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [task.id]);
  const p = pctOf(task);
  const running = task.status === "downloading" || task.status === "queued";
  const failed = task.status === "failed";
  const finding = task.stage === "Finding peers" && task.status === "downloading";
  const fill = failed ? tokens.colorPaletteRedBackground3 : task.status === "paused" ? tokens.colorPaletteDarkOrangeBackground3 : tokens.colorBrandBackground;
  const right = task.status === "downloading" ? (finding ? "Finding peers" : [`${formatBytes(task.speed)}/s`, timeLeft(task)].filter(Boolean).join(" · ")) : failed ? "Failed" : task.status === "paused" ? "Paused" : "Waiting";
  const peers =
    task.status !== "downloading"
      ? "—"
      : finding || !task.peers
        ? "Finding peers"
        : `Connected to ${task.peers} ${task.peers === 1 ? "peer" : "peers"}${task.seeds ? ` (${task.seeds} ${task.seeds === 1 ? "seed" : "seeds"})` : ""}`;
  const shown = files.filter((f) => f.included);
  return (
    <WindowBody>
      <div className={s.progress}>
        <div className={s.title}>
          <span className={s.name} title={task.fileName}>
            {task.fileName}
          </span>
          <span style={{ color: c.text2 }}>{Math.floor(p * 100)}%</span>
        </div>
        <PiecesBar pieces={[p]} fill={fill} shine={task.status === "downloading" && !finding} />
        <div className={s.amount}>
          <span>
            {formatBytes(task.downloaded)}
            {task.total ? ` of ${formatBytes(task.total)}` : ""}
          </span>
          <Grow />
          <span style={failed ? { color: c.critical } : undefined}>{right}</span>
        </div>
      </div>
      {!collapsed && (
        <DetailsCard>
          <DetailRow label="Status" value={failed ? `Failed: ${task.error ?? "unknown error"}` : stateText(task, 0)} color={failed ? c.critical : undefined} />
          <DetailRow label="Peers" value={peers} />
          <DetailRow label="Save to" value={torrentFolder(task)}>
            <CardButton label="Open folder" icon={<I.Folder size={16} />} onClick={() => api.open(task.id, true)} />
          </DetailRow>
          {shown.length > 0 && (
            <DetailRow
              label={shown.length === 1 ? "File" : `Files (${shown.length})`}
              value={
                <span className={s.files}>
                  {shown.map((f) => (
                    <span key={f.index} className={s.fileRow}>
                      <span className={s.fileName} title={f.name}>
                        {f.name.split(/[\\/]/).pop()}
                      </span>
                      <span className={s.fileBar}>
                        <span className={s.fill} style={{ width: `${Math.min(1, f.progress / Math.max(1, f.length)) * 100}%`, backgroundColor: fill }} />
                      </span>
                      <span className={s.fileSize}>{formatBytes(f.length)}</span>
                    </span>
                  ))}
                </span>
              }
            />
          )}
        </DetailsCard>
      )}
      {/* Owner's decisions 1-2 and 8 (2026-11-28): ⌄ · Cancel · When done · … · Stop / Resume / Retry (accent), no Speed. */}
      <WindowFooter>
        <Button look="icon" label={collapsed ? "Show details" : "Hide details"} icon={collapsed ? <I.ChevronDown size={16} /> : <I.ChevronUp size={16} />} onClick={() => setCollapsed(!collapsed)} />
        {/* ⌃ at the left, the rest together at the right (owner, 2026-11-28). */}
        <Grow />
        <Button
          look="subtle"
          className={quiet}
          onClick={() => {
            if (running) api.pause(task.id); // like files: Cancel never deletes (FEEDBACK #8)
            onClose();
          }}
        >
          Cancel
        </Button>
        {when.button}
        <MainButton task={task} running={running} />
      </WindowFooter>
    </WindowBody>
  );
}

/** The When done button and its flyout window, plus "Close this window" (shared by the file and torrent windows). */
function useWhenFlyout(task: Task, onClose: () => void) {
  const s = useStyles();
  const btn = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const closeWhenDone = useCloseWhenDone(task.id);
  useEffect(() => onFlyoutHidden(task.id, () => setOpen(false)), [task.id]);
  useEffect(() => (open ? closeFlyoutsOnPress(task.id) : undefined), [open, task.id]);
  const done = task.status === "completed" || task.status === "seeding";
  useEffect(() => {
    if (closeWhenDone && done) onClose();
  }, [closeWhenDone, done]);
  const toggle = async () => {
    const r = btn.current?.getBoundingClientRect();
    if (!r) return;
    const win = getCurrentWindow();
    const [pos, scale] = await Promise.all([win.innerPosition(), win.scaleFactor()]);
    api.openFlyout("when", task.id, pos.x / scale + r.left * uiZoom(), pos.y / scale + (r.bottom + 4) * uiZoom(), WHEN_WIDTH, WHEN_HEIGHT, true, pos.y / scale + r.top * uiZoom()).then((shown) => setOpen(!!shown), () => setOpen(false));
  };
  const button = (
    <Button ref={btn} data-flyout-button="" className={mergeClasses(open && s.open)} icon={<I.Alarm size={14} />} onClick={toggle}>
      When done{open ? <I.ChevronUp size={12} /> : <I.ChevronDown size={12} />}
    </Button>
  );
  return { button };
}

/** The main button, at the far right in the accent color (owner's decision 2): Stop while running, Resume when paused,
 * Retry when failed (a failed download starts again, it doesn't go on, FEEDBACK #161). */
function MainButton({ task, running }: { task: Task; running: boolean }) {
  return running ? (
    <Button look="primary" icon={<I.Stop size={14} />} onClick={() => api.pause(task.id)}>
      Stop
    </Button>
  ) : (
    <Button look="primary" icon={task.status === "failed" ? <I.Refresh size={14} /> : <I.Play size={14} />} onClick={() => api.resume(task.id)}>
      {task.status === "failed" ? "Retry" : "Resume"}
    </Button>
  );
}

const finished = (t: Task) => t.status === "completed" || (t.kind === "torrent" && t.status === "seeding");

export function DownloadWindow({ task, settings, onClose }: { task: Task; settings?: Settings; onClose: () => void }) {
  // Seen while it was still downloading: at the end it shows Download complete, or closes itself when that's turned
  // off (Settings → "Show Download complete"). Opened on a finished download, it always shows it.
  const sawRunning = useRef(!finished(task));
  const done = finished(task);
  // Decided once, when it finishes: ticking "Don't show this again" in Download complete must not close it at once.
  const endChoice = useRef<boolean | null>(null);
  // When done › Close this window counts here too: the file and torrent windows are gone by then (fix I-4). Followed
  // here, so the flyout's word arrives even while it is still open (part B).
  const closeTicked = useCloseWhenDone(task.id);
  if (done && endChoice.current === null) endChoice.current = sawRunning.current && (settings?.showCompleteWindow === false || closeTicked || readClose(task.id));
  const closeAtEnd = done && !!endChoice.current;
  useEffect(() => {
    if (closeAtEnd) onClose();
  }, [closeAtEnd]);
  // Part B (I-4, 18): its Speed and When done flyouts belong to the download, not to Download complete: they stayed
  // on screen next to it.
  useEffect(() => {
    if (done) api.hideFlyouts(task.id).catch(() => {});
  }, [done, task.id]);
  if (done) return closeAtEnd ? <></> : <Done task={task} settings={settings} onClose={onClose} />;
  if (task.kind === "torrent") return <TorrentWindow task={task} onClose={onClose} />;
  return <FileWindow task={task} appLimitKbps={settings?.speedLimitKbps ?? 0} onClose={onClose} />;
}

function FileWindow({ task, appLimitKbps = 0, onClose }: { task: Task; appLimitKbps?: number; onClose: () => void }) {
  const s = useStyles();
  const quiet = useQuiet();
  const [collapsed, setCollapsed] = useState(false);
  const [segments, setSegments] = useState<Segments | null>(null);
  // The When done flyout (another window) changes it.
  const closeWhenDone = useCloseWhenDone(task.id);
  const [editing, setEditing] = useState(false);
  const [newUrl, setNewUrl] = useState(task.url);
  const saveUrl = () =>
    api
      .setTaskUrl(task.id, normalizeUrl(newUrl))
      .then(() => {
        setEditing(false);
        setUrlError("");
        // 3.10 (owner, 2026-12-27): a failed download starts again with its new address by itself.
        if (task.status === "failed") api.resume(task.id);
      })
      .catch((e) => setUrlError(String(e)));
  const [urlError, setUrlError] = useState("");
  const speedBtn = useRef<HTMLButtonElement>(null);
  const whenBtn = useRef<HTMLButtonElement>(null);
  // Which flyout window is open (Speed #55, When done #102).
  const [flyout, setFlyout] = useState<"" | "speed" | "when">("");
  // WinDM's backend says when a flyout closes (lost focus, Esc, another one opened, a click elsewhere here).
  useEffect(() => onFlyoutHidden(task.id, () => setFlyout("")), [task.id]);
  useEffect(() => (flyout ? closeFlyoutsOnPress(task.id) : undefined), [flyout, task.id]);
  // Build both flyouts hidden right away, so a click only shows them (owner, 2026-11-28: slow, sometimes two clicks).
  useEffect(() => {
    api.openFlyout("speed", task.id, 0, 0, SPEED_WIDTH, 120, false).catch(() => {});
    api.openFlyout("when", task.id, 0, 0, WHEN_WIDTH, WHEN_HEIGHT, false).catch(() => {});
  }, [task.id]);
  const openFlyout = async (kind: "speed" | "when") => {
    const r = (kind === "speed" ? speedBtn : whenBtn).current?.getBoundingClientRect();
    if (!r) return;
    const win = getCurrentWindow();
    const [pos, scale] = await Promise.all([win.innerPosition(), win.scaleFactor()]);
    const [w, h] = kind === "speed" ? [SPEED_WIDTH, 120] : [WHEN_WIDTH, WHEN_HEIGHT];
    // The backend toggles: true = shown, false = it was open and is closed now.
    // `top`: above the button when the screen has no room under it (owner, 2026-11-28 late).
    api.openFlyout(kind, task.id, pos.x / scale + r.left * uiZoom(), pos.y / scale + (r.bottom + 4) * uiZoom(), w, h, true, pos.y / scale + r.top * uiZoom()).then((shown) => setFlyout(shown ? kind : ""), () => setFlyout(""));
  };


  // Pieces by connection, from the download's checkpoint, once a second while it runs.
  useEffect(() => {
    if (task.kind !== "file") return;
    let alive = true;
    // The checkpoint is gone for a moment before the download shows as complete: keep the last dashes meanwhile, not
    // one full bar (seen testing §19 C).
    const load = () => api.taskSegments(task.id).then((v) => alive && v && setSegments(v)).catch(() => {});
    load();
    const timer = setInterval(load, 1000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [task.id, task.kind]);

  useEffect(() => {
    if (closeWhenDone && task.status === "completed") onClose();
  }, [closeWhenDone, task.status]);


  const p = pctOf(task);
  const running = task.status === "downloading" || task.status === "queued";
  const segs = segments?.segments ?? [];
  const fill = task.status === "failed" ? tokens.colorPaletteRedBackground3 : task.status === "paused" ? tokens.colorPaletteDarkOrangeBackground3 : tokens.colorBrandBackground;
  // A fixed dash per connection, each an equal part of the file, filled in place (owner's pick A, §19 C); a video or
  // a file without a size shows one piece.
  const pieces = segs.length && segments?.total ? dashFills(segs, segments.total, dashCount(task.connections, segments.total)) : [p];
  const failed = task.status === "failed";
  const right = task.status === "downloading" ? [`${formatBytes(task.speed)}/s`, timeLeft(task)].filter(Boolean).join(" · ") : failed ? "Failed" : task.status === "paused" ? "Paused" : "Waiting";
  const resumable = task.kind !== "file" ? "Supported" : segments ? (segments.supportsRange ? "Supported" : "Not supported") : "—";
  const canChange = task.kind === "file" && !running;
  // T-17 (2026-12-29): the add-on's transcript is one small text file read in a moment: no speed limit and no "when
  // done" to set (its window opens only once it ended, T-10).
  const transcript = task.kind === "video" && task.quality === "transcript";
  const stopEditing = () => {
    setEditing(false);
    setUrlError("");
  };
  const chevron = (on: boolean) => (on ? <I.ChevronUp size={12} /> : <I.ChevronDown size={12} />);

  return (
    <WindowBody>
      <div className={s.progress}>
        <div className={s.title}>
          <span className={s.name} title={task.fileName}>
            {task.fileName}
          </span>
          <span style={{ color: c.text2 }}>{Math.floor(p * 100)}%</span>
        </div>
        <PiecesBar pieces={pieces} fill={fill} shine={task.status === "downloading"} />
        <div className={s.amount}>
          <span>
            {formatBytes(task.downloaded)}
            {task.total ? ` of ${formatBytes(task.total)}` : ""}
          </span>
          <Grow />
          <span style={failed ? { color: c.critical } : undefined}>{right}</span>
        </div>
      </div>
      {!collapsed && (
        <DetailsCard>
          <DetailRow label="Status" value={stateText(task, segments?.active ?? 0)} color={failed ? c.critical : undefined} />
          {editing ? (
            <DetailRow
              label="Address"
              value={
                <Field
                  style={{ width: "100%" }}
                  value={newUrl}
                  onChange={(_, d) => setNewUrl(d.value)}
                  autoFocus
                  onKeyDown={(e) => {
                    // 3.14 (owner, 2026-12-27): Esc goes back like Cancel, it doesn't close the window.
                    if (e.key === "Escape") {
                      e.preventDefault();
                      stopEditing();
                    } else if (e.key === "Enter" && newUrl.trim()) {
                      // 3.10 (owner's mouse check, 2026-12-28): Enter saves, like the Save button.
                      e.preventDefault();
                      saveUrl();
                    }
                  }}
                />
              }
            >
              <Button className={s.change} look="subtle" onClick={stopEditing}>
                Cancel
              </Button>
              <Button
                className={s.change}
                disabled={!newUrl.trim()}
                onClick={saveUrl}
              >
                Save
              </Button>
            </DetailRow>
          ) : (
            <DetailRow label="Address" value={task.url}>
              <CardButton label="Copy address" icon={<I.Copy size={16} />} onClick={() => navigator.clipboard.writeText(task.url).catch(() => {})} />
              {canChange && (
                <Button
                  className={s.change}
                  onClick={() => {
                    setNewUrl(task.url);
                    setEditing(true);
                  }}
                >
                  Change
                </Button>
              )}
            </DetailRow>
          )}
          {urlError && <DetailRow label="" value={urlError} color={c.critical} />}
          <DetailRow label="Save to" value={task.kind === "file" ? task.path.replace(/[\\/][^\\/]*$/, "") : task.path}>
            <CardButton label="Open folder" icon={<I.Folder size={16} />} onClick={() => api.open(task.id, true)} />
          </DetailRow>
          <DetailRow label="Resume" value={resumable} />
        </DetailsCard>
      )}
      {/* Owner's decisions 1-2 (2026-11-28, Figma 50:16211): ⌄ · Cancel · Speed ▾ · When done ▾ · … · Stop (accent). */}
      <WindowFooter>
        <Button look="icon" label={collapsed ? "Show details" : "Hide details"} icon={collapsed ? <I.ChevronDown size={16} /> : <I.ChevronUp size={16} />} onClick={() => setCollapsed(!collapsed)} />
        {/* ⌃ at the left, the rest together at the right (owner, 2026-11-28). */}
        <Grow />
        <Button
          look="subtle"
          className={quiet}
          onClick={() => {
            if (running) api.pause(task.id); // Cancel never deletes: the download stays paused in the list (FEEDBACK #8)
            onClose();
          }}
        >
          Cancel
        </Button>
        {/* Owner (v1.8 test #55): the Speed flyout opens under the button as a window of its own, so it can reach past
            the window's edges (Figma 175012-4758). */}
        {!transcript && (
          <Button ref={speedBtn} className={mergeClasses(flyout === "speed" && s.open)} icon={<I.Speed size={14} />} data-flyout-button="" onClick={() => openFlyout("speed")}>
            Speed{chevron(flyout === "speed")}
          </Button>
        )}
        {/* Owner (v1.9.2 #102): When done opens like Speed, under its button, as a window of its own. */}
        {!transcript && (
          <Button ref={whenBtn} className={mergeClasses(flyout === "when" && s.open)} icon={<I.Alarm size={14} />} data-flyout-button="" onClick={() => openFlyout("when")}>
            When done{chevron(flyout === "when")}
          </Button>
        )}
        <MainButton task={task} running={running} />
      </WindowFooter>
    </WindowBody>
  );
}
