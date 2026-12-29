// Settings pop-up, final design (owner approved 2026-11-29, Figma "Settings — final (owner's colors)",
// (design reference) docs/plans/settings-final.md).
// Sidebar: search, then three groups of pages split by a line (no group headings). Pages of cards; a few rows open a
// page of their own (‹ back). Search (frame 13) lists matching rows from every page, grouped by page; › jumps there.
// Every row's words live in ROWS below, so the page and the search can't say different things.
// Built in rounds (docs/plans/settings-build-plan.md): a row shows up only in the round that makes it work.
import { c } from "./theme";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Slider } from "@fluentui/react-components";
import { getVersion } from "@tauri-apps/api/app";
import { Spinner } from "./ui/Spinner";
import { Switch } from "./ui/Toggles";
import { api, AppState, Settings, type AppUpdateState, type ToolCheck } from "./api";
import { UpdateCard } from "./appupdate";
import { listen } from "@tauri-apps/api/event";
import { pickFolder } from "./pages";
import { ColorField, Field, NumberField, numberText, Option, Select, TimeField } from "./ui/Field";
import { I, iconsAnimate, setIconsAnimate } from "./icons";
import { SideDivider, SideItem, SideNav } from "./sidebar";
import { Switcher } from "./ui/Switcher";
import { Button } from "./ui/Button";
import { Group, PageTitle, Pane, Row, Sub } from "./ui/Pane";
import { setSound, setSoundGroup, SOUND_GROUPS, soundGroupOn, soundOn, type SoundGroup } from "./sound";
import { setTitleButtonShown, titleButtonShown } from "./titlebar";
import { ShortcutsPage } from "./shortcutspage";
import { FontPage } from "./fontpage";
import { SiteLimits, SiteList, SitesToSkip } from "./sitesskip";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { ask } from "./ui/Toast";
import { keysOf, SHORTCUTS, type ShortcutId } from "./shortcuts";
import { useNarrower } from "./page";
import { bySystem, IS_LINUX } from "./platform";
import { notify } from "./ui/Toast";

type PageId = "general" | "appearance" | "notifications" | "shortcuts" | "downloads" | "speed" | "torrents" | "video" | "browser" | "advanced" | "about";
type SubId = "font" | "notifications" | "sounds" | "tools";
const PAGES: { id: PageId; label: string; icon: JSX.Element }[][] = [
  [
    { id: "general", label: "General", icon: <I.PageGeneral size={16} /> },
    { id: "appearance", label: "Appearance", icon: <I.PageAppearance /> },
    { id: "notifications", label: "Notifications & sounds", icon: <I.PageNotifications /> },
    { id: "shortcuts", label: "Keyboard shortcuts", icon: <I.PageKeyboard /> },
  ],
  [
    { id: "downloads", label: "Downloads", icon: <I.PageDownloads size={16} /> },
    { id: "speed", label: "Speed", icon: <I.PageSpeed /> },
    { id: "torrents", label: "Torrents", icon: <I.PageTorrents /> },
    { id: "video", label: "Video & music", icon: <I.PageVideo /> },
    { id: "browser", label: "Browser", icon: <I.PageBrowser /> },
  ],
  [
    { id: "advanced", label: "Advanced", icon: <I.PageAdvanced size={16} /> },
    { id: "about", label: "About & privacy", icon: <I.PageAbout /> },
  ],
];
const ALL_PAGES = PAGES.flat();
const pageLabel = (id: PageId) => ALL_PAGES.find((p) => p.id === id)?.label ?? id;
// Older links into Settings (App.tsx's "open Settings at …") still land somewhere sensible.
const OLD_PAGES: Record<string, PageId> = { after: "downloads" };

