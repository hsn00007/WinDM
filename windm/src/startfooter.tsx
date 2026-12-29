// The footer of every "start a download" window (owner, 2026-11-28, pop-ups plan part 2; Figma pop-ups frame 86-20433,
// components "Split button · Download later" 94:13907 and "Menu button" 22:13881):
//   Cancel · Speed ▾ · Download later | ▾ · Start download   (the main action at the far right)
// Speed ▾ opens the Download window's Speed flyout before the download exists; "Download later · <queue>" puts it in
// the picked queue (the one used last until another is picked), its ▾ lists every queue + "New queue" (named right
// there). Torrents have no Speed (owner's decision 8).
import { useEffect, useRef, useState, type ReactNode } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { makeStyles, mergeClasses } from "@fluentui/react-components";
import { api, closeFlyoutsOnPress, hostOf, MAIN_QUEUE, onFlyoutHidden, Queue } from "./api";
import { I } from "./icons";
import { Button } from "./ui/Button";
import { Field } from "./ui/Field";
import { Grow } from "./ui/Card";
import { useQuiet, WindowFooter } from "./ui/Window";
import { c, uiZoom } from "./theme";

const useStyles = makeStyles({
  open: { backgroundColor: c.segmentOn },
  // Figma split button (94:13907): one button with a thin line between its two parts (owner, 2026-11-28: they looked
  // like two buttons). No gap; the halves carry `data-split`, and controls.ts squares the inner corners and draws the
  // line (it has to: its button hook runs after these classes and would round every corner again).
  split: { display: "flex", gap: 0 },
  // The ▾ half: 28 × 28 (Figma "Queue menu ▾").
  arrow: { width: "28px", maxWidth: "28px", paddingInline: 0 },
  // "Download later · <queue>": a long queue name is cut short (owner, 2026-11-28 late), the full name on hover.
  laterText: { whiteSpace: "nowrap" },
  queueName: { display: "inline-block", maxWidth: "90px", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", verticalAlign: "bottom" },
  // The queue flyout (the When done flyout's look: rows 30 px, 8 px corners, white-5 % hover).
  queues: { width: "240px", boxSizing: "border-box", padding: "4px", display: "flex", flexDirection: "column" },
  queueRow: {
    height: "30px",
    flexShrink: 0,
    paddingInline: "10px",
    borderRadius: "8px",
    display: "flex",
    alignItems: "center",
    gap: "10px",
    border: "none",
    background: "transparent",
    color: c.text,
    font: "inherit",
    fontSize: "13px",
    lineHeight: "18px",
    textAlign: "left",
    cursor: "default",
    ":hover": { backgroundColor: c.hover },
  },
  queueRowName: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  queueLine: { height: "1px", margin: "4px 6px", backgroundColor: c.divider },
});

// ---------------------------------------------------------------- the queue used last (one for every window)

const LAST_QUEUE = "windm-last-queue";
export function lastQueue(queues: Queue[]) {
  let id: string | null = null;
  try {
    id = localStorage.getItem(LAST_QUEUE);
  } catch {
    /* Main queue */
  }
  return id && queues.some((q) => q.id === id) ? id : MAIN_QUEUE;
}
function rememberQueue(id: string) {
  try {
    localStorage.setItem(LAST_QUEUE, id);
  } catch {
    /* only a convenience */
  }
}

// ---------------------------------------------------------------- Speed before the download starts

/** The limit picked in the Speed flyout before the download exists. The flyout is another window, so it's kept in
 *  localStorage under the start window's id and applied when the download is added. */
/** Figma Speed flyout 280; T-9: 300, so the KB/s | MB/s buttons fit beside Maximum and its box (measured in the app:
 *  label 57 + 8 + box 84 + 6 + buttons 103 = 258 px of content, 252 at 280 wide), with room for a wider font. */
export const SPEED_WIDTH = 300;

export interface PreSpeed {
  on: boolean;
  limit: number;
  remember: boolean;
  host: string;
}
const speedKey = (id: string) => `windm-pre-speed-${id}`;
export function readPreSpeed(id: string): PreSpeed | null {
  try {
    const v = localStorage.getItem(speedKey(id));
    return v ? (JSON.parse(v) as PreSpeed) : null;
  } catch {
    return null;
  }
}
export function writePreSpeed(id: string, v: PreSpeed) {
  try {
    localStorage.setItem(speedKey(id), JSON.stringify(v));
  } catch {
    /* this window only */
  }
}
/** What the Speed flyout starts with: the choice already made in this window, else the limit saved for the link's site
 *  (shown ticked, like a running download's flyout; full test N-3), else off. */
export function firstPreSpeed(prev: PreSpeed | null, host: string, siteLimits: Record<string, number> | undefined): PreSpeed {
  if (prev) return { ...prev, host };
  const saved = host ? siteLimits?.[host.toLowerCase()] : undefined;
  return saved ? { on: true, limit: saved, remember: true, host } : { on: false, limit: 512, remember: false, host };
}

/** Give the new downloads the limit picked in Speed ▾ (and remember it for the site when asked). */
export async function applyPreSpeed(id: string, taskIds: string[]) {
  const p = readPreSpeed(id);
  try {
    localStorage.removeItem(speedKey(id));
  } catch {
    /* gone with the window */
  }
  if (!p || (!p.on && !p.remember)) return;
  for (const t of taskIds) {
    await api
      .setTaskOptions(t, { speedLimitKbps: p.on ? p.limit : 0, rememberForSite: p.remember || undefined, openWhenDone: false, revealWhenDone: false, shutdownWhenDone: false })
      .catch(() => {});
  }
}

/** Open a flyout window under a button of this window (the Download window's way, owner v1.8 test #55). */
export async function openFlyoutUnder(btn: HTMLElement, kind: "speed" | "when" | "prespeed" | "queues", id: string, width: number, height: number) {
  const r = btn.getBoundingClientRect();
  const win = getCurrentWindow();
  const [pos, scale] = await Promise.all([win.innerPosition(), win.scaleFactor()]);
  // Above the button when the screen has no room under it (owner, 2026-11-28 late), decided by the backend.
  return api.openFlyout(kind, id, pos.x / scale + r.left * uiZoom(), pos.y / scale + (r.bottom + 4) * uiZoom(), width, height, true, pos.y / scale + r.top * uiZoom());
}

function SpeedButton({ id, url }: { id: string; url: string }) {
  const s = useStyles();
  const btn = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  // The backend says when the flyout closes; while it's open, a press anywhere else here closes it (owner, 2026-11-28).
  useEffect(() => onFlyoutHidden(id, () => setOpen(false)), [id]);
  useEffect(() => (open ? closeFlyoutsOnPress(id) : undefined), [open, id]);
  // Built hidden right away, so the click only shows it (2026-11-28). Its choice starts empty until Speed ▾ is used.
  useEffect(() => {
    api.openFlyout("prespeed", id, 0, 0, SPEED_WIDTH, 120, false).catch(() => {});
  }, [id]);
  const toggle = async () => {
    if (!btn.current) return;
    const sites = await api.getState().then((st) => st.settings.siteLimits, () => undefined);
    writePreSpeed(id, firstPreSpeed(readPreSpeed(id), hostOf(url) ?? "", sites));
    openFlyoutUnder(btn.current, "prespeed", id, SPEED_WIDTH, 120).then((shown) => setOpen(!!shown), () => setOpen(false));
  };
  return (
    <Button ref={btn} data-flyout-button="" className={mergeClasses(open && s.open)} icon={<I.Speed size={14} />} onClick={toggle}>
      Speed{open ? <I.ChevronUp size={12} /> : <I.ChevronDown size={12} />}
    </Button>
  );
}

// ---------------------------------------------------------------- Download later | ▾

/** The queue picked in a start window's ▾ (the flyout is another window): kept under the window's id. */
const pickKey = (id: string) => `windm-later-pick-${id}`;
function readPick(id: string) {
  try {
    return localStorage.getItem(pickKey(id));
  } catch {
    return null;
  }
}
function writePick(id: string, queue: string) {
  try {
    localStorage.setItem(pickKey(id), queue);
  } catch {
    /* this window only */
  }
}

/** S-11: a start window's Speed ▾ and Download later ▾ keys (above) are only needed while that window is open, but a
 *  window closes without a word to its page, so they were never removed (565 `windm-later-pick-…` on one PC). They're
 *  cleared once when WinDM starts: the main window is built before any start window. sessionStorage keeps the "done"
 *  mark through a reload of the main window (Settings › Import), so an open start window keeps its pick then. */
export function clearWindowKeys() {
  try {
    if (sessionStorage.getItem("windm-window-keys-cleared")) return;
    sessionStorage.setItem("windm-window-keys-cleared", "1");
    for (const k of Object.keys(localStorage)) {
      if (k.startsWith(pickKey("")) || k.startsWith(speedKey(""))) localStorage.removeItem(k);
    }
  } catch {
    /* only tidying */
  }
}

const QUEUES_WIDTH = 240;
const queuesHeight = (n: number) => 4 + n * 30 + 9 + 30 + 4; // queues, a line, New queue

/** "Download later | ▾" (Figma 94:13907; owner, 2026-11-28 late): ▾ opens the queue list as a window of its own (like
 *  Speed ▾, so the window's edge can't cut it). Picking a queue only picks it: the button then says "Download later ·
 *  <queue>" (a long name is cut short, the full name on hover), and pressing it puts the download there. Starts with
 *  the queue used last. `id`: the start window's id; torrents (no start window) get one of their own. */
export function DownloadLater({ id: windowId, queues, disabled, onLater }: { id?: string; queues?: Queue[]; disabled?: boolean; onLater: (queue: string) => void }) {
  const s = useStyles();
  const [ownId] = useState(() => `later${Math.random().toString(36).slice(2, 10)}`);
  const id = windowId ?? ownId;
  const list = queues?.length ? queues : [{ id: MAIN_QUEUE, name: "Main queue" } as Queue];
  const [picked, setPicked] = useState(() => readPick(id) ?? lastQueue(list));
  const current = list.some((q) => q.id === picked) ? picked : lastQueue(list);
  const name = list.find((q) => q.id === current)?.name ?? "Main queue";
  const arrow = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  // The flyout writes the pick; follow it (storage events come from the other window).
  useEffect(() => {
    writePick(id, current);
    const sync = (e: StorageEvent) => e.key === pickKey(id) && e.newValue && setPicked(e.newValue);
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id]);
  useEffect(() => onFlyoutHidden(id, () => setOpen(false)), [id]);
  useEffect(() => (open ? closeFlyoutsOnPress(id) : undefined), [open, id]);
  // Built hidden right away, so the click only shows it (like Speed ▾).
  useEffect(() => {
    api.openFlyout("queues", id, 0, 0, QUEUES_WIDTH, queuesHeight(list.length), false).catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id]);
  const toggle = () => {
    if (!arrow.current) return;
    writePick(id, current);
    openFlyoutUnder(arrow.current, "queues", id, QUEUES_WIDTH, queuesHeight(list.length)).then((shown) => setOpen(!!shown), () => setOpen(false));
  };
  return (
    <div className={s.split}>
      <Button data-split="start" disabled={disabled} icon={<I.Queue size={14} />} title={`Download later in ${name}`} onClick={() => (rememberQueue(current), onLater(current))}>
        <span className={s.laterText}>
          Download later · <span className={s.queueName}>{name}</span>
        </span>
      </Button>
      <Button ref={arrow} data-split="end" data-flyout-button="" className={mergeClasses(s.arrow, open && s.open)} aria-label="Pick a queue" title="Pick a queue" disabled={disabled} icon={open ? <I.ChevronUp size={14} /> : <I.ChevronDown size={14} />} onClick={toggle} />
    </div>
  );
}

/** The queue list under Download later ▾ (a flyout window, kind "queues"): every queue (the picked one ticked), a line,
 *  then New queue (named right here). Picking writes the pick for the start window and closes the flyout. */
export function QueuesFlyout({ id, queues }: { id: string; queues: Queue[] }) {
  const s = useStyles();
  const [picked, setPicked] = useState(() => readPick(id) ?? lastQueue(queues));
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState("");
  const [error, setError] = useState("");
  // The start window writes its pick before showing the flyout.
  useEffect(() => {
    const sync = (e: StorageEvent) => e.key === pickKey(id) && e.newValue && setPicked(e.newValue);
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
  }, [id]);
  const pick = (q: string) => {
    setPicked(q);
    writePick(id, q);
    setNaming(false);
    api.flyoutDone().catch(() => {});
  };
  const create = async () => {
    const n = name.trim();
    if (!n) return setNaming(false);
    // 7.11: the engine refuses a name that's taken ("A queue with this name already exists"): say it here, keep the
    // typed name (it silently made no queue).
    let refused = "";
    const q = await api.putQueue({ ...queues[0], id: "", name: n, running: false, nextRun: null, startEnabled: false, stopEnabled: false, repeatEnabled: false, onDone: "nothing" }).catch((e) => {
      refused = String(e);
      return null;
    });
    setError(refused);
    if (!q) return;
    setName("");
    pick(q.id);
  };
  return (
    <div className={s.queues} role="menu" aria-label="Queues">
      {queues.map((q) => (
        <button key={q.id} type="button" role="menuitemradio" aria-checked={q.id === picked} className={s.queueRow} onClick={() => pick(q.id)}>
          <span className={s.queueRowName} title={q.name}>
            {q.name}
          </span>
          {q.id === picked && <I.Done size={16} />}
        </button>
      ))}
      <div className={s.queueLine} />
      {naming ? (
        <Field
          autoFocus
          placeholder="New queue name"
          aria-label="New queue name"
          value={name}
          onChange={(_, d) => {
            setName(d.value);
            setError("");
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") create();
            if (e.key === "Escape") {
              e.stopPropagation();
              setNaming(false);
              setError("");
            }
          }}
          contentAfter={<Button look="icon" label="Create queue" icon={<I.Done size={14} />} onMouseDown={(e) => e.preventDefault()} onClick={create} />}
        />
      ) : (
        <button type="button" role="menuitem" className={s.queueRow} onClick={() => setNaming(true)}>
          <I.Add size={16} />
          <span className={s.queueRowName}>New queue</span>
        </button>
      )}
      {naming && error && (
        <span role="alert" style={{ padding: "4px 10px", fontSize: 12, lineHeight: "16px", color: c.critical }}>
          {error}
        </span>
      )}
    </div>
  );
}

// ---------------------------------------------------------------- the footer

/** `id`: the start window's id (Speed ▾ keeps its choice under it); no `id` = no Speed button (torrents). */
export function StartFooter({
  id,
  url,
  queues,
  busy,
  ready = true,
  startLabel = "Start download",
  onCancel,
  onLater,
  onStart,
}: {
  id?: string;
  url?: string;
  queues?: Queue[];
  busy: boolean;
  ready?: boolean;
  startLabel?: ReactNode;
  onCancel: () => void;
  onLater: (queue: string) => void;
  onStart: () => void;
}) {
  const quiet = useQuiet();
  return (
    <WindowFooter>
      <Grow />
      <Button look="subtle" className={quiet} disabled={busy} onClick={onCancel}>
        Cancel
      </Button>
      {id && <SpeedButton id={id} url={url ?? ""} />}
      <DownloadLater id={id} queues={queues} disabled={busy || !ready} onLater={onLater} />
      <Button look="primary" disabled={busy || !ready} icon={<I.Download size={14} />} onClick={onStart}>
        {startLabel}
      </Button>
    </WindowFooter>
  );
}
