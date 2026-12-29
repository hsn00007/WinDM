// Small windows of their own (owner, v1.4 "dialogs first"): most downloads are handled here without
// opening WinDM's main window, like the familiar download managers.
// - "add": Add download, a file link pasted in WinDM or + Add (pop-ups plan part 1, 2026-11-28)
// - "confirm": the Download file window for a browser download (name, folder, now / later, speed limit)
// - "video": the Download video window for a quality picked on a page
// - "limit": Download limit reached (a download added while "Downloads at the same time" is full)
// - "dl": the download window (progress, speed limiter, when finished; "Download complete" at the end)
// Each is a real Windows window: it moves, minimizes, and Close closes only that window. It always opens in the
// middle of the screen (owner, FEEDBACK #160: a closed window opens centered next time; a minimized one stays put).
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import { Button, FluentProvider, Text } from "@fluentui/react-components";
import { Spinner } from "./ui/Spinner";
import { api, AppState, Existing, listenTasks, Queue, Settings, Task } from "./api";
import { accentVars, applyRootTheme, applyText, buildTheme, c, frost, Mode, resolveTheme, themeVars, uiZoom, winui } from "./theme";
import { winuiStyleHooks } from "./controls";
import { ExistsWindow } from "./exists";
import { LoginWindow, PendingLogin } from "./login";
import { LimitWindow } from "./limit";
import { AddWindow, closeAsKeep, FileInfoDialog, PendingAdd, PendingDownload, PendingVideo, VideoConfirmDialog } from "./fileinfo";
import { DownloadWindow, PreSpeedFlyout, SpeedFlyout, WhenDoneFlyout } from "./downloadwindow";
import { QueuesFlyout, SPEED_WIDTH } from "./startfooter";
import { startSound } from "./sound";
import { PendingPlaylist, PlaylistWindow } from "./playlist";
import { PendingSpotify, SpotifyWindow } from "./spotify";
import { IS_LINUX } from "./platform";
import { holdOwnResize } from "./ownresize";

/** Sets a small window's size. GTK (Linux) keeps a window that can't be resized at the size it opened with and
 *  ignores a plain resize, so there the window is made resizable for the change and fixed again after it. */
function setWindowSize(win: ReturnType<typeof getCurrentWindow>, size: LogicalSize): Promise<unknown> {
  if (!IS_LINUX) return win.setSize(size);
  return win.setResizable(true).then(() => win.setMinSize(size)).then(() => win.setMaxSize(size)).then(() => win.setSize(size));
}

export type SmallKind = "add" | "login" | "exists" | "limit" | "confirm" | "video" | "dl" | "playlist" | "spotify" | "speed" | "prespeed" | "when" | "queues";
/** Flyout windows (Speed #55, When done #102, Download later's queues): open under their button (above it when the
 *  screen has no room), close on a click elsewhere. */
const isFlyout = (k: SmallKind) => k === "speed" || k === "prespeed" || k === "when" || k === "queues";