/** Every row's words and where it lives (page, sub-page). The search reads this list. */
/** `words`: more words the search finds it by. */
type RowText = { page: PageId; sub?: SubId; title: string; desc?: string; words?: string };
const ROWS = {
  // General
  version: { page: "general", title: "WinDM", desc: "Checks for a new version once a day", words: "update upgrade new version" },
  folder: { page: "general", title: "Download folder", desc: "Where your downloads are saved" },
  exists: { page: "general", title: "If a file already exists", desc: "A file with the same name is already there" },
  clipboard: { page: "general", title: "Offer to download copied links", desc: "Copy a download link anywhere. WinDM asks if you want it" },
  autostart: { page: "general", title: bySystem("Start with Windows", "Start at login"), desc: "Opens in the tray when you turn on your PC", words: "startup boot login" },
  closeAction: { page: "general", title: "When you close the window", desc: "WinDM can keep downloading in the tray", words: "exit quit tray" },
  // Appearance
  theme: { page: "appearance", title: "Theme", desc: "Dark, Light, or your own colors", words: "colour mode custom" },
  accent: { page: "appearance", title: "Accent color", desc: "Buttons, switches and highlights" },
  background: { page: "appearance", title: "Background color" },
  contrast: { page: "appearance", title: "Contrast", desc: "How much cards stand out" },
  animIcons: { page: "appearance", title: "Animated icons", desc: "Icons move when you point at them" },
  soundButton: { page: "appearance", title: "Sound button", desc: "A button at the top to turn sounds on or off" },
  themeButton: { page: "appearance", title: "Theme button", desc: "A button at the top that switches Light and your dark theme" },
  font: { page: "appearance", title: "Font", desc: "Used in every window", words: "typeface letters" },
  size: { page: "appearance", title: "Size", desc: "Makes text and buttons bigger", words: "zoom scale large" },
  // Notifications & sounds
  notifyWindows: { page: "notifications", title: bySystem("Windows notifications", "Desktop notifications"), desc: "Show up in the corner when WinDM is in the tray", words: "toast alert" },
  chooseNotify: { page: "notifications", title: "Choose notifications", desc: "Finished, failed and more" },
  notifyFinished: { page: "notifications", sub: "notifications", title: "Download finished" },
  notifyFailed: { page: "notifications", sub: "notifications", title: "Download failed" },
  notifyTorrent: { page: "notifications", sub: "notifications", title: "Torrent finished" },
  notifyQueue: { page: "notifications", sub: "notifications", title: "Queue finished", desc: "Everything in a queue is done" },
  notifyNeedsYou: { page: "notifications", sub: "notifications", title: "WinDM needs you", desc: "When something needs your choice, like a file with the same name" },
  sounds: { page: "notifications", title: "Sounds", desc: "Short sounds for clicks and finished downloads" },
  chooseSounds: { page: "notifications", title: "Choose sounds", desc: "Clicks, switches, finished and more" },
  ...Object.fromEntries(SOUND_GROUPS.map((g) => [`sound-${g.id}`, { page: "notifications", sub: "sounds", title: g.title, desc: g.desc || undefined }])),
  // Keyboard shortcuts
  ...Object.fromEntries(SHORTCUTS.map((x) => [`shortcut-${x.id}`, { page: "shortcuts", title: x.title }])),
  // Downloads
  maxConcurrent: { page: "downloads", title: "Downloads at once", desc: "Others wait their turn", words: "limit same time parallel" },
  connections: { page: "downloads", title: "Connections per file", desc: "More is often faster. Too many can get you blocked", words: "parts segments threads" },
  perServer: { page: "downloads", title: "Connections per server", desc: "Shared by all downloads from one site. Lowered by itself for sites that refuse more", words: "site host limit parts threads" },
  showWindow: { page: "downloads", title: "Show the download window", desc: "When a download starts" },
  showComplete: { page: "downloads", title: "Show “Download complete”", desc: "When a download finishes" },
  retry: { page: "downloads", title: "Keep trying for", desc: "Then the download pauses" },
  serverWait: { page: "downloads", title: "Wait for a server", desc: "Then try again", words: "timeout" },
  unzip: { page: "downloads", title: "Unzip archives", desc: bySystem("Puts zip, 7z and rar files into a folder", "Puts zip files into a folder"), words: "extract" },
  removeFinished: { page: "downloads", title: "Remove from the list", desc: "The file stays on your PC", words: "clean finished" },
  allDone: { page: "downloads", title: "When all downloads finish", words: "shut down sleep close" },
  keepAwake: { page: "downloads", title: "Keep the PC awake", desc: "Your PC won't sleep while downloading", words: "sleep" },
  // Speed
  downLimit: { page: "speed", title: "Download limit", desc: "0 = no limit", words: "speed bandwidth kb mb" },
  upLimit: { page: "speed", title: "Upload limit", desc: "For torrents · 0 = no limit" },
  altNow: { page: "speed", title: "Use slower speed now", desc: "Until you turn it off", words: "limit" },
  altDown: { page: "speed", title: "Slower download" },
  altUp: { page: "speed", title: "Slower upload" },
  altSchedule: { page: "speed", title: "On a schedule", desc: "Use the slower speed at set times" },
  altTimes: { page: "speed", title: "Days and times" },
  siteLimits: { page: "speed", title: "Sites with their own limit", desc: "Speed limits remembered for a site", words: "site limit remember speed host" },
  // Torrents
  seedAfter: { page: "torrents", title: "Then", desc: "Sharing helps others download it", words: "seeding seed torrent finishes" },
  seedRatio: { page: "torrents", title: "Stop sharing at ratio", desc: "1 = you shared as much as you got" },
  seedTime: { page: "torrents", title: "Stop sharing after" },
  port: { page: "torrents", title: "Fixed port", desc: "For a port you opened on your router yourself · after a restart", words: "listen listening port router" },
  upnp: { page: "torrents", title: "UPnP", desc: "Opens a port on your router so more people can connect · after a restart", words: "router port" },
  utp: { page: "torrents", title: "uTP", desc: "Another way to connect that many people use · after a restart", words: "utp udp protocol" },
  dht: { page: "torrents", title: "DHT", desc: "Finds people without a tracker. Most magnet links need it · after a restart", words: "dht peers magnet" },
  lsd: { page: "torrents", title: "Local peers", desc: "Finds people on your own network · after a restart", words: "lsd local network lan" },
  peerLimit: { page: "torrents", title: "Connections per torrent", desc: "How many people one torrent talks to at once · after a restart", words: "peers connections limit" },
  trackers: { page: "torrents", title: "Public tracker lists", desc: "Finds more people to download from", words: "peers seeds" },
  magnet: { page: "torrents", title: "Open magnet links with WinDM", desc: bySystem("Pick WinDM in Windows settings", "Makes WinDM the default for magnet links and .torrent files") },
  // Video & music
  botCheck: { page: "video", title: "Pass YouTube's bot check", desc: "Only when YouTube blocks a video. Uses your browser's YouTube cookies once" },
  fastList: { page: "video", title: "Fast quality list", desc: "Reads a caught stream's qualities directly. Turn off if a site's downloads fail" },
  howSaved: { page: "video", title: "How videos are saved", desc: "Video and sound download apart, then join into one MP4" },
  musicFormat: { page: "video", title: "Music format", words: "mp3 m4a opus audio" },
  playlistFolder: { page: "video", title: "Playlist folder", desc: "Each playlist or album gets its own folder" },
  coverTags: { page: "video", title: "Cover and tags", desc: "Adds the cover, title and artist", words: "metadata" },
  // Browser
  addon: { page: "browser", title: "Browser add-on", desc: bySystem("For Edge and Chrome: Load unpacked → this folder", "For Chrome, Chromium, Edge and Brave: Load unpacked → this folder"), words: "extension edge chrome" },
  firefoxAddon: { page: "browser", title: "Firefox add-on", desc: "Opens Firefox, which asks to add it", words: "extension firefox mozilla" },
  takeover: { page: "browser", title: "Send browser downloads to WinDM", desc: "Files you download in Edge, Chrome or Firefox open here", words: "take over catch" },
  askFirst: { page: "browser", title: "Ask before downloading", desc: "Show the download window first" },
  videoButton: { page: "browser", title: "Video button on web pages", desc: "Download videos right from the page" },
  browserTypes: { page: "browser", title: "Only these file types", desc: "Other files stay in the browser. Empty = every type", words: "extension filter zip exe" },
  browserMinKb: { page: "browser", title: "Smallest file to take", desc: "Smaller files stay in the browser. 0 = any size", words: "minimum size kb" },
  skipSites: { page: "browser", title: "Sites to skip", desc: "Downloads from these sites stay in the browser", words: "exclude block" },
  altClick: { page: "browser", title: "Let the browser download one file", desc: "Hold Alt when you click the link" },
  // Advanced
  clipboardIgnore: { page: "general", title: "Copied links to ignore", desc: "Links from these sites are never offered", words: "clipboard skip block" },
  proxy: { page: "advanced", title: "Proxy", desc: "Most people don't need one", words: "socks http network" },
  proxyUser: { page: "advanced", title: "Proxy user name", desc: "Only if your proxy asks for a login", words: "proxy login password" },
  proxyPassword: { page: "advanced", title: "Proxy password", desc: bySystem("Kept in Windows' password store, not in WinDM's files", "Kept in your system's keyring, not in WinDM's files"), words: "proxy login" },
  userAgent: { page: "advanced", title: "Browser name", desc: "What WinDM tells servers it is. Downloads from your browser keep its own", words: "user agent ua edge chrome firefox" },
  rpc: { page: "advanced", title: "Let other apps send downloads", desc: "For apps and add-ons made for aria2. Only apps on this PC can", words: "aria2 rpc api json ariang" },
  rpcPort: { page: "advanced", title: "Port", desc: "aria2's own port is 6800", words: "aria2 rpc" },
  rpcSecret: { page: "advanced", title: "Secret code", desc: "Other apps must use it (aria2 calls it \"secret token\")", words: "aria2 rpc token" },
  videoTools: { page: "advanced", title: "Video tools", desc: "yt-dlp, FFmpeg and Deno" },
  toolYtDlp: { page: "advanced", sub: "tools", title: "yt-dlp", desc: "Downloads videos and music" },
  toolFfmpeg: { page: "advanced", sub: "tools", title: "FFmpeg", desc: "Joins video and sound" },
  toolDeno: { page: "advanced", sub: "tools", title: "Deno", desc: "Helps with YouTube" },
  toolsTest: { page: "advanced", sub: "tools", title: "Check tools", desc: "Starts each tool to see that it works and shows its version", words: "test version" },
  toolsAuto: { page: "advanced", sub: "tools", title: "Update automatically", desc: "Every day, and when YouTube stops working. The old copy is kept in case a new one fails", words: "yt-dlp deno" },
  toolsCheck: { page: "advanced", sub: "tools", title: "Check now", desc: "Gets the newest yt-dlp, FFmpeg and Deno" },
  logFile: { page: "advanced", title: "Log file", desc: 'Helps find problems. Links are saved without a login or anything after "?"', words: "debug log" },
  exportSettings: { page: "advanced", title: "Export settings", desc: "Save your settings to a file", words: "backup" },
  importSettings: { page: "advanced", title: "Import settings", desc: "Load settings from a file", words: "backup restore" },
  resetSettings: { page: "advanced", title: "Reset all settings", desc: "Your downloads stay", words: "default" },
  // About & privacy
  about: { page: "about", title: "WinDM", desc: bySystem("A download manager for Windows 11", "A download manager for Linux") },
  appUpdates: { page: "about", title: "Tell me about updates", desc: "A window shows what's new when a new version is out. Off: it only shows in General", words: "update upgrade new version automatically" },
  tour: { page: "about", title: "Welcome tour", desc: "See what WinDM can do · comes in a later version" },
  accounts: { page: "about", title: "No accounts", desc: "WinDM never asks you to sign in" },
  cookies: { page: "about", title: "Browser cookies", desc: "Used only to finish that one download" },
} as Record<string, RowText>;

