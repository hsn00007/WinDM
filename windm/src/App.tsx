import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { QueueConfirm } from "./queuemove";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { readText } from "@tauri-apps/plugin-clipboard-manager";
import {
  Button,
  FluentProvider,
  Image,
  makeStyles,
  mergeClasses,
  MessageBar,
  MessageBarActions,
  MessageBarBody,
  MessageBarTitle,
  Text,
  tokens,
  Tooltip,
  useId,
} from "@fluentui/react-components";
import { ask, notify, Toaster } from "./ui/Toast";
import { ThemeButton } from "./ui/ThemeButton";
import { api, AppState, formatBytes, hostOf, listenMainTasks, isPlaylist, isSpotify, isUrl, isWrappedLink, LinkRoute, normalizeUrl, routeLink, sureRoute, Queue, SavedGif, SavedSite, Settings, Task, type AppUpdateState } from "./api";
import { accentVars, applyRootTheme, applyText, buildTheme, captionCloseHover, Mode as ThemeMode, resolveTheme, themeVars, winui } from "./theme";
import { SettingsPopup as SettingsPopupInner } from "./settings";
// Settings shows no download progress: it renders again only when its own props change (launch review M6).
const SettingsPopup = memo(SettingsPopupInner);
import { I } from "./icons";
import { useFolded, useNarrower } from "./page";
import { SpeedPanel } from "./speedpanel";
import type { SvgGrab } from "./svggrabber";
import { HandedLinks } from "./grabber";
import { SiteGrabber } from "./sitegrabber";
import { SchedulerPopup } from "./scheduler";
import { TorrentsPage } from "./torrents";
import { startSpeedSampler } from "./speedstore";
import { taskStore, useLiveNumber } from "./taskstore";

import { DownloaderLists, Mode, progressOf, TorrentLists } from "./home";
import { FileIcon } from "./fileicon";
import { revealRow, type SearchGroup } from "./search";
import { DownloaderHome } from "./downloader";
import { Brand, Section, Sidebar, SidebarButton, SoundButton } from "./sidebar";
import { cue, startSound } from "./sound";
import { useTitleButtons } from "./titlebar";
import { keysOf, pressed, useShortcuts } from "./shortcuts";
import { Keys } from "./ui/Keys";
import { usePageKeys } from "./ui/Table";
import { Field as LinkInput } from "./ui/Field";
import { Button as V2Button } from "./ui/Button";
import { c } from "./theme";
import { SiteGrabberLists } from "./sitegrabber";
import { winuiStyleHooks } from "./controls";
import { ErrorLogPage, errorText, useErrorLog } from "./errorlog";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { motion, MotionConfig } from "motion/react";

// The speed box reads the speeds from the task store, so a running download re-renders only it (M6 part 2).
const downSpeed = (ts: Task[]) => ts.filter((t) => t.status === "downloading").reduce((a, t) => a + t.speed, 0);
// Torrents also send (FEEDBACK #36): shown next to the download speed.
const upSpeedOf = (ts: Task[]) => ts.filter((t) => t.kind === "torrent" && (t.status === "downloading" || t.status === "seeding")).reduce((a, t) => a + (t.upSpeed ?? 0), 0);
// Upload shows in the title bar only while a torrent downloads or seeds (owner, v1.9.9 test #6), even at 0 B/s.
const torrentsActive = (ts: Task[]) => ts.filter((t) => t.kind === "torrent" && (t.status === "downloading" || t.status === "seeding")).length;
function LiveSpeedPanel(p: { compact: boolean; limitKbps: number }) {
  return <SpeedPanel {...p} speed={useLiveNumber(downSpeed)} upSpeed={useLiveNumber(upSpeedOf)} showUp={useLiveNumber(torrentsActive) > 0} />;
}

export type Page = "home" | "settings" | "scheduler" | "grabber" | "svgs" | "gifs";
type Nav = { section: Section; page: "home"; site: "links" | "svgs" | "gifs" | string };
/** Below this window width the sidebar hides by itself and opens over the page (owner: the window shrinks far). */
const NARROW = 720;
/** Below this width the title bar's link row shows a link icon instead of the field (field 140 + Download button). */
const LINK_MIN = 240;