/** The window fits what it shows (owner: no empty space; "Hide details" makes it small). */
function useFitWindow(ref: React.RefObject<HTMLDivElement | null>, width: number, center: boolean, flyout = false) {
  // The last size change, and a way to measure now, so a flyout shows itself only after it has its size (M7).
  const sized = useRef<Promise<unknown>>(Promise.resolve());
  const fitNow = useRef<() => void>(() => {});
  // The last size asked for (logical px), given to `window_ready` so the window shows only at that size.
  const lastSize = useRef<{ width: number; height: number } | undefined>(undefined);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    let last = 0;
    let lastW = width;
    let linuxExtra = 0;
    let linuxSteps = 0;
    // Windows centers the window at its first (taller) size; center it again after the first fit, so it really
    // opens in the middle of the screen (FEEDBACK #160, found testing v1.9.7 on the PC).
    let centered = !center;
    // 3.03: a flyout's own growth must not close the drop-down it grows for (ownresize.ts).
    const hold = flyout ? holdOwnResize() : null;
    const resize = (win: ReturnType<typeof getCurrentWindow>, size: LogicalSize) => {
      hold?.mark();
      return setWindowSize(win, size).finally(() => hold?.mark(300));
    };
    const fit = () => {
      // Open flyouts (Speed, When done) open upward over the window (owner, FEEDBACK #23: the window keeps its size);
      // only when there's no room above (details hidden) do they hang below and the window grows to show them.
      const bottoms = [...document.querySelectorAll(".fui-PopoverSurface")].map((p) => p.getBoundingClientRect().bottom + 12);
      const h = Math.ceil(Math.max(el.getBoundingClientRect().height, ...bottoms));
      // A window can ask for another width (a Spotify playlist is wider than a song): data-width on its body.
      let w = Number((el.firstElementChild as HTMLElement | null)?.dataset.width) || width;
      // Linux: its fonts (Ubuntu Sans…) are wider than Segoe UI, so a row of buttons measured for Windows didn't fit and
      // its buttons were cut ("Start downloa"). The window grows by what its buttons had to give up; it never shrinks
      // back while it's open, so it doesn't swing between two sizes.
      if (IS_LINUX) {
        // Buttons with words only (an icon button can report a pixel or two over for ever), and not those made to end
        // long text with "…" (a file's path).
        const ellipsis = (e: Element) => getComputedStyle(e).textOverflow === "ellipsis";
        const squeezed = [...el.querySelectorAll("button")].filter((b) => b.textContent?.trim() && !ellipsis(b) && ![...b.querySelectorAll("*")].some(ellipsis)).reduce((sum, b) => sum + Math.max(0, b.scrollWidth - b.clientWidth), 0);
        // Measured again at the new width (a button can show more once it has room), at most 3 times and never more
        // than a quarter wider, and only once the window has the width it last asked for (a resize is applied later).
        if (squeezed > 1 && linuxSteps < 3 && Math.abs(window.innerWidth - lastW) <= 2) {
          linuxSteps++;
          linuxExtra = Math.min(linuxExtra + Math.ceil(squeezed), Math.round(w / 4));
        }
        w += linuxExtra;
      }
      if (w !== lastW) {
        lastW = w;
        last = 0;
      }
      // Settings › Size zooms the page: the window is that much bigger than the page's own pixels.
      const z = uiZoom();
      if (h > 40 && Math.abs(h * z - last) > 1) {
        last = h * z;
        const win = getCurrentWindow();
        centered = true;
        const size = new LogicalSize(Math.round(lastW * z), Math.min(Math.ceil(h * z), window.screen.availHeight * z - 80));
        lastSize.current = { width: size.width, height: size.height };
        // Each resize waits for the one before, so "shown" waits for the last size. The window is centered by the
        // backend right before it shows (`window_ready`), at its final size (owner, 2026-11-28 late: it jumped).
        sized.current = sized.current.then(() => resize(win, size)).catch(() => {});
      }
    };
    fitNow.current = fit;
    const ro = new ResizeObserver(fit);
    ro.observe(el);
    const mo = new MutationObserver(() => requestAnimationFrame(fit)); // a flyout opened or closed
    mo.observe(document.body, { childList: true });
    fit();
    // A size asked for while the window was minimized is lost: Windows gives back the old size on restore (owner,
    // 2026-12-19 §19 D: Download complete kept the download window's height, empty space under its buttons). Whenever
    // the window ends up at another size than the page asked for, ask again. 0 × 0 = minimized.
    const win = getCurrentWindow();
    const unResized = win.onResized(async ({ payload }) => {
      const want = lastSize.current;
      if (!want || !payload.width || !payload.height) return;
      const scale = await win.scaleFactor();
      if (Math.abs(payload.width / scale - want.width) > 2 || Math.abs(payload.height / scale - want.height) > 2) {
        sized.current = sized.current.then(() => resize(win, new LogicalSize(want.width, want.height))).catch(() => {});
      }
    });
    return () => {
      ro.disconnect();
      mo.disconnect();
      hold?.stop();
      unResized.then((f) => f());
    };
  }, [ref, width, flyout]);
  return { sized, fitNow, lastSize };
}

// The start windows are 580 wide so "Cancel · Speed · Download later · <queue> | ▾ · Start download" fits with a long
// queue name (owner, 2026-11-28 late; it measured 575 px, it was 540 / 560).
const WIDTH: Record<SmallKind, number> = { add: 580, login: 480, exists: 500, limit: 480, dl: 480, confirm: 580, video: 580, playlist: 640, spotify: 580, speed: SPEED_WIDTH, prespeed: SPEED_WIDTH, when: 270, queues: 240 };

/** How long the Download video window waits for its qualities before it shows anyway ("Finding qualities…"). The
 *  backend's own fallback (`open_small_window`) waits longer. */