/** The window's own choices kept on this PC (sounds, animated icons, top bar buttons, shortcuts, speed units, and the
 *  side bar, panels and column widths): these "windm-" keys in localStorage. Export puts them in the file; Import and
 *  Reset put them back / clear them. Not the rest (6.04): copied links seen, files taken off saved sites, and what a
 *  download or start window remembers for itself. */
const CHOICE = /^windm-(sound|sound-off|animated-icons|show-[a-z]+-button|shortcuts|speed-unit-.+|sidebar|panels|widths-.+|group-.+|info-collapsed|info-height|speed-period)$/;
function localChoices() {
  const out: Record<string, string> = {};
  for (let i = 0; i < localStorage.length; i++) {
    const k = localStorage.key(i);
    if (k && CHOICE.test(k)) out[k] = localStorage.getItem(k) ?? "";
  }
  return out;
}
function putLocalChoices(local: Record<string, string> | null) {
  for (const k of Object.keys(localChoices())) localStorage.removeItem(k);
  for (const [k, v] of Object.entries(local ?? {})) if (CHOICE.test(k) && typeof v === "string") localStorage.setItem(k, v);
}

/** A row from ROWS (its words), with the control on its right. */
function R({ id, desc, title, children, onClick, icon, dim }: { id: string; desc?: string; title?: string; children?: ReactNode; onClick?: () => void; icon?: ReactNode; dim?: boolean }) {
  return (
    <Row id={id} title={title ?? ROWS[id].title} desc={desc ?? ROWS[id].desc} onClick={onClick} icon={icon} dim={dim}>
      {children}
    </Row>
  );
}

// Owner (v1.9.9 test): these names in this order; Frosted removed (owner, 2026-12-20).
const themes: Record<Settings["theme"], string> = { system: "System Preference", dark: "Dark", light: "Light", custom: "Custom" };
const existsLabels: Record<Settings["onFileExists"], string> = { ask: "Ask me", rename: "Rename the new file", overwrite: "Replace the old file", skip: "Skip the download" };
const proxyLabels: Record<Settings["proxyMode"], string> = { system: bySystem("Use Windows setting", "Use system setting"), none: "No proxy", custom: "My own proxy" };
/** aria2's secret code: made here so the page shows it at once (32 random hex characters). */
const newCode = () => crypto.randomUUID().replace(/-/g, "");
const uaLabels = { windm: "WinDM", edge: "Microsoft Edge", chrome: "Google Chrome", firefox: "Firefox", custom: "My own" };
type UaPreset = keyof typeof uaLabels;
const dayLabels: Record<Settings["altDays"], string> = { every: "Every day", weekdays: "Weekdays", weekends: "Weekends" };
const seedLabels: Record<Settings["seedAfter"], string> = { seed: "Keep sharing", stop: "Stop sharing" };
// Owner, 2026-11-30: Large 112 %, Larger 125 %.
const sizeLabels: Record<"100" | "112" | "125", string> = { "100": "Normal", "112": "Large", "125": "Larger" };
const closeLabels: Record<Settings["closeAction"], string> = { tray: "Keep running in the tray", exit: "Exit WinDM" };
// Owner, 2026-11-30: Do nothing, Sleep, Shut down, Close.
const allDoneLabels: Record<Settings["allDoneAction"], string> = { nothing: "Do nothing", sleep: "Sleep", shutdown: "Shut down", exit: "Close WinDM" };
// Owner: "do what you think is best"; finished downloads only.
const removeLabels: Record<Settings["removeFinished"], string> = { never: "Never", now: "Right away", day: "After a day", week: "After a week" };
const musicLabels: Record<Settings["musicFormat"], string> = { mp3: "MP3", m4a: "M4A", opus: "Opus" };
const NOTIFY = ["notifyFinished", "notifyFailed", "notifyTorrent", "notifyQueue", "notifyNeedsYou"] as const;