const useStyles = makeStyles({
  // v1.5 frame (approved mockup): a floating sidebar from top to bottom, then the main column with the title bar
  // (page name, page buttons, speed, window buttons) and the page sitting right on the window (no boxes).
  shell: { display: "grid", height: "100vh", overflow: "hidden", position: "relative" },
  sideWrap: { minHeight: 0, display: "flex", flexDirection: "column" },
  // Narrow window: the sidebar opens over the page (owner, FEEDBACK #106), solid in every theme: the Acrylic brush's
  // own FallbackColor, what Windows draws when a flyout can't be see-through. In the see-through theme the blur didn't
  // work in the real app and the page's text showed through (#143, owner: "solid when the blur can't work"). Same
  // padding as the docked sidebar (6 / 8 / 8 px).
  sideOverlay: {
    position: "absolute",
    zIndex: 20,
    top: 0,
    left: 0,
    bottom: 0,
    width: "240px",
    "& > nav": { backgroundColor: "var(--windm-acrylic-fallback)", boxShadow: tokens.shadow28 },
  },
  // v2 (Figma "Title bar", 52 px): page name, link field + Download (Downloader), panel button, speed, window buttons.
  mainCol: { display: "grid", gridTemplateRows: "52px 1fr", minWidth: 0, minHeight: 0 },
  titleBar: { display: "flex", alignItems: "center", gap: "10px", paddingLeft: "16px", userSelect: "none", minWidth: 0 },
  linkRow: { flex: 1, display: "flex", alignItems: "center", gap: "10px", minWidth: "80px" },
  // Narrow window (owner, FEEDBACK #105): the field folds into a link icon; the icon opens the field across the title
  // bar (page name and buttons step aside, like File Explorer's search), Enter / Esc / clicking away folds it again.
  linkFolded: { minWidth: "32px" },
  linkOpen: { minWidth: 0, overflow: "hidden" },
  link: { flex: 1, minWidth: 0 },
  titleLeft: { display: "flex", alignItems: "center", gap: "2px", flexShrink: 0, marginRight: "8px" },
  pageTitle: {
    fontSize: "15px",
    lineHeight: "20px",
    fontWeight: tokens.fontWeightSemibold,
    overflow: "hidden",
    textOverflow: "ellipsis",
    whiteSpace: "nowrap",
    minWidth: 0,
  },
  drag: { flex: 1, alignSelf: "stretch", minWidth: "8px" },
  // Windows' own caption buttons are 46 px wide; they sit at the top of the 48 px title bar.
  caption: { display: "flex", alignSelf: "flex-start", height: "40px", flexShrink: 0, marginLeft: "4px" },
  captionBtn: {
    width: "46px",
    height: "100%",
    border: "none",
    background: "transparent",
    color: tokens.colorNeutralForeground1,
    display: "flex",
    alignItems: "center",
    justifyContent: "center",
    fontSize: "16px",
    cursor: "default",
    ":hover": { backgroundColor: "var(--windm-subtle-hover)" },
  },
  close: { ":hover": { backgroundColor: captionCloseHover, color: "#ffffff" } },
  // v2 content area (Figma "Card"): a lighter layer with a rounded top-left corner, under the title bar.
  main: {
    display: "flex",
    flexDirection: "column",
    gap: "10px",
    padding: "8px 12px 0",
    minWidth: 0,
    minHeight: 0,
    overflow: "hidden",
    backgroundColor: c.tableArea,
    borderTopLeftRadius: "12px",
  },
  // Error log (Open, Solved, Activity): its entries are cards, so no gray panel around them (owner, 2026-11-28).
  mainPlain: { backgroundColor: "transparent" },
  // Settings and Scheduler: frosted pop-ups over WinDM (owner's reference)
  dim: { position: "absolute", inset: 0, zIndex: 30, backgroundColor: "var(--windm-smoke)", display: "flex", alignItems: "center", justifyContent: "center", padding: "24px" },
});

/** A copied magnet link is already in the list when a torrent with the same info hash exists. */
function alreadyAdded(link: string, tasks: Task[]) {
  if (tasks.some((x) => x.url === link)) return true;
  const hash = /xt=urn:btih:([a-z0-9]+)/i.exec(link)?.[1]?.toLowerCase();
  return !!hash && tasks.some((x) => x.infoHash?.toLowerCase() === hash);
}

export interface Prefill {
  kind: "torrent";
  url: string;
  nonce: number;
}

type Popup = "settings" | "scheduler" | null;

/** An error toast's line: the file (a link becomes its site), then the message's first sentence, without links. */
function shortError(place: string, message: string) {
  const where = /^https?:\/\//i.test(place) ? hostOf(place) : place;
  const text = message.replace(/\s*\(?https?:\/\/\S+\)?/g, "").trim();
  const first = text.match(/^.*?[.!?](\s|$)/)?.[0].trim() ?? text;
  const line = first.length > 90 ? `${first.slice(0, 89)}…` : first;
  return where ? `${where} · ${line}` : line;
}