const VIDEO_WAIT = 1200;

/** The flyout window has been shown (each flyout is its own page, so one flag is enough). */
let flyShown = false;

export function SmallWindow({ kind, id }: { kind: SmallKind; id: string }) {
  const box = useRef<HTMLDivElement>(null);
  const { sized, fitNow, lastSize } = useFitWindow(box, WIDTH[kind], !isFlyout(kind), isFlyout(kind));
  const [state, setState] = useState<AppState | null>(null);
  const [payload, setPayload] = useState<unknown>(null);
  const [missing, setMissing] = useState(false);
  const [systemDark] = useState(() => window.matchMedia("(prefers-color-scheme: dark)").matches);
  // The Download video window waits for its qualities before it shows (at most VIDEO_WAIT ms; usually they were read
  // when the page's quality list opened), so it opens at its final size (owner, 2026-12-03).
  const [settled, setSettled] = useState(kind !== "video");
  useEffect(() => {
    if (settled) return;
    const t = setTimeout(() => setSettled(true), VIDEO_WAIT);
    return () => clearTimeout(t);
  }, [settled]);
  useEffect(() => startSound(), []);
  // A flyout window (#55, #102) closes when you click anywhere else, or press Esc.
  useEffect(() => {
    if (!isFlyout(kind)) return;
    const win = getCurrentWindow();
    // Only after it was shown: the hidden window isn't focused yet (M7).
    // Hidden, not closed: it's kept for the next click (owner, 2026-11-28: opening was slow).
    const un = win.onFocusChanged(({ payload }) => {
      if (payload) flyShown = true;
      else if (flyShown) api.flyoutDone().catch(() => win.hide());
    });
    const esc = (e: KeyboardEvent) => e.key === "Escape" && api.flyoutDone().catch(() => win.hide());
    // Esc closes the flyout like a click elsewhere, so a number typed in its box counts too (fix 3.02: it was lost
    // unless Enter was pressed). Taking the focus away saves it; this runs first (capture), before the box's own Esc
    // undoes the typing.
    const keepNumber = (e: KeyboardEvent) => {
      const el = document.activeElement;
      if (e.key === "Escape" && el instanceof HTMLInputElement && el.getAttribute("role") === "spinbutton") el.blur();
    };
    window.addEventListener("keydown", keepNumber, true);
    window.addEventListener("keydown", esc);
    return () => {
      un.then((f) => f());
      window.removeEventListener("keydown", keepNumber, true);
      window.removeEventListener("keydown", esc);
    };
  }, [kind]);
  useEffect(() => {
    api.getState().then(setState);
    // Never spin forever: if the details aren't there any more, say so (owner: endless loading).
    if (kind !== "dl" && !isFlyout(kind)) api.windowPayload(id).then((p) => (p ? setPayload(p) : setMissing(true))).catch(() => setMissing(true));
    // "Download limit reached" already open when another download waits: read the newest one (engine limit_check).
    const unPayload = kind === "limit" ? getCurrentWindow().listen("payload-changed", () => api.windowPayload(id).then((p) => p && setPayload(p)).catch(() => {})) : null;
    const unTasks = listenTasks(setState, () => api.getState().then(setState).catch(() => {}));
    // Theme, font, size… changed in another window: follow at once (owner, 2026-12-20).
    const unSettings = listen<Settings>("settings-changed", (e) => setState((old) => (old ? { ...old, settings: e.payload } : old)));
    // A queue made or changed while the window is open (fix 3.05 / I-11: a new queue made in Download later's list
    // stayed out of the list, and the button kept "Main queue", so the download went there).
    const unQueues = listen<Queue[]>("queues", (e) => setState((old) => (old ? { ...old, queues: e.payload } : old)));
    return () => {
      unSettings.then((f) => f());
      unQueues.then((f) => f());
      unPayload?.then((f) => f());
      unTasks?.();
    };
  }, [kind, id]);
  // Closing the Download file / video window with Windows' Close button = Cancel (the browser keeps its copy;
  // a download already started in the background is deleted again).
  useEffect(() => {
    if (kind === "dl" || isFlyout(kind)) return;
    const un = getCurrentWindow().onCloseRequested(async () => {
      // 8.01: the file finished while the window asked ("Already downloaded"): X = Keep, never a delete.
      const keep = closeAsKeep.get(id);
      if (keep) return void (await keep().catch(() => {}));
      if (kind === "confirm") api.confirmDownload(id, null, false).catch(() => {});
      if (kind === "exists") api.answerExists(id, "skip").catch(() => {});
      const taskId = (payload as { taskId?: string } | null)?.taskId;
      if (kind === "video" && taskId) api.answerPrestarted(taskId, "cancel").catch(() => {});
    });
    return () => {
      un.then((f) => f());
    };
  }, [kind, id, payload]);

  // Esc closes a small window the same way as its Close button (owner, 2026-11-29: Settings › Keyboard shortcuts says
  // so). Not while a drop-down or menu inside is open (Esc closes that first), nor for an Esc a field already used.
  useEffect(() => {
    if (isFlyout(kind)) return;
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || document.querySelector('[role="menu"], [role="listbox"], [role="dialog"] [role="dialog"]')) return;
      getCurrentWindow().close();
    };
    window.addEventListener("keydown", esc);
    return () => window.removeEventListener("keydown", esc);
  }, [kind]);
  // A download deleted while its window is open: the window goes too (owner, 2026-11-29: a deleted torrent's window
  // kept a loading ring forever).
  useEffect(() => {
    if (kind === "dl" && state && !state.tasks.some((t) => t.id === id)) getCurrentWindow().destroy();
  }, [kind, id, state]);
  // The download window's title follows the file's name (S-26: after a rename it kept the name it opened with).
  const dlName = kind === "dl" ? state?.tasks.find((t) => t.id === id)?.fileName : undefined;
  useEffect(() => {
    if (dlName) getCurrentWindow().setTitle(`${dlName} · WinDM`).catch(() => {});
  }, [dlName]);

  const settings = state?.settings;
  const resolved = resolveTheme(settings, systemDark, state?.accent ?? null);
  const mode: Mode = resolved.mode;
  const customKey = JSON.stringify(resolved.custom?.palette ?? null);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const theme = useMemo(() => buildTheme(mode, resolved.palette), [mode, state?.accent, customKey]);
  const vars = themeVars(mode, resolved.custom);
  const rootVars = { ...vars, ...accentVars(theme) };
  useEffect(() => {
    applyRootTheme(rootVars, mode === "dark");
  }, [JSON.stringify(rootVars), mode]);
  // The window's own frame (shadow, Windows' parts) follows the theme too, like the main window (App.tsx).
  useEffect(() => {
    if (!settings) return;
    getCurrentWindow()
      .setTheme(settings.theme === "system" ? null : settings.theme === "light" ? "light" : "dark")
      .catch(() => {});
  }, [settings?.theme]);
  // Font and Size (Settings › Appearance); the window fits itself again at the new size.
  useEffect(() => {
    applyText(settings?.fontFamily, settings?.uiSize).then(() => fitNow.current());
  }, [settings?.fontFamily, settings?.uiSize]);
  const close = () => getCurrentWindow().close();
  const afterStart = (t?: Task | null) => {
    if (t && state?.settings.showDownloadWindow) api.openDownloadWindow(t.id).catch(() => {});
    // the confirm window is done either way
    getCurrentWindow().destroy();
  };

  let body: JSX.Element = missing ? (
    <div style={{ padding: 24, display: "flex", flexDirection: "column", gap: 12, alignItems: "flex-start" }}>
      <Text>This download isn't waiting any more. Start it again from your browser.</Text>
      <Button onClick={() => getCurrentWindow().destroy()}>Close</Button>
    </div>
  ) : isFlyout(kind) ? (
    <></>
  ) : (
    <Spinner size="small" style={{ marginTop: 40 }} />
  );
  if (state && kind === "dl") {
    const task = state.tasks.find((t) => t.id === id);
    if (task) body = <DownloadWindow task={task} settings={state.settings} onClose={close} />;
  } else if (state && kind === "queues") {
    body = <QueuesFlyout id={id} queues={state.queues} />;
  } else if (state && kind === "prespeed") {
    body = <PreSpeedFlyout id={id} appLimitKbps={state.settings.speedLimitKbps} />;
  } else if (state && kind === "speed") {
    const task = state.tasks.find((t) => t.id === id);
    if (task) body = <SpeedFlyout task={task} appLimitKbps={state.settings.speedLimitKbps} siteLimits={state.settings.siteLimits} />;
  } else if (state && kind === "login" && payload) {
    body = <LoginWindow pending={payload as PendingLogin} />;
  } else if (state && kind === "exists" && payload) {
    body = <ExistsWindow id={id} found={payload as Existing} settings={state.settings} />;
  } else if (state && kind === "limit" && payload) {
    body = <LimitWindow taskId={(payload as { taskId: string }).taskId} state={state} />;
  } else if (state && kind === "add" && payload) {
    body = <AddWindow pending={payload as PendingAdd} settings={state.settings} queues={state.queues} tasks={state.tasks} onDone={afterStart} />;
  } else if (state && kind === "confirm" && payload) {
    body = <FileInfoDialog pending={payload as PendingDownload} settings={state.settings} queues={state.queues} onDone={afterStart} />;
  } else if (state && kind === "when") {
    const task = state.tasks.find((t) => t.id === id);
    if (task) body = <WhenDoneFlyout task={task} />;
  } else if (state && kind === "playlist" && payload) {
    body = <PlaylistWindow pending={payload as PendingPlaylist} settings={state.settings} queues={state.queues} onDone={() => getCurrentWindow().destroy()} />;
  } else if (state && kind === "spotify" && payload) {
    body = <SpotifyWindow pending={payload as PendingSpotify} settings={state.settings} queues={state.queues} onDone={afterStart} />;
  } else if (state && kind === "video" && payload) {
    body = <VideoConfirmDialog pending={payload as PendingVideo} settings={state.settings} queues={state.queues} tools={state.tools} tasks={state.tasks} onDone={afterStart} onSettled={() => setSettled(true)} />;
  }
  // Small windows are built hidden too (owner, 2026-11-28): shown once the page has its content and its size.
  const pageReady = !isFlyout(kind) && !!state && (kind === "dl" || (payload !== null && settled) || missing);
  useEffect(() => {
    if (!pageReady) return;
    let alive = true;
    (async () => {
      fitNow.current();
      await sized.current;
      if (alive) api.windowReady(lastSize.current).catch(() => {});
    })();
    return () => {
      alive = false;
    };
  }, [pageReady]);
  // A flyout window is built hidden (M7): show it once its content is drawn, sized and in the right colors.
  const flyReady = isFlyout(kind) && !!state && (kind === "prespeed" || kind === "queues" || state.tasks.some((t) => t.id === id));
  useEffect(() => {
    if (!flyReady) return;
    let alive = true;
    // No requestAnimationFrame / ResizeObserver here: a hidden window doesn't render, so they wait until it's shown.
    // Measuring (getBoundingClientRect) works while hidden: size the window now, then show it.
    (async () => {
      fitNow.current();
      await sized.current;
      // Built ahead of time (no "show=1"): sized, then it stays hidden until a click shows it (2026-11-28).
      if (!alive || new URLSearchParams(location.search).get("show") !== "1") return;
      const win = getCurrentWindow();
      await win.show().catch(() => {});
      await win.setFocus().catch(() => {});
      flyShown = true;
    })();
    return () => {
      alive = false;
    };
  }, [flyReady]);
  // Small windows are solid in every theme (owner, 2026-11-28). The Speed flyout: Figma's flyout fill (#55).
  const background = isFlyout(kind) ? c.frost : (resolved.custom?.winui.base ?? winui[mode].base);
  // Windows' title bar in the same color as the window (owner, 2026-12-20), after every theme change.
  useEffect(() => {
    if (state && !isFlyout(kind) && background.startsWith("#")) api.titleBarColor(background).catch(() => {});
  }, [state === null, kind, background]);
  // 3.04 (owner, 2026-12-27): on Linux a flyout window is see-through (main.rs open_flyout) and its box is drawn here,
  // rounded with the 1 px line of WinDM's other menus (theme.ts `frost`, 8 px like Animate UI's menus); Windows 11
  // rounds and outlines the window itself.
  const linuxFly = IS_LINUX && isFlyout(kind);
  const shell: CSSProperties = linuxFly
    ? { ...vars, background: "transparent", minHeight: "100vh" }
    : { ...vars, background, minHeight: "100vh" };
  return (
    <FluentProvider theme={theme} customStyleHooks_unstable={winuiStyleHooks} style={shell}>
      <div
        ref={box}
        style={linuxFly ? { background, border: frost.border, borderRadius: "8px", overflow: "hidden", boxSizing: "border-box" } : undefined}
      >
        {body}
      </div>
    </FluentProvider>
  );
}