export function SettingsPopup({ state, save, refresh, onClose, initialPage }: { state: AppState; save: (s: Settings) => void; refresh: () => void; onClose: () => void; initialPage?: string }) {
  const st = state.settings;
  const known = (p?: string): PageId | undefined => (p && OLD_PAGES[p]) || (ALL_PAGES.some((x) => x.id === p) ? (p as PageId) : undefined);
  const [page, setPage] = useState<PageId>(known(initialPage) ?? "general");
  const [sub, setSub] = useState<SubId | null>(null);
  useEffect(() => {
    const p = known(initialPage);
    if (p) (setPage(p), setSub(null));
  }, [initialPage]);
  const [query, setQuery] = useState("");
  const [jumpTo, setJumpTo] = useState<string | null>(null);
  const [version, setVersion] = useState("");
  useEffect(() => {
    getVersion().then(setVersion, () => {});
  }, []);
  const [dir, setDir] = useState(st.downloadDir);
  // 6.03: a folder WinDM can't save in (or an empty box) isn't saved; the row says why (WinDM's own check, which also
  // keeps the old folder when saving).
  const [dirNote, setDirNote] = useState("");
  const takeDir = async (d: string) => {
    const why = await api.downloadDirProblem(d.trim()).catch(() => null);
    setDirNote(why ?? "");
    if (!why) set({ downloadDir: d.trim() });
  };
  const [proxy, setProxy] = useState(st.proxyUrl);
  const [proxyNote, setProxyNote] = useState("");
  // Round H: proxy login (Windows' password store; the password is never read back), browser name, aria2.
  const [proxyUser, setProxyUser] = useState("");
  const [proxyPass, setProxyPass] = useState("");
  const [passSaved, setPassSaved] = useState(false);
  const [loginNote, setLoginNote] = useState("");
  const [uaText, setUaText] = useState(st.userAgentCustom ?? "");
  const [rpcNote, setRpcNote] = useState("");
  useEffect(() => {
    if (page !== "advanced") return;
    api.proxyLogin().then((v) => {
      setProxyUser(v?.[0] ?? "");
      setPassSaved(!!v?.[1]);
    }, () => {});
  }, [page]);
  useEffect(() => {
    if (page !== "advanced" || !st.rpcEnabled) return setRpcNote("");
    const t = setTimeout(() => api.rpcState().then(setRpcNote, () => {}), 400); // after the server (re)started
    return () => clearTimeout(t);
  }, [page, st.rpcEnabled, st.rpcPort, st.rpcSecret]);
  const saveLogin = () =>
    api.setProxyLogin(proxyUser.trim(), proxyPass).then(
      () => {
        setPassSaved(!!proxyUser.trim() && (passSaved || !!proxyPass));
        setProxyPass("");
        setLoginNote(proxyUser.trim() ? "Saved" : "Removed");
      },
      (e) => setLoginNote(String(e)),
    );
  // Only these file types: typed freely, kept as plain extensions ("ZIP, .exe" → zip, exe) when the box loses focus.
  const typesText = (st.browserTypes ?? []).join(", ");
  const [types, setTypes] = useState(typesText);
  useEffect(() => setTypes(typesText), [typesText]); // the add-on's pop-up changed them
  const [busy, setBusy] = useState(false);
  const [toolNote, setToolNote] = useState("");
  // Automatic app updates (owner, 2026-11-30): the version row shows where the update is.
  const [upd, setUpd] = useState<AppUpdateState | null>(null);
  useEffect(() => {
    api.appUpdateState().then(setUpd, () => {});
    const off = listen<AppUpdateState>("app-update", (e) => setUpd(e.payload));
    return () => void off.then((f) => f());
  }, []);
  const [checks, setChecks] = useState<ToolCheck[] | null>(null);
  const [checking, setChecking] = useState(false);
  const [animIcons, setAnimIcons] = useState(iconsAnimate);
  const [sounds, setSounds] = useState(soundOn);
  const [groups, setGroups] = useState(() => Object.fromEntries(SOUND_GROUPS.map((g) => [g.id, soundGroupOn(g.id)])) as Record<SoundGroup, boolean>);
  const [titleShown, setTitleShown] = useState(() => ({ sound: titleButtonShown("sound"), theme: titleButtonShown("theme") }));
  const content = useRef<HTMLDivElement>(null);
  const [addon, setAddon] = useState<[string, number] | null>(null);
  const [firefoxNote, setFirefoxNote] = useState("");
  // The add-on row's own note (6.07: it shared Video tools' note, so a Check now error showed under Browser add-on).
  const [addonNote, setAddonNote] = useState("");
  useEffect(() => {
    if (page === "browser") api.addonStatus().then(setAddon, () => setAddon(null));
  }, [page]);
  const [backupNote, setBackupNote] = useState("");
  const [importNote, setImportNote] = useState(""); // 6.11: a refused file is said under Import, not Export
  // Narrow window: the ☰ list covers the page, so the search box sits above the page there (results stay visible).
  const narrow = useNarrower(640);
  const tools = state.tools;
  const set = (change: Partial<Settings>) => save({ ...st, ...change });

  // Another page opens at its top (S-19: the shared scrolling box kept the last page's place, so the first rows could be
  // hidden). Before the paint, and before a picked search result scrolls to its row (below).
  useLayoutEffect(() => {
    let box = content.current?.parentElement;
    while (box && !/auto|scroll/.test(getComputedStyle(box).overflowY)) box = box.parentElement;
    if (box) box.scrollTop = 0;
  }, [page, sub, query]);
  // After a search result is picked: scroll its row into view and light it up briefly.
  useEffect(() => {
    if (!jumpTo) return;
    const el = content.current?.querySelector<HTMLElement>(`[data-setting="${jumpTo}"]`);
    setJumpTo(null);
    if (!el) return;
    el.scrollIntoView({ block: "center", behavior: "smooth" });
    el.animate([{ backgroundColor: c.selected }, { backgroundColor: "transparent" }], { duration: 1400, easing: "ease-out" });
  }, [jumpTo, page, sub]);
  const go = (id: string) => {
    const r = ROWS[id];
    setQuery("");
    setPage(r.page);
    setSub(r.sub ?? null);
    setJumpTo(id);
  };

  // Switch with "On" / "Off" on its right (Figma).
  const sw = (on: boolean, change: (v: boolean) => Partial<Settings>) => (
    <Switch label={on ? "On" : "Off"} labelPosition="after" checked={on} onChange={(_, d) => set(change(d.checked))} />
  );
  const localSw = (on: boolean, change: (v: boolean) => void, disabled = false) => <Switch label={on ? "On" : "Off"} labelPosition="after" checked={on} disabled={disabled} onChange={(_, d) => change(d.checked)} />;
  // The unit sits right after its number box (owner, 2026-11-28).
  const num = (value: number, min: number, max: number, change: (v: number) => Partial<Settings>, width = 96, step = 1, unit?: string) => {
    const box = (
      <NumberField
        style={{ width }}
        value={value}
        min={min}
        max={max}
        step={step}
        onChange={(_, d) => {
          const typed = d.value ?? numberText(d.displayValue);
          // Whole-number fields round (fix 17): only fields with a decimal step keep decimals.
          const v = Number.isInteger(step) ? Math.round(typed) : typed;
          if (Number.isFinite(v)) set(change(Math.min(max, Math.max(min, v))));
        }}
      />
    );
    return unit ? (
      <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
        {box}
        <span style={{ color: c.text2, fontSize: 12, lineHeight: "16px", whiteSpace: "nowrap" }}>{unit}</span>
      </span>
    ) : (
      box
    );
  };
  const select = <K extends string>(labels: Record<K, string>, value: K, change: (v: K) => Partial<Settings>, width = 160) => (
    <Select style={{ minWidth: width }} value={labels[value]} selectedOptions={[value]} onOptionSelect={(_, d) => d.optionValue && set(change(d.optionValue as K))}>
      {(Object.keys(labels) as K[]).map((k) => (
        <Option key={k} value={k}>
          {labels[k]}
        </Option>
      ))}
    </Select>
  );
  /** "Working" (green tick) or what's missing. */
  const status = (ok: boolean) =>
    ok ? (
      <span style={{ display: "inline-flex", alignItems: "center", gap: 6, color: c.success, fontSize: 13 }}>
        <I.Check /> Working
      </span>
    ) : (
      <span style={{ color: c.text2, fontSize: 13 }}>Not installed yet</span>
    );
  /** After Check tools: a green tick and "Working", or a red cross and "Doesn't start" (the reason is in the row's text). */
  const checked = (name: ToolCheck["tool"], ok: boolean) => {
    const r = checks?.find((x) => x.tool === name);
    if (!r || !ok) return status(ok); // not installed: "Not installed yet", not a red cross
    return r.version ? (
      status(true)
    ) : (
      <span style={{ display: "inline-flex", alignItems: "center", gap: 6, color: c.critical, fontSize: 13 }}>
        <I.Close size={14} /> Doesn't start
      </span>
    );
  };
  /** The row's own text, then the version (or the reason it doesn't start) once Check tools ran. */
  const checkedDesc = (id: string, name: ToolCheck["tool"]) => {
    const r = checks?.find((x) => x.tool === name);
    return r ? `${ROWS[id].desc} · ${r.version ? `version ${r.version}` : r.error}` : undefined;
  };
  /** Right side of a row that opens a page of its own: a short status, then › (a real button, so Tab + Enter work). */
  const opens = (note: string, to: SubId, label: string) => (
    // Design: the status in small grey text before the ›.
    <Button look="subtle" style={{ color: c.text2, fontSize: 13, fontWeight: 400, minWidth: 0 }} icon={<I.ChevronRight size={16} />} iconPosition="after" aria-label={`${label}: ${note}`} onClick={(e) => (e.stopPropagation(), setSub(to))}>
      {note}
    </Button>
  );
  const custom = st.theme === "custom";
  const contrastValue = st.customContrast ?? 30;
  const soundsOn = SOUND_GROUPS.filter((g) => groups[g.id]).length;
  const toolsOk = tools.ytDlp && tools.ffmpeg && tools.deno;
  const versionTitle = version ? `WinDM ${version}` : "WinDM";

  const pages: Record<PageId, JSX.Element> = {
    general: (
      <>
        <PageTitle>General</PageTitle>
        <Group>
          {/* Owner, 2026-12-06: the WinDM card (version, Check for updates, the update strip); the Help row is gone. */}
          <UpdateCard upd={upd} version={version} />
        </Group>
        <Sub card>Downloads</Sub>
        <Group>
          <R id="folder" desc={dirNote || undefined}>
            <Field style={{ width: 240 }} value={dir} onChange={(_, d) => setDir(d.value)} onBlur={() => (dir.trim() !== st.downloadDir || dirNote) && takeDir(dir)} />
            <Button
              icon={<I.Folder size={16} />}
              onClick={async () => {
                const d = await pickFolder(dir);
                if (d) {
                  setDir(d);
                  takeDir(d);
                }
              }}
            >
              Browse
            </Button>
          </R>
          <R id="exists">{select(existsLabels, st.onFileExists ?? "ask", (v) => ({ onFileExists: v }), 200)}</R>
          <R id="clipboard">{sw(st.clipboardWatch, (v) => ({ clipboardWatch: v }))}</R>
        </Group>
        {st.clipboardWatch && (
          <>
            <Sub card>Copied links to ignore</Sub>
            <SiteList id="clipboardIgnore" note="Links from these sites are never offered" label="Copied links to ignore" sites={st.clipboardIgnore ?? []} onChange={(v) => set({ clipboardIgnore: v })} />
          </>
        )}
        <Sub card>Start and close</Sub>
        <Group>
          <R id="autostart">{sw(st.startWithWindows ?? false, (v) => ({ startWithWindows: v }))}</R>
          <R id="closeAction">{select(closeLabels, st.closeAction ?? "tray", (v) => ({ closeAction: v }), 210)}</R>
        </Group>
      </>
    ),
    appearance: (
      <>
        <PageTitle>Appearance</PageTitle>
        <Group>
          <R id="theme">{select(themes, st.theme, (v) => (v === "light" || v === "system" ? { theme: v } : { theme: v, darkTheme: v }), 180)}</R>
          {/* Custom (owner, 2026-11-27): accent + background + contrast make every color (theme.ts customTheme). */}
          {custom && (
            <R id="accent">
              <ColorField label="Accent color" value={st.customAccent || "#575AC6"} onChange={(v) => set({ customAccent: v })} />
            </R>
          )}
          {custom && (
            <R id="background">
              <ColorField label="Background color" value={st.customBackground || "#191A22"} onChange={(v) => set({ customBackground: v })} />
            </R>
          )}
          {custom && (
            <R id="contrast">
              <Slider style={{ width: 200 }} min={0} max={100} value={contrastValue} aria-label="Contrast" onChange={(_, d) => set({ customContrast: d.value })} />
              <span style={{ width: 24, textAlign: "right" }}>{contrastValue}</span>
            </R>
          )}
        </Group>
        <Sub card>Text</Sub>
        <Group>
          <R id="font" onClick={() => setSub("font")}>
            {opens(st.fontFamily || bySystem("Segoe UI", "System font"), "font", ROWS.font.title)}
          </R>
          <R id="size">{select(sizeLabels, String(st.uiSize ?? 100) as keyof typeof sizeLabels, (v) => ({ uiSize: Number(v) }), 140)}</R>
        </Group>
        <Sub card>Motion</Sub>
        <Group>
          {/* Preview icons dim while their switch is off (owner's round-2 note, frame 02b). */}
          <R id="animIcons" icon={<I.Sparkles />} dim={!animIcons}>
            {localSw(animIcons, (v) => (setIconsAnimate(v), setAnimIcons(v)))}
          </R>
        </Group>
        {/* Owner, 2026-11-28 late: the top bar's sound and theme buttons can be hidden. */}
        <Sub card>Top bar</Sub>
        <Group>
          <R id="soundButton" icon={<I.Sound size={16} />} dim={!titleShown.sound}>{localSw(titleShown.sound, (v) => (setTitleButtonShown("sound", v), setTitleShown((o) => ({ ...o, sound: v }))))}</R>
          <R id="themeButton" icon={<I.Moon />} dim={!titleShown.theme}>{localSw(titleShown.theme, (v) => (setTitleButtonShown("theme", v), setTitleShown((o) => ({ ...o, theme: v }))))}</R>
        </Group>
      </>
    ),
    notifications: (
      <>
        <PageTitle>Notifications & sounds</PageTitle>
        <Sub card>Notifications</Sub>
        <Group>
          <R id="notifyWindows">{sw(st.notifyWindows, (v) => ({ notifyWindows: v }))}</R>
          <R id="chooseNotify" onClick={() => setSub("notifications")}>
            {opens(`${NOTIFY.filter((k) => st[k]).length} on`, "notifications", ROWS.chooseNotify.title)}
          </R>
        </Group>
        <Sub card>Sounds</Sub>
        <Group>
          <R id="sounds">{localSw(sounds, (v) => (setSound(v), setSounds(v)))}</R>
          <R id="chooseSounds" onClick={() => setSub("sounds")}>
            {opens(`${soundsOn} on`, "sounds", ROWS.chooseSounds.title)}
          </R>
        </Group>
      </>
    ),
    shortcuts: <ShortcutsPage />,
    downloads: (
      <>
        <PageTitle>Downloads</PageTitle>
        <Group>
          {/* One limit for files, videos, music and torrents (owner, 2026-11-28, docs/plans/limit-dialog.md). */}
          <R id="maxConcurrent">{num(st.maxConcurrent, 1, 50, (v) => ({ maxConcurrent: v }))}</R>
          <R id="connections">{num(st.connections, 1, 32, (v) => ({ connections: v }))}</R>
          <R id="perServer">{num(st.connectionsPerServer ?? 16, 1, 64, (v) => ({ connectionsPerServer: v }))}</R>
        </Group>
        <Sub card>Windows</Sub>
        <Group>
          <R id="showWindow">{sw(st.showDownloadWindow, (v) => ({ showDownloadWindow: v }))}</R>
          <R id="showComplete">{sw(st.showCompleteWindow, (v) => ({ showCompleteWindow: v }))}</R>
        </Group>
        <Sub card>If the internet drops</Sub>
        <Group>
          <R id="retry">{num(st.retryMinutes, 1, 60, (v) => ({ retryMinutes: v }), 96, 1, "minutes")}</R>
          <R id="serverWait">{num(st.serverWaitSecs ?? 30, 5, 600, (v) => ({ serverWaitSecs: v }), 96, 5, "seconds")}</R>
        </Group>
        <Sub card>When downloads finish</Sub>
        <Group>
          <R id="unzip">{sw(st.extractArchives, (v) => ({ extractArchives: v }))}</R>
          <R id="removeFinished">{select(removeLabels, st.removeFinished ?? "never", (v) => ({ removeFinished: v }), 150)}</R>
          <R id="allDone">{select(allDoneLabels, st.allDoneAction ?? "nothing", (v) => ({ allDoneAction: v }), 150)}</R>
        </Group>
        <Sub card>Your PC</Sub>
        <Group>
          <R id="keepAwake">{sw(st.keepAwake ?? true, (v) => ({ keepAwake: v }))}</R>
        </Group>
      </>
    ),
    speed: (
      <>
        <PageTitle>Speed</PageTitle>
        <Group>
          <R id="downLimit">
            <SpeedField id="down" kbps={st.speedLimitKbps} min={0} onChange={(v) => set({ speedLimitKbps: v })} />
          </R>
          <R id="upLimit">
            <SpeedField id="up" kbps={st.uploadLimitKbps} min={0} onChange={(v) => set({ uploadLimitKbps: v })} />
          </R>
        </Group>
        <Sub card>Slower speed</Sub>
        <Group>
          <R id="altNow">{sw(st.altEnabled, (v) => ({ altEnabled: v }))}</R>
          <R id="altDown">
            <SpeedField id="altDown" kbps={st.altDownKbps} min={1} onChange={(v) => set({ altDownKbps: v })} />
          </R>
          <R id="altUp">
            <SpeedField id="altUp" kbps={st.altUpKbps} min={1} onChange={(v) => set({ altUpKbps: v })} />
          </R>
          <R id="altSchedule">{sw(st.altScheduleEnabled, (v) => ({ altScheduleEnabled: v }))}</R>
          {/* Owner's round-2 note: the days and times show right below "On a schedule" only while it's on. */}
          {st.altScheduleEnabled && (
            <R id="altTimes">
              {select(dayLabels, st.altDays, (v) => ({ altDays: v }), 120)}
              <span>from</span>
              <TimeField label="From" value={st.altFrom} onChange={(v) => set({ altFrom: v })} />
              <span>to</span>
              <TimeField label="To" value={st.altTo} onChange={(v) => set({ altTo: v })} />
            </R>
          )}
        </Group>
        <Sub card>Sites with their own limit</Sub>
        <SiteLimits limits={st.siteLimits ?? {}} onChange={(v) => set({ siteLimits: v })} />
      </>
    ),
    torrents: (
      <>
        <PageTitle>Torrents</PageTitle>
        <Sub card>When a torrent finishes</Sub>
        <Group>
          <R id="seedAfter">{select(seedLabels, st.seedAfter, (v) => ({ seedAfter: v }))}</R>
          <R id="seedRatio">
            <Switch checked={st.seedRatioEnabled} aria-label={ROWS.seedRatio.title} onChange={(_, d) => set({ seedRatioEnabled: d.checked })} />
            {num(st.seedRatio, 0.1, 100, (v) => ({ seedRatio: v }), 96, 0.1)}
          </R>
          <R id="seedTime">
            <Switch checked={st.seedTimeEnabled} aria-label={ROWS.seedTime.title} onChange={(_, d) => set({ seedTimeEnabled: d.checked })} />
            {/* Stored in minutes; the design shows hours. */}
            {num(Math.round(st.seedMinutes / 6) / 10, 0.5, 1666, (v) => ({ seedMinutes: Math.round(v * 60) }), 96, 0.5, "hours")}
          </R>
        </Group>
        <Sub card>Connection</Sub>
        <Group>
          <R id="port">
            <Switch checked={st.torrentFixedPort ?? false} aria-label={ROWS.port.title} onChange={(_, d) => set({ torrentFixedPort: d.checked })} />
            {num(st.torrentPort ?? 6881, 1024, 65535, (v) => ({ torrentPort: Math.round(v) }), 96)}
          </R>
          <R id="upnp">{sw(st.upnp ?? true, (v) => ({ upnp: v }))}</R>
          <R id="utp">{sw(st.torrentUtp ?? true, (v) => ({ torrentUtp: v }))}</R>
          <R id="dht">{sw(st.torrentDht ?? true, (v) => ({ torrentDht: v }))}</R>
          <R id="lsd">{sw(st.torrentLsd ?? true, (v) => ({ torrentLsd: v }))}</R>
          <R id="trackers">{sw(st.publicTrackers, (v) => ({ publicTrackers: v }))}</R>
          <R id="peerLimit">{num(st.torrentPeerLimit ?? 500, 10, 2000, (v) => ({ torrentPeerLimit: Math.round(v) }), 96, 10)}</R>
        </Group>
        <Sub card>Magnet links</Sub>
        <Group>
          <R id="magnet">
            <Button
              onClick={() =>
                api.openDefaultApps().then(
                  () => IS_LINUX && notify.success("WinDM opens magnet links and .torrent files now"),
                  (e) => notify.error("Couldn't make WinDM the default", String(e)),
                )
              }
            >
              {bySystem("Default apps", "Make default")}
            </Button>
          </R>
        </Group>
      </>
    ),
    video: (
      <>
        <PageTitle>Video & music</PageTitle>
        <Sub card>Video</Sub>
        <Group>
          <R id="botCheck">{sw(st.youtubeCookiesOnBlock, (v) => ({ youtubeCookiesOnBlock: v }))}</R>
          <R id="fastList">{sw(st.fastQualityList ?? true, (v) => ({ fastQualityList: v }))}</R>
          <R id="howSaved" />
        </Group>
        <Sub card>Music</Sub>
        <Group>
          <R id="musicFormat">{select(musicLabels, st.musicFormat ?? "mp3", (v) => ({ musicFormat: v }), 140)}</R>
          <R id="playlistFolder">{sw(st.playlistFolder ?? true, (v) => ({ playlistFolder: v }))}</R>
          <R id="coverTags">{sw(st.coverTags ?? true, (v) => ({ coverTags: v }))}</R>
        </Group>
      </>
    ),
    browser: (
      <>
        <PageTitle>Browser</PageTitle>
        <Group>
          {/* "Connected in Edge" once the add-on asked for its settings in the last 10 minutes (it asks when pages load). */}
          <R id="addon" desc={addonNote || (addon && addon[1] < 600 && addon[0] !== "Firefox" ? `Connected in ${addon[0]}` : undefined)}>
            <Button onClick={() => api.openExtensionFolder().catch((e) => setAddonNote(String(e)))}>Open folder</Button>
          </R>
          <R id="firefoxAddon" desc={firefoxNote || (addon && addon[1] < 600 && addon[0] === "Firefox" ? "Connected in Firefox" : undefined)}>
            <Button onClick={() => api.installFirefoxAddon().catch((e) => setFirefoxNote(String(e)))}>Add to Firefox</Button>
          </R>
          <R id="takeover">{sw(st.browserTakeover ?? true, (v) => ({ browserTakeover: v }))}</R>
          <R id="askFirst">{sw(st.confirmBrowserDownloads, (v) => ({ confirmBrowserDownloads: v }))}</R>
          <R id="browserTypes">
            <Field
              style={{ width: 200 }}
              value={types}
              placeholder="zip, exe, mp4, pdf"
              onChange={(_, d) => setTypes(d.value)}
              onBlur={() => {
                // Same rule as WinDM's clean_types (control.rs), so the box shows what is kept.
                const list = [...new Set(types.split(/[\s,;]+/).map((t) => t.replace(/^\*?\./, "").toLowerCase()).filter((t) => /^[a-z0-9]{1,8}$/.test(t)))];
                setTypes(list.join(", "));
                set({ browserTypes: list });
              }}
            />
          </R>
          <R id="browserMinKb">{num(st.browserMinKb ?? 0, 0, 10_000_000, (v) => ({ browserMinKb: Math.round(v) }), 110, 100, "KB")}</R>
          <R id="videoButton">{sw(st.videoButton ?? true, (v) => ({ videoButton: v }))}</R>
          <R id="altClick" />
        </Group>
        <Sub card>Sites to skip</Sub>
        <SitesToSkip sites={st.skipSites ?? []} onChange={(v) => set({ skipSites: v })} />
      </>
    ),
    advanced: (
      <>
        <PageTitle>Advanced</PageTitle>
        <Group>
          <R id="proxy" desc={st.proxyMode === "custom" ? proxyNote || "Like http://127.0.0.1:8080 or socks5://127.0.0.1:1080" : undefined}>
            {st.proxyMode === "custom" && (
              <Field
                style={{ width: 200 }}
                value={proxy}
                placeholder="http://host:port"
                onChange={(_, d) => setProxy(d.value)}
                onBlur={async () => {
                  // Fix 14 / A-3: the engine's own check (it also refuses to save a wrong one); the row says why.
                  const why = await api.proxyProblem(proxy).catch(() => "");
                  setProxyNote(why);
                  if (!why) set({ proxyUrl: proxy.trim() });
                }}
              />
            )}
            {select(proxyLabels, st.proxyMode, (v) => ({ proxyMode: v }), 190)}
          </R>
          {st.proxyMode === "custom" && (
            <>
              <R id="proxyUser">
                <Field style={{ width: 200 }} value={proxyUser} autoComplete="off" onChange={(_, d) => setProxyUser(d.value)} />
              </R>
              <R id="proxyPassword" desc={loginNote || undefined}>
                <Field
                  style={{ width: 200 }}
                  type="password"
                  value={proxyPass}
                  placeholder={passSaved ? "Saved. Type to change" : ""}
                  autoComplete="off"
                  onChange={(_, d) => setProxyPass(d.value)}
                  onKeyDown={(e) => e.key === "Enter" && saveLogin()}
                />
                <Button onClick={saveLogin}>Save</Button>
              </R>
            </>
          )}
          <R id="userAgent" desc={st.userAgent === "custom" ? "Type the whole browser name, like Mozilla/5.0 …" : undefined}>
            {st.userAgent === "custom" && <Field style={{ width: 200 }} value={uaText} placeholder="Mozilla/5.0 …" onChange={(_, d) => setUaText(d.value)} onBlur={() => set({ userAgentCustom: uaText.trim() })} />}
            {select(uaLabels, ((st.userAgent ?? "windm") in uaLabels ? st.userAgent : "windm") as UaPreset, (v) => ({ userAgent: v }), 170)}
          </R>
        </Group>
        <Sub card>Other apps</Sub>
        <Group>
          <R id="rpc" desc={rpcNote || undefined}>{sw(st.rpcEnabled ?? false, (v) => ({ rpcEnabled: v, ...(v && !st.rpcSecret ? { rpcSecret: newCode() } : {}) }))}</R>
          {st.rpcEnabled && (
            <>
              <R id="rpcPort">{num(st.rpcPort ?? 6800, 1024, 65535, (v) => ({ rpcPort: Math.round(v) }), 110)}</R>
              <R id="rpcSecret">
                <Field style={{ width: 200 }} value={st.rpcSecret ?? ""} readOnly aria-label="Secret code" />
                <Button onClick={() => navigator.clipboard.writeText(st.rpcSecret ?? "").catch(() => {})}>Copy</Button>
                <Button onClick={() => set({ rpcSecret: newCode() })}>New code</Button>
              </R>
            </>
          )}
        </Group>
        <Sub card>Tools</Sub>
        <Group>
          <R id="videoTools" onClick={() => setSub("tools")}>
            {opens(toolsOk ? "All working" : "Some missing", "tools", ROWS.videoTools.title)}
          </R>
          <R id="logFile">
            <Button onClick={() => api.openLogFolder()}>Open folder</Button>
          </R>
        </Group>
        <Sub card>Backup</Sub>
        <Group>
          <R id="exportSettings" desc={backupNote || undefined}>
            <Button
              onClick={async () => {
                // Fix 29: on Linux a name alone opens the save window in WinDM's own folder (read-only inside the
                // AppImage): start in the download folder there. Windows keeps the name alone.
                const name = "WinDM settings.json";
                const defaultPath = IS_LINUX && st.downloadDir ? `${st.downloadDir.replace(/\/+$/, "")}/${name}` : name;
                const path = await saveDialog({ defaultPath, filters: [{ name: "WinDM settings", extensions: ["json"] }] });
                if (!path) return;
                api.exportSettings(path, localChoices()).then(() => setBackupNote("Saved"), (e) => setBackupNote(String(e)));
              }}
            >
              Export
            </Button>
          </R>
          <R id="importSettings" desc={importNote || undefined}>
            <Button
              onClick={async () => {
                const path = await openDialog({ multiple: false, filters: [{ name: "WinDM settings", extensions: ["json"] }] });
                if (typeof path !== "string") return;
                try {
                  const local = await api.importSettings(path);
                  putLocalChoices(local);
                  location.reload(); // sounds, icons and shortcuts are read when the window starts
                } catch (e) {
                  setImportNote(String(e));
                }
              }}
            >
              Import
            </Button>
          </R>
          <R id="resetSettings">
            <Button
              onClick={() =>
                ask({
                  id: "reset-settings",
                  title: "Reset all settings?",
                  description: "Every setting goes back to how WinDM comes. Your downloads and your download folder stay.",
                  action: {
                    label: "Reset",
                    onClick: () =>
                      api.resetSettings().then(() => {
                        putLocalChoices({});
                        location.reload();
                      }),
                  },
                  timeout: 15000,
                  onClose: () => {},
                })
              }
            >
              Reset
            </Button>
          </R>
        </Group>
      </>
    ),
    about: (
      <>
        <PageTitle>About & privacy</PageTitle>
        <Group>
          <R id="about" title={versionTitle} />
          {/* Owner, 2026-11-29: the tour row is built now, the tour comes with the onboarding. */}
          <R id="appUpdates">{sw(st.appAutoUpdate ?? true, (v) => ({ appAutoUpdate: v }))}</R>
          <R id="tour">
            <Button disabled>Show</Button>
          </R>
        </Group>
        <Sub card>Privacy</Sub>
        <Group>
          <R id="accounts" />
          <R id="cookies" />
        </Group>
      </>
    ),
  };

  const subPages: Record<SubId, JSX.Element> = {
    font: <FontPage value={st.fontFamily ?? ""} onPick={(f) => set({ fontFamily: f })} onBack={() => setSub(null)} />,
    notifications: (
      <>
        <PageTitle back={() => setSub(null)}>Choose notifications</PageTitle>
        <Group>
          {NOTIFY.map((k) => (
            <R key={k} id={k}>
              <Switch label={st[k] ? "On" : "Off"} labelPosition="after" checked={st[k]} disabled={!st.notifyWindows} onChange={(_, d) => set({ [k]: d.checked })} />
            </R>
          ))}
        </Group>
      </>
    ),
    sounds: (
      <>
        <PageTitle back={() => setSub(null)}>Choose sounds</PageTitle>
        <Group>
          {SOUND_GROUPS.map((g) => (
            <R key={g.id} id={`sound-${g.id}`}>
              {localSw(groups[g.id], (v) => (setSoundGroup(g.id, v), setGroups((old) => ({ ...old, [g.id]: v }))), !sounds)}
            </R>
          ))}
        </Group>
      </>
    ),
    tools: (
      <>
        <PageTitle back={() => setSub(null)}>Video tools</PageTitle>
        <Group>
          <R id="toolYtDlp" desc={checkedDesc("toolYtDlp", "yt-dlp")}>{checked("yt-dlp", tools.ytDlp)}</R>
          <R id="toolFfmpeg" desc={checkedDesc("toolFfmpeg", "ffmpeg")}>{checked("ffmpeg", tools.ffmpeg)}</R>
          <R id="toolDeno" desc={checkedDesc("toolDeno", "deno")}>{checked("deno", tools.deno)}</R>
          <R id="toolsTest">
            <Button
              disabled={checking || busy}
              icon={checking ? <Spinner size="extra-tiny" /> : undefined}
              onClick={async () => {
                setChecking(true);
                try {
                  setChecks(await api.checkTools());
                } finally {
                  setChecking(false);
                }
              }}
            >
              {checking ? "Checking…" : "Check tools"}
            </Button>
          </R>
        </Group>
        <Sub card>Updates</Sub>
        <Group>
          <R id="toolsAuto">{sw(st.toolsAutoUpdate ?? true, (v) => ({ toolsAutoUpdate: v }))}</R>
          <R id="toolsCheck" desc={toolNote || (tools.ytDlpDate ? `yt-dlp last updated ${tools.ytDlpDate}` : undefined)}>
            <Button
              disabled={busy}
              icon={busy ? <Spinner size="extra-tiny" /> : undefined}
              onClick={async () => {
                setBusy(true);
                setToolNote("");
                try {
                  await api.installTools(tools.ytDlp && tools.ffmpeg);
                  refresh();
                  setToolNote("Checked just now");
                  setChecks(null);
                } catch (e) {
                  setToolNote(String(e));
                } finally {
                  setBusy(false);
                }
              }}
            >
              {busy ? "Working…" : tools.ytDlp && tools.ffmpeg ? "Check now" : "Get now"}
            </Button>
          </R>
        </Group>
      </>
    ),
  };

  // Search (frame 13): every row whose title or description has the words, grouped by page; picking one jumps there.
  const q = query.trim().toLowerCase();
  // A shortcut row's current keys count as its description (so "ctrl+n" finds it). Rows the page hides right now
  // (Custom theme colors, schedule times) aren't listed: the jump would find nothing.
  const keysFor = (id: string) => (id.startsWith("shortcut-") ? keysOf(id.slice(9) as ShortcutId) : "");
  const hidden = new Set([...(custom ? [] : ["accent", "background", "contrast"]), ...(st.altScheduleEnabled ? [] : ["altTimes"])]);
  const results = q
    ? Object.entries(ROWS).filter(([id, r]) => !hidden.has(id) && `${r.title} ${r.desc ?? ""} ${r.words ?? ""} ${keysFor(id)}`.toLowerCase().includes(q))
    : [];
  const resultPages = [...new Set(results.map(([, r]) => r.page))];
  const searchPage = (
    <>
      <PageTitle>Results for “{query.trim()}”</PageTitle>
      {results.length === 0 && <span style={{ color: c.text2, fontSize: 13 }}>Nothing found</span>}
      {resultPages.map((p) => (
        <div key={p} style={{ display: "contents" }}>
          <Sub card>{pageLabel(p)}</Sub>
          <Group>
            {results
              .filter(([, r]) => r.page === p)
              .map(([id, r]) => (
                <Row key={id} title={r.title === "WinDM" && version ? versionTitle : r.title} desc={r.desc ?? (keysFor(id) || undefined)} onClick={() => go(id)}>
                  <Button look="icon" label={`Go to ${r.title}`} icon={<I.ChevronRight size={16} />} onClick={(e) => (e.stopPropagation(), go(id))} />
                </Row>
              ))}
          </Group>
        </div>
      ))}
    </>
  );

  const searchBox = <Field search placeholder="Search settings" aria-label="Search settings" value={query} onChange={(_, d) => setQuery(d.value)} style={{ width: "100%", marginBottom: 8, flexShrink: 0 }} />;

  return (
    <Pane
      title="Settings"
      look="settings"
      onClose={onClose}
      nav={
        <>
          {!narrow && searchBox}
          <SideNav label="Settings pages" bar={false} value={q ? "" : page} onSelect={(v) => (setQuery(""), setPage(v as PageId), setSub(null))}>
            {PAGES.map((group, i) => (
              <div key={i} style={{ display: "contents" }}>
                {i > 0 && <SideDivider full />}
                {group.map((x) => (
                  <SideItem key={x.id} value={x.id} label={x.label} icon={x.icon} />
                ))}
              </div>
            ))}
          </SideNav>
        </>
      }
    >
      {/* Narrow window: one page too; Pane's ☰ button opens the page list (owner, FEEDBACK #107). */}
      <div ref={content} style={{ display: "contents" }}>
        {narrow && searchBox}
        {q ? searchPage : sub ? subPages[sub] : pages[page]}
      </div>
    </Pane>
  );
}