export function App() {
  // Cuelume interface sounds (motion test build, sound.ts).
  useEffect(() => startSound(), []);
  // Settings › Appearance can hide the title bar's sound and theme buttons (owner, 2026-11-28 late).
  const titleButtons = useTitleButtons();
  const s = useStyles();
  const [titleSlot, setTitleSlot] = useState<HTMLDivElement | null>(null);
  const [state, setState] = useState<AppState | null>(null);
  // Background errors (downloads, video, torrents, browser) show one toast; all errors go to the Error log.
  const [errors, setErrors] = useErrorLog((e, toast) => {
    if (!toast) return;
    const title = e.area === "Downloader" || e.area === "Video" || e.area === "Music" ? "Download failed" : `${e.area} error`;
    // Animate UI toast (ui/Toast), with the error icon; the Error log keeps the details and Copy.
    // One short line, no links (owner, FEEDBACK #162 / #163): the full message stays in the Error log.
    notify.error(title, shortError(e.place, e.message), { label: "Error log", onClick: () => setShowErrors(true) });
  });
  // Where we are: section (switcher) and, in the Site grabber, the view or saved site. Kept in a history so the
  // back / forward arrows work.
  const [navStack, setNavStack] = useState<{ list: Nav[]; i: number }>({ list: [{ section: "downloader", page: "home", site: "links" }], i: 0 });
  const nav = navStack.list[navStack.i];
  const [showErrors, setShowErrors] = useState(false);
  const [link, setLink] = useState("");
  const go = useCallback((n: Partial<Nav>) => {
    setShowErrors(false);
    setNavStack((st) => {
      const cur = st.list[st.i];
      const next = { ...cur, ...n };
      if (next.section === cur.section && next.site === cur.site) return st;
      const list = [...st.list.slice(0, st.i + 1), next].slice(-50);
      return { list, i: list.length - 1 };
    });
  }, []);
  const mode: Mode = nav.section === "torrents" ? "torrents" : "downloader";
  // Settings and Scheduler are pop-ups over the page now (owner, v1.5).
  const [popup, setPopup] = useState<Popup>(null);
  const [settingsPage, setSettingsPage] = useState<string | undefined>(undefined);
  const setPage = useCallback(
    (p: Page) => {
      if (p === "grabber" || p === "svgs" || p === "gifs") go({ section: "site", site: p === "grabber" ? "links" : p });
      else if (p === "settings" || p === "scheduler") setPopup(p);
      else setPopup(null);
    },
    [go],
  );
  const setMode = useCallback((m: Mode) => go({ section: m }), [go]);
  // Sidebar: hide/show button; it goes away by itself in a narrow window and then opens over the page.
  const [sidebarOpen, setSidebarOpen] = useState(() => {
    try {
      return localStorage.getItem("windm-sidebar") !== "closed";
    } catch {
      return true;
    }
  });
  const [narrow, setNarrow] = useState(() => window.innerWidth < NARROW);
  // Very narrow: the title bar keeps the logo, the sidebar button, the page name, the speed icon and the window buttons.
  // 680 (was 560): below it the full speed meter (184 px) squeezed the page name and the panel button to nothing
  // (FEEDBACK #105).
  const tiny = useNarrower(680);
  const [peek, setPeek] = useState(false);
  // FEEDBACK #105: the link row's width decides whether the field fits (it is flex 1 whether folded or not, so the
  // measure doesn't flip back and forth).
  const [linkRowEl, setLinkRowEl] = useState<HTMLDivElement | null>(null);
  const [linkOpen, setLinkOpen] = useState(false);
  const linkFold = useFolded(linkRowEl, LINK_MIN, linkOpen);
  // The Site grabber's page link field folds the same way (grabber.tsx); while it's open it covers the title bar.
  const [siteCover, setSiteCover] = useState(false);
  useEffect(() => {
    if (!linkFold) setLinkOpen(false);
  }, [linkFold]);
  useEffect(() => {
    const onResize = () => setNarrow(window.innerWidth < NARROW);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  const toggleSidebar = () => {
    if (narrow) return setPeek((p) => !p);
    setSidebarOpen((o) => {
      try {
        localStorage.setItem("windm-sidebar", o ? "closed" : "open");
      } catch {
        /* only a convenience */
      }
      return !o;
    });
  };
  const showSidebar = narrow ? peek : sidebarOpen;
  // The information panel under the table (Downloader: General; Torrents: all tabs), hidden/shown from the title bar.
  const [panels, setPanels] = useState<Record<Mode, boolean>>(() => {
    try {
      return { downloader: true, torrents: true, ...JSON.parse(localStorage.getItem("windm-panels") ?? "{}") };
    } catch {
      return { downloader: true, torrents: true };
    }
  });
  const togglePanel = (m: Mode) =>
    setPanels((p) => {
      const next = { ...p, [m]: !p[m] };
      try {
        localStorage.setItem("windm-panels", JSON.stringify(next));
      } catch {
        /* only a convenience */
      }
      return next;
    });
  const [dlFilter, setDlFilter] = useState("all");
  /** The queue the Scheduler opens on (More → Queue settings…). */
  const [schedulerQueue, setSchedulerQueue] = useState<string | undefined>(undefined);
  const [tFilter, setTFilter] = useState("all");
  const [query, setQuery] = useState("");
  const [shownCount, setShownCount] = useState<number | null>(null);
  const [savedSites, setSavedSites] = useState<SavedSite[]>([]);
  const [savedGifs, setSavedGifs] = useState<SavedGif[]>([]);
  const searching = query.trim() !== "";
  useEffect(() => {
    if (!searching) return;
    api.savedSites().then(setSavedSites).catch(() => {});
    api.listGifs().then(setSavedGifs).catch(() => {});
  }, [searching]);
  const [systemDark, setSystemDark] = useState(() => window.matchMedia("(prefers-color-scheme: dark)").matches);
  const [maximized, setMaximized] = useState(false);
  const [clip, setClip] = useState<string | null>(null);
  const [seenClips, setSeenClips] = useState<string[]>(() => {
    try {
      return JSON.parse(localStorage.getItem("windm-seen-links") ?? "[]");
    } catch {
      return [];
    }
  });
  const markSeen = (link: string) =>
    setSeenClips((list) => {
      const next = [link, ...list.filter((x) => x !== link)].slice(0, 50);
      try {
        localStorage.setItem("windm-seen-links", JSON.stringify(next));
      } catch {
        /* only a convenience */
      }
      return next;
    });
  const [prefill, setPrefill] = useState<Prefill | null>(null);
  // Every way in opens a small window of its own, like the browser's (owner, 2026-11-28, pop-ups plan part 1):
  // a file link → Add download, a playlist → Download playlist, a Spotify link → Download audio, a video → Download video.
  const openAdd = (u: string) => api.openAddWindow(u).catch((e) => notify.error("Couldn't open the Add download window", String(e)));
  const openVideo = (u: string) =>
    (isSpotify(u) ? api.openSpotifyWindow(u) : isPlaylist(u) ? api.openPlaylistWindow(u) : api.openVideoWindow(u)).catch((e) => notify.error("Couldn't open the download window", String(e)));
  const [pending, setPending] = useState<{ title: string; action: string; until: number } | null>(null);
  // The download window is a window of its own (owner, v1.4).
  const setWindowId = (id: string | null) => {
    if (id) api.openDownloadWindow(id).catch(() => {});
  };
  const [handed, setHanded] = useState<HandedLinks | null>(null);
  const [grabAuto, setGrabAuto] = useState<{ url: string; nonce: number } | null>(null);
  const [svgGrab, setSvgGrab] = useState<SvgGrab | null>(null);
  useEffect(() => {
    api.lastSvgs().then((g) => g && setSvgGrab(g)).catch(() => {});
  }, []);
  // Browser downloads waiting in the "Download file" window, oldest first.
  const [now, setNow] = useState(Date.now());
  // Torrent speed history for the Speed graph lives in its own store (speedstore.ts): only the graph re-renders each
  // second, not the whole app (launch review M6).
  const tasksRef = useRef<Task[]>([]);
  useEffect(() => startSpeedSampler(taskStore.get), []);

  const refresh = useCallback(
    () =>
      api.getState().then((s) => {
        taskStore.set(s.tasks);
        setState(s);
      }),
    [],
  );

  useEffect(() => {
    refresh();
    const subs = [
      // The extension's "Download video" button / right-click: open the video window.
      listen<string>("open-video", (e) => openVideo(normalizeUrl(e.payload))),
      listen<Queue[]>("queues", (e) => setState((st) => (st ? { ...st, queues: e.payload } : st))),
      // A queue or a download finished and WinDM will close / sleep / shut down: show a countdown with Cancel.
      listen<{ title: string; action: string; seconds: number }>("pending-action", (e) =>
        setPending({ title: e.payload.title, action: e.payload.action, until: Date.now() + e.payload.seconds * 1000 }),
      ),
      listen<SvgGrab>("open-svgs", (e) => {
        setSvgGrab(e.payload);
        setPopup(null);
        setPage("svgs");
      }),
      // The extension pop-up (phase 8): Settings › Browser, and Grab page in the Site grabber.
      // The browser add-on changed a setting it shares with WinDM (Settings › Browser): take it, so the next save
      // from this window doesn't put the old value back.
      listen<Settings>("settings-changed", (e) => setState((old) => (old ? { ...old, settings: e.payload } : old))),
      // Automatic app updates (owner, 2026-11-30): "Update ready · Restart now" (closing it = Later: it installs when
      // WinDM quits); with Update automatically off, only "a new version is available".
      listen<AppUpdateState>("app-update", (e) => {
        const u = e.payload;
        if (u.state === "ready")
          ask({ id: "app-update", title: `Update ready · WinDM ${u.version}`, description: "It installs when you quit WinDM, or now:", action: { label: "Restart now", onClick: () => void api.appUpdateInstall() }, timeout: 30000, onClose: () => {} });
        else if (u.state === "available") notify.info(`WinDM ${u.version} is available`, "A new version is out.", { label: "Download", onClick: () => void api.appUpdateDownload() });
        else if (u.state === "waiting") notify.info(`WinDM ${u.version} installs when the downloads finish`, "WinDM restarts by itself then.");
      }),
      listen<string>("open-settings", (e) => {
        setSettingsPage(e.payload);
        setPopup("settings");
      }),
      listen<string>("open-grab", (e) => {
        setPopup(null);
        go({ section: "site", site: "links" });
        setGrabAuto({ url: e.payload, nonce: Date.now() });
      }),
      listen<HandedLinks>("open-links", (e) => {
        setHanded(e.payload);
        setPopup(null);
        setPage("grabber");
      }),
      // Started from a magnet link or .torrent file (Windows "Open with" / protocol handler).
      listen<string>("open-torrent", (e) => openTorrent(e.payload)),
      // Add download (its own window) started a download with the download window turned off.
      listen<string>("windm-added", (e) => notify.success("Added to Downloads", e.payload)),
      listen<Task>("task-finished", (e) => {
        const t = e.payload;
        // Cuelume (motion test build): one cue when a download ends.
        if (t.status === "completed") cue("success");
        else if (t.status === "failed") cue("error");
        // failures show the error toast (errors.rs → error-logged)
        if (t.status === "completed") notify.success("Download complete", t.fileName, { label: "Open", onClick: () => api.open(t.id, false).catch(() => {}) });
        refresh();
      }),
    ];
    // Drop .torrent files on the window to add them.
    const unDrop = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type !== "drop") return;
      const file = e.payload.paths.find((p) => p.toLowerCase().endsWith(".torrent"));
      if (file) openTorrent(file);
    });
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const onMq = () => setSystemDark(mq.matches);
    mq.addEventListener("change", onMq);
    const win = getCurrentWindow();
    const unResize = win.onResized(() => win.isMaximized().then(setMaximized));
    // WinDM can open maximized (it was left that way, winplace.rs): the button shows Restore from the start.
    win.isMaximized().then(setMaximized);
    const unTasks = listenMainTasks(setState, refresh);
    return () => {
      unTasks();
      subs.forEach((p) => p.then((f) => f()));
      mq.removeEventListener("change", onMq);
      unResize.then((f) => f());
      unDrop.then((f) => f());
    };
  }, [refresh]);

  const settings = state?.settings;
  // Settings reads only these parts of the state.
  const settingsState = useMemo(
    () => (state ? { ...state, tasks: [] } : null),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [state?.settings, state?.tools, state?.accent, state?.platform, state?.queues],
  );
  const closeSettings = useCallback(() => {
    setPopup(null);
    setSettingsPage(undefined);
  }, []);
  const saveSettings = useCallback((st: Settings) => {
    setState((old) => (old ? { ...old, settings: st } : old));
    api.setSettings(st);
  }, []);
  // Built-in themes or the owner's Custom one (Appearance page): one rule for every window (theme.ts resolveTheme).
  const resolved = resolveTheme(settings, systemDark, state?.accent ?? null);
  const themeMode: ThemeMode = resolved.mode;
  const customKey = JSON.stringify(resolved.custom?.palette ?? null);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const theme = useMemo(() => buildTheme(themeMode, resolved.palette), [themeMode, state?.accent, customKey]);
  const isWindows = state?.platform === "windows";

  useEffect(() => {
    if (!settings) return;
    getCurrentWindow()
      .setTheme(settings.theme === "system" ? null : settings.theme === "light" ? "light" : "dark")
      .catch(() => {});
  }, [settings?.theme]);

  // Offer to download a link when one is copied (checked when WinDM gets focus). The page's focus event doesn't always
  // fire in WebView2, so the window's own focus event is used too; the list is read from tasksRef so a download's
  // progress doesn't read the clipboard every tick (launch review B3).
  useEffect(() => {
    if (!settings?.clipboardWatch) return;
    const check = () =>
      readText()
        .then((text) => {
          const t = text?.trim();
          if (t && isUrl(t) && !seenClips.includes(t) && !alreadyAdded(t, tasksRef.current) && !ignoredSite(t, ignoreRef.current)) setClip(t);
        })
        .catch(() => {});
    check();
    window.addEventListener("focus", check);
    const unFocus = getCurrentWindow().onFocusChanged(({ payload }) => payload && check());
    return () => {
      window.removeEventListener("focus", check);
      unFocus.then((f) => f());
    };
  }, [settings?.clipboardWatch, seenClips]);
  // General › Copied links to ignore (Round H): read through a ref, so editing the list doesn't re-read the clipboard.
  const ignoreRef = useRef<string[]>([]);
  ignoreRef.current = settings?.clipboardIgnore ?? [];


  const startLink = async (raw: string, known?: LinkRoute) => {
    let url = normalizeUrl(raw);
    // v1.6: a wrapped link (thunder://…) opens as the link it hides
    if (isWrappedLink(url)) url = await api.resolveLink(url).then((r) => r.url).catch(() => url);
    const route = known ?? (await routeLink(url));
    if (route === "file") openAdd(url);
    else if (route === "video") openVideo(url);
    else if (route === "site") {
      go({ section: "site", site: "links" });
      setGrabAuto({ url, nonce: Date.now() });
    } else openTorrent(url);
  };
  // The copied-link offer says where the link will open. Only for links that download (a file, a video, a torrent):
  // a web page (Site grabber) or a link WinDM can't tell about gets no toast (owner, 2026-11-29).
  // The route is kept with its link, so a new copied link never shows the last link's button.
  const [clipRouted, setClipRouted] = useState<{ link: string; route: LinkRoute } | null>(null);
  const clipRoute = clipRouted && clipRouted.link === clip ? clipRouted.route : null;
  useEffect(() => {
    if (!clip) return;
    const link = clip;
    sureRoute(normalizeUrl(link))
      .catch(() => null)
      .then((r) => {
        if (r && r !== "site") setClipRouted({ link, route: r });
        else {
          markSeen(link);
          setClip((c) => (c === link ? null : c));
        }
      });
  }, [clip]);
  // The copied-link offer is a toast like the others (owner, v1.9.2 #97: the old bar didn't match the design). It
  // waits 20 seconds; closing it or letting it run out doesn't offer that link again.
  useEffect(() => {
    if (!clip || !clipRoute) return;
    const link = clip;
    ask({
      id: "copied-link",
      title: "Link copied",
      description: hostOf(link),
      timeout: 20000,
      action: {
        label: clipRoute === "torrent" ? "Add torrent" : clipRoute === "video" ? "Download video" : "Download",
        onClick: () => startLink(link, clipRoute),
      },
      onClose: () => {
        markSeen(link);
        setClip((c) => (c === link ? null : c));
      },
    });
  }, [clip, clipRoute]);

  // Countdown for a "when finished" action (shut down / sleep / close).
  useEffect(() => {
    if (!pending) return;
    const timer = setInterval(() => {
      setNow(Date.now());
      if (Date.now() >= pending.until) setPending(null);
    }, 1000);
    return () => clearInterval(timer);
  }, [pending]);

  function openTorrent(src: string) {
    setPopup(null);
    go({ section: "torrents" });
    setPrefill({ kind: "torrent", url: src, nonce: Date.now() });
  }

  const openSettings = (anchor?: string) => {
    setPopup("settings");
    if (anchor) setTimeout(() => document.getElementById(anchor)?.scrollIntoView({ behavior: "smooth", block: "start" }), 80);
  };
  // Keyboard shortcuts of the main window (Settings › Keyboard shortcuts, shortcuts.ts): not while typing in a field or
  // while a dialog / menu is open (usePageKeys).
  useShortcuts();
  usePageKeys((e) => {
    const hit = (id: Parameters<typeof pressed>[0], run: () => void) => pressed(id, e) && (e.preventDefault(), run(), true);
    const field = (start: string) => (document.querySelector(`input[placeholder^="${start}"]`) as HTMLInputElement | null)?.focus();
    hit("add", () => openAdd("")) ||
      hit("search", () => field("Search")) ||
      hit("settings", () => setPopup("settings")) ||
      hit("downloader", () => switchSection("downloader")) ||
      hit("torrents", () => switchSection("torrents")) ||
      hit("site", () => switchSection("site")) ||
      hit("paste", () =>
        readText()
          .then((t) => {
            if (!t?.trim()) return;
            setLinkOpen(true);
            setLink(t.trim());
            setTimeout(() => field("Paste"), 50);
          })
          .catch(() => {}),
      );
  });
  // Esc closes Settings / Scheduler wherever the focus is (owner, 2026-11-28 late: opened with Ctrl+, the focus wasn't
  // inside, so Esc did nothing). An open drop-down or menu inside closes first; editing a shortcut catches Esc itself.
  useEffect(() => {
    if (!popup) return;
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || document.querySelector('[role="menu"], [role="listbox"]')) return;
      setPopup(null);
    };
    window.addEventListener("keydown", esc);
    return () => window.removeEventListener("keydown", esc);
  }, [popup]);
  const switchSection = (sec: Section) => {
    setQuery("");
    go({ section: sec });
    setPeek(false);
  };

  const w = { ...winui[themeMode], ...(resolved.custom?.winui ?? {}) };
  const vars = themeVars(themeMode, resolved.custom);
  // Dialogs, menus and tooltips render outside the FluentProvider's element (in a portal), so the WinUI colors
  // must also be on the page root, or their fields and buttons lose the see-through look.
  const rootVars = { ...vars, ...accentVars(theme) };
  const varsKey = JSON.stringify(rootVars) + themeMode;
  useEffect(() => {
    applyRootTheme(rootVars, themeMode === "dark");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [varsKey]);
  // Settings › Appearance › Font and Size (theme.ts applyText).
  useEffect(() => {
    applyText(settings?.fontFamily, settings?.uiSize);
  }, [settings?.fontFamily, settings?.uiSize]);
  // "Frosted surfaces" off: dialogs and pop-ups solid, no blur (global.css, data-solid-surfaces).
  useEffect(() => {
    document.documentElement.toggleAttribute("data-solid-surfaces", settings?.frostedSurfaces === false);
  }, [settings?.frostedSurfaces]);

  const tasks = state?.tasks ?? [];
  tasksRef.current = tasks;

  // A failed download that is tried again jumps to Downloading without a sign: say so (FEEDBACK #165).
  const lastStatus = useRef(new Map<string, Task["status"]>());
  useEffect(() => {
    const before = lastStatus.current;
    const again = state?.tasks.filter((t) => t.kind !== "torrent" && before.get(t.id) === "failed" && (t.status === "queued" || t.status === "downloading")) ?? [];
    lastStatus.current = new Map((state?.tasks ?? []).map((t) => [t.id, t.status]));
    if (!again.length) return;
    const show = () => {
      go({ section: "downloader" });
      setDlFilter("all");
      revealRow(again[0].id);
    };
    notify.info("Started again", again.length === 1 ? again[0].fileName : `${again.length} downloads`, { label: "Show", onClick: show });
  }, [state?.tasks, go]);

  // Mica shows through a transparent page on Windows 11; elsewhere use WinUI's solid base color.
  // Solid (default) and Light: WinUI's solid base, like the Figma frames. Only "Frosted" (stored as glass) lets Mica show
  // (a light theme over dark Mica was unreadable when Windows itself is dark).
  const background = isWindows && settings?.theme === "glass" ? "transparent" : w.base;
  // Dialogs dim the page without a blur in the see-through theme (tailwind.css, "data-see-through").
  useEffect(() => {
    document.documentElement.toggleAttribute("data-see-through", background === "transparent");
  }, [background]);
  const win = getCurrentWindow();
  const canBack = navStack.i > 0;
  const canForward = navStack.i < navStack.list.length - 1;
  const siteTitle = nav.site === "links" ? "Site grabber" : nav.site === "svgs" ? "SVGs" : nav.site === "gifs" ? "GIFs & stickers" : nav.site;
  const title = showErrors ? "Error log" : nav.section === "downloader" ? "Downloader" : nav.section === "torrents" ? "Torrents" : siteTitle;
  const closeSide = () => setPeek(false);
  // The opened link field covers the title bar (FEEDBACK #105).
  const covering = !showErrors && (nav.section === "downloader" || nav.section === "torrents" ? linkFold && linkOpen : nav.section === "site" && nav.site === "links" && siteCover);
  // The theme button in the title bar (owner, v1.9.2 phase 3).
  const saveTheme = (theme: Settings["theme"]) => {
    if (!state) return;
    const st = { ...state.settings, theme };
    setState({ ...state, settings: st });
    api.setSettings(st);
  };

  // Search on every page (owner, FEEDBACK #94): the drop-down under the search box. Saved sites and GIFs are read
  // when a search starts.
  const ql = query.trim().toLowerCase();
  const has = (x: string) => x.toLowerCase().includes(ql);
  const taskItem = (t: Task) => ({ key: t.id, name: t.fileName, sub: progressOf(t).label + (t.total ? ` · ${formatBytes(t.total)}` : ""), icon: <FileIcon task={t} size={16} /> });
  const searchGroups: SearchGroup[] = !ql
    ? []
    : [
        { id: "downloads", label: "Downloads", items: tasks.filter((t) => t.kind !== "torrent" && (has(t.fileName) || has(t.url))).map(taskItem) },
        // Torrents get the Torrents page's own row icon (owner, v1.9.5 test #5).
        { id: "torrents", label: "Torrents", items: tasks.filter((t) => t.kind === "torrent" && has(t.fileName)).map((t) => ({ ...taskItem(t), icon: <I.Magnet size={16} /> })) },
        { id: "sites", label: "Saved sites", items: savedSites.filter((x) => has(x.site)).map((x) => ({ key: x.site, name: x.site, sub: `${x.count} ${x.count === 1 ? "file" : "files"}`, icon: <I.Site size={16} /> })) },
        { id: "gifs", label: "GIFs & stickers", items: savedGifs.filter((g) => has(g.name)).map((g) => ({ key: g.path, name: g.name, sub: g.site, icon: <I.Gif size={16} /> })) },
      ];
  // The page you're on comes first.
  const here = nav.section === "downloader" ? "downloads" : nav.section === "torrents" ? "torrents" : "sites";
  searchGroups.sort((a, b) => Number(b.id === here) - Number(a.id === here));
  const onSearchPick = (group: string, key: string) => {
    if (group === "downloads") {
      go({ section: "downloader" });
      setDlFilter("all");
      revealRow(key);
    } else if (group === "torrents") {
      go({ section: "torrents" });
      setTFilter("all");
      revealRow(key);
    } else {
      setQuery(""); // the site / GIF pages filter by their own files
      go({ section: "site", site: group === "sites" ? key : "gifs" });
    }
    closeSide();
  };

  const lists =
    nav.section === "downloader" ? (
      <DownloaderLists
        tasks={tasks}
        queues={state?.queues ?? []}
        value={dlFilter}
        onSelect={(v) => {
          if (v === "new-queue") setPopup("scheduler");
          else {
            setDlFilter(v);
            setShowErrors(false); // a list picked while the Error log is open shows that list (owner, v1.9.5 test #3)
          }
          closeSide();
        }}
      />
    ) : nav.section === "torrents" ? (
      <TorrentLists
        tasks={tasks}
        value={tFilter}
        onSelect={(v) => {
          setTFilter(v);
          setShowErrors(false);
          closeSide();
        }}
      />
    ) : (
      <SiteGrabberLists
        value={nav.site}
        query={query}
        onSelect={(v) => {
          go({ site: v });
          closeSide();
        }}
      />
    );

  return (
    <FluentProvider theme={theme} customStyleHooks_unstable={winuiStyleHooks} style={{ ...vars, background, height: "100vh" }}>
      <MotionConfig reducedMotion="user">
      <Toaster />
      <QueueConfirm />
      <div className={s.shell} style={{ gridTemplateColumns: showSidebar && !narrow ? "240px 1fr" : "1fr" }}>
        {showSidebar && (
          <div className={mergeClasses(s.sideWrap, narrow && s.sideOverlay)}>
            <Sidebar
              top={
                <>
                  <Brand />
                  <SidebarButton open={showSidebar} onClick={toggleSidebar} />
                  {titleButtons.sound && <SoundButton />}
                  {state && titleButtons.theme && <ThemeButton theme={state.settings.theme} resolved={themeMode} onChange={saveTheme} />}
                </>
              }
              section={nav.section}
              onSection={switchSection}
              query={query}
              onQuery={setQuery}
              searchPlaceholder={nav.section === "torrents" ? "Search torrents" : nav.section === "site" ? "Search sites" : "Search downloads"}
              searchHere={nav.section === "site" || showErrors ? null : shownCount}
              searchGroups={searchGroups}
              onSearchPick={onSearchPick}
              onSettings={() => {
                setPopup("settings");
                closeSide();
              }}
              onScheduler={() => {
                setPopup("scheduler");
                closeSide();
              }}
              errorCount={errors.filter((x) => !x.solvedIn).length}
              errorsOpen={showErrors}
              onErrors={() => {
                setShowErrors(true);
                closeSide();
              }}
            >
              {lists}
            </Sidebar>
          </div>
        )}
        <div className={s.mainCol} onClick={() => narrow && peek && setPeek(false)}>
          <div className={s.titleBar} data-tauri-drag-region>
            {!showSidebar && !covering && (
              <div className={s.titleLeft} data-tauri-drag-region>
                <Image src="/logo.png" width={16} height={16} alt="WinDM" style={{ marginRight: 8 }} />
                <SidebarButton open={false} onClick={toggleSidebar} />
                {titleButtons.sound && <SoundButton />}
                {state && titleButtons.theme && <ThemeButton theme={state.settings.theme} resolved={themeMode} onChange={saveTheme} />}
              </div>
            )}
            {/* The SVGs page draws its own title with Back (Figma 175036-9904). */}
            {!(nav.section === "site" && nav.site === "svgs" && !showErrors) && !covering && (
              <Text className={s.pageTitle} data-tauri-drag-region>
                {title}
              </Text>
            )}
            {(nav.section === "downloader" || nav.section === "torrents") && !showErrors ? (
              // Torrents (Figma 175016-5451): a magnet / .torrent field and "Add", which opens the Add torrent dialog.
              <div
                ref={setLinkRowEl}
                className={mergeClasses(s.linkRow, linkFold && (linkOpen ? s.linkOpen : s.linkFolded))}
                onBlur={(e) => {
                  // Clicking away folds the field again (the text stays).
                  if (linkOpen && !e.currentTarget.contains(e.relatedTarget as Node | null)) setLinkOpen(false);
                }}
              >
                {linkFold && !linkOpen ? (
                  <>
                    <Tooltip content={nav.section === "torrents" ? "Paste a magnet or .torrent link" : "Paste any link"} relationship="label" withArrow>
                      <V2Button look="icon" icon={nav.section === "torrents" ? <I.Magnet size={14} /> : <I.Link />} onClick={() => setLinkOpen(true)} />
                    </Tooltip>
                    <div className={s.drag} data-tauri-drag-region />
                  </>
                ) : (
                  <motion.div
                    style={{ flex: 1, minWidth: 0, display: "flex", alignItems: "center", gap: 10 }}
                    initial={linkFold ? { clipPath: "inset(0 100% 0 0 round 8px)", opacity: 0.4 } : false}
                    animate={linkFold ? { clipPath: "inset(0 0% 0 0 round 8px)", opacity: 1 } : undefined}
                    transition={{ type: "spring", stiffness: 520, damping: 44 }}
                  >
                <LinkInput
                  autoFocus={linkOpen}
                  className={s.link}
                  value={link}
                  placeholder={nav.section === "torrents" ? "Paste a magnet or .torrent link" : "Paste any link"}
                  contentBefore={nav.section === "torrents" ? <I.Magnet size={14} /> : <I.Link />}
                  // A small hint of the shortcut while the field is empty (owner, 2026-11-28 late: minimal).
                  contentAfter={link ? undefined : <Keys keys={keysOf("paste")} hint />}
                  onChange={(_, d) => setLink(d.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && link.trim()) {
                      // FEEDBACK #31: the same Enter would otherwise reach the window that opens and close it again.
                      e.preventDefault();
                      e.stopPropagation();
                      nav.section === "torrents" ? openTorrent(link.trim()) : startLink(link.trim());
                      setLink("");
                      setLinkOpen(false);
                    } else if (e.key === "Escape" && linkOpen) {
                      e.preventDefault();
                      setLinkOpen(false);
                    }
                  }}
                />
                {(!tiny || covering) && (
                  <V2Button
                    disabled={!link.trim()}
                    onClick={() => {
                      nav.section === "torrents" ? openTorrent(link.trim()) : startLink(link.trim());
                      setLink("");
                      setLinkOpen(false);
                    }}
                  >
                    {nav.section === "torrents" ? "Add" : "Download"}
                  </V2Button>
                )}
                </motion.div>
                )}
              </div>
            ) : nav.section === "site" && (nav.site === "links" || nav.site === "svgs") && !showErrors ? (
              // Figma 175019-6428 / 175036-9440: the page link field, Grab, Clear page and How deep sit in the title bar;
              // the Site grabber page fills this slot (it keeps its own state).
              <div className={mergeClasses(s.linkRow, s.linkFolded)} ref={setTitleSlot} />
            ) : (
              <div className={s.drag} data-tauri-drag-region />
            )}
            {!showErrors && (nav.section === "downloader" || nav.section === "torrents") && !tiny && !covering && (
              <Tooltip content={panels[mode] ? "Hide information panel" : "Show information panel"} relationship="label" withArrow>
                <V2Button look="icon" icon={<I.Panel />} aria-pressed={panels[mode]} onClick={() => togglePanel(mode)} />
              </Tooltip>
            )}
            {!covering && (
              // Its panel is drawn on a top layer (z-index 1000) so it opens over the page; with Settings or the
              // Scheduler open it stays under their dim and can't open (owner, 2026-11-29).
              <div style={popup ? { position: "relative", zIndex: 0, pointerEvents: "none" } : { display: "contents" }}>
                <LiveSpeedPanel compact={tiny} limitKbps={settings ? (settings.altEnabled ? settings.altDownKbps : settings.speedLimitKbps) : 0} />
              </div>
            )}
            <div className={s.caption}>
              <button className={s.captionBtn} aria-label="Minimize" onClick={() => win.minimize()}>
                <I.WinMinimize />
              </button>
              <button className={s.captionBtn} aria-label={maximized ? "Restore" : "Maximize"} onClick={() => win.toggleMaximize()}>
                {maximized ? <I.WinRestore /> : <I.WinMaximize />}
              </button>
              <button className={mergeClasses(s.captionBtn, s.close)} aria-label="Close" onClick={() => win.close()}>
                <I.WinClose />
              </button>
            </div>
          </div>
          <main className={mergeClasses(s.main, showErrors && s.mainPlain)}>
            {pending && (
              <MessageBar intent="warning">
                <MessageBarBody>
                  <MessageBarTitle>{pending.title}</MessageBarTitle>
                  {({ exit: "WinDM closes", sleep: "The PC goes to sleep", shutdown: "The PC shuts down" } as Record<string, string>)[pending.action] ?? ""} in{" "}
                  {Math.max(0, Math.ceil((pending.until - now) / 1000))} s
                </MessageBarBody>
                <MessageBarActions>
                  <Button
                    appearance="primary"
                    onClick={() => {
                      api.cancelQueueAction();
                      setPending(null);
                    }}
                  >
                    Cancel
                  </Button>
                </MessageBarActions>
              </MessageBar>
            )}
            {showErrors ? (
              <ErrorLogPage list={errors} setList={setErrors} />
            ) : !state ? (
              <Text>Loading…</Text>
            ) : nav.section === "site" ? (
              <SiteGrabber
                view={nav.site}
                titleSlot={(nav.site === "links" || nav.site === "svgs") && !showErrors ? titleSlot : null}
                onCover={setSiteCover}
                state={state}
                handed={handed}
                auto={grabAuto}
                svgGrab={svgGrab}
                query={query}
                onOpenSite={(site) => go({ site })}
                onSvgs={(g) => {
                  setSvgGrab(g);
                  go({ site: "svgs" });
                }}
                onClearSvgs={() => {
                  setSvgGrab(null);
                  go({ site: "links" });
                }}
                onBack={() => (canBack ? setNavStack((st) => ({ ...st, i: Math.max(0, st.i - 1) })) : go({ site: "links" }))}
                onStarted={(id) => (state.settings.showDownloadWindow ? setWindowId(id) : notify.success("Added to Downloads", state.tasks.find((t) => t.id === id)?.fileName))}
              />
            ) : mode === "downloader" ? (
              <DownloaderHome
                tasks={tasks}
                filter={dlFilter}
                query={query}
                queues={state.queues}
                showPanel={panels.downloader}
                onAdd={() => openAdd("")}
                openWindow={setWindowId}
                onCount={setShownCount}
                onQueueSettings={(id) => {
                  setSchedulerQueue(id);
                  setPopup("scheduler");
                }}
                onQueueDeleted={() => setDlFilter("all")}
              />
            ) : (
              <TorrentsPage state={state} prefill={prefill} onPrefillUsed={() => setPrefill(null)} filter={tFilter} query={query} showPanel={panels.torrents} openSettings={() => openSettings()} onCount={setShownCount} />
            )}
          </main>
        </div>
        {popup && state && (
          <div
            className={s.dim}
            onClick={(e) => {
              if (e.target === e.currentTarget) setPopup(null);
            }}
            onKeyDown={(e) => e.key === "Escape" && setPopup(null)}
          >
            {popup === "settings" ? (
              <SettingsPopup state={settingsState ?? state} refresh={refresh} initialPage={settingsPage} onClose={closeSettings} save={saveSettings} />
            ) : (
              <SchedulerPopup state={state} refresh={refresh} initialQueue={schedulerQueue} onClose={() => {
                setPopup(null);
                setSchedulerQueue(undefined);
              }} />
            )}
          </div>
        )}
      </div>
      </MotionConfig>
    </FluentProvider>
  );
}

/** A copied link from a site on General › Copied links to ignore (the site itself or one under it). */
function ignoredSite(link: string, sites: string[]) {
  let host = "";
  try {
    host = new URL(link).hostname.toLowerCase().replace(/^www\./, "");
  } catch {
    return false;
  }
  return sites.map((s) => s.replace(/^www\./, "")).some((s) => host === s || host.endsWith("." + s));
}