// ---------------------------------------------------------------- speed box with KB/s | MB/s

type SpeedUnit = "kb" | "mb";
const unitKey = (id: string) => `windm-speed-unit-${id}`;

/** A speed limit typed in KB/s or MB/s (owner, 2026-11-28). Stored as KB/s (1 MB/s = 1024 KB/s); which unit each box
 *  shows is remembered on this PC. One box (owner's pick, design B: docs/plans/speed-unit-b-dark.png): the number with
 *  its arrows, a thin line, then the unit drop-down with ONE plain down arrow (owner, 2026-11-29: never up/down arrows).
 *  `data-speedbox` in global.css draws the light-mode field line around the whole box instead of around each part. */
/** Shared with the download window's Speed flyout (3.03); `max` is the flyout's.
 *  T-9 (owner, 2026-12-29): `unitButtons` shows KB/s | MB/s as two buttons side by side (the app's Switcher) instead
 *  of the drop-down: the Speed flyout is a small window of its own, so a list can't hang outside it (fixes 3.03 and
 *  phase C grew the window for the list, which left an empty band). Used in every Speed box (flyouts, row menu). */
export function SpeedField({ id, kbps, min, max, onChange, unitButtons }: { id: string; kbps: number; min: number; max?: number; onChange: (kbps: number) => void; unitButtons?: boolean }) {
  const [unit, setUnitState] = useState<SpeedUnit>(() => {
    try {
      return localStorage.getItem(unitKey(id)) === "mb" ? "mb" : "kb";
    } catch {
      return "kb";
    }
  });
  const setUnit = (u: SpeedUnit) => {
    setUnitState(u);
    try {
      localStorage.setItem(unitKey(id), u);
    } catch {
      /* only a convenience */
    }
  };
  const MAX = max ?? 10_000_000;
  const mb = unit === "mb";
  const shown = mb ? Math.round((kbps / 1024) * 100) / 100 : kbps;
  const number = (
    <NumberField
      style={{ width: 84, backgroundColor: "transparent" }}
      aria-label={mb ? "MB/s" : "KB/s"}
      value={shown}
      min={mb ? min / 1024 : min}
      max={mb ? MAX / 1024 : MAX}
      step={mb ? 0.1 : 1}
      precision={mb ? 2 : 0}
      onChange={(_, d) => {
        const v = d.value ?? numberText(d.displayValue);
        if (!Number.isFinite(v)) return;
        onChange(Math.min(MAX, Math.max(min, Math.round(mb ? v * 1024 : v))));
      }}
    />
  );
  if (unitButtons)
    return (
      <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
        <span data-speedbox="" style={{ display: "inline-flex", alignItems: "center", height: 28, borderRadius: 8, backgroundColor: c.field, boxSizing: "border-box" }}>
          {number}
        </span>
        <Switcher<SpeedUnit> label="Unit" items={[{ value: "kb", label: "KB/s" }, { value: "mb", label: "MB/s" }]} value={unit} onChange={setUnit} />
      </span>
    );
  return (
    <span data-speedbox="" style={{ display: "inline-flex", alignItems: "center", height: 28, borderRadius: 8, backgroundColor: c.field, boxSizing: "border-box" }}>
      {number}
      <Select
        chevron="down"
        aria-label="Unit"
        className="h-7 rounded-l-none border-l bg-transparent hover:bg-transparent dark:bg-transparent dark:hover:bg-transparent"
        style={{ borderLeft: `1px solid ${c.divider}`, paddingLeft: 10, paddingRight: 8, gap: 6 }}
        value={mb ? "MB/s" : "KB/s"}
        selectedOptions={[unit]}
        onOptionSelect={(_, d) => d.optionValue && setUnit(d.optionValue as SpeedUnit)}
      >
        <Option value="kb">KB/s</Option>
        <Option value="mb">MB/s</Option>
      </Select>
    </span>
  );
}
