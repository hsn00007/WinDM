import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { taskStore } from "./taskstore";

/** Error log area for a command (errors.rs; owner's areas: Downloader, Video, Torrents, Site grabber, Browser, Music). */
export function areaOf(cmd: string) {
  if (/torrent|magnet|tracker|peer/.test(cmd)) return "Torrents";
  if (/video|media|playlist|format|tools|audio/.test(cmd)) return "Video";
  if (/grab|site|svg|gif|page|pdf|png/.test(cmd)) return "Site grabber";
  if (/browser|extension/.test(cmd)) return "Browser";
  return "Downloader";
}

/** Answers to what was typed, shown in that window (Rename; the proxy login, 6.13; refused links): not errors, so not
 *  in the Error log (fix 2.07). A-3: the engine's own list (commands/tasks.rs `TYPED_ANSWERS`), see `loadEngineWords`. */
const TYPED_ANSWERS = new Set<string>();

/** A-3 (owner, 2026-12-27 evening: "the screen asks the engine", one place per rule): the engine's words the screen
 *  compares with or shows itself, loaded once before the first screen (main.tsx). */
export async function loadEngineWords() {
  const w = await tauriInvoke<{ notALink: string; webPage: string; torrent: string; missingFolder: string; typedAnswers: string[] }>("engine_words");
  LINK_WORDS.notALink = w.notALink;
  LINK_WORDS.webPage = w.webPage;
  LINK_WORDS.torrent = w.torrent;
  LINK_WORDS.missingFolder = w.missingFolder;
  for (const a of w.typedAnswers) TYPED_ANSWERS.add(a);
}

/** Every command goes through here: a failure is added to the Error log (no toast: the screen that called it shows
 * it), then rejected to the caller as before. */
async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await tauriInvoke<T>(cmd, args);
  } catch (e) {
    if (cmd !== "log_error" && !TYPED_ANSWERS.has(String(e))) {
      // A download is named by its file name, not its internal id (fix 2.07).
      const task = typeof args?.id === "string" ? taskStore.get().find((t) => t.id === args.id) : undefined;
      // A queue's setting is named by the queue, a setting by "Settings" (7.14: "Downloader · put_queue").
      const setting = (args?.queue as { name?: string } | undefined)?.name ?? (cmd === "set_settings" ? "Settings" : undefined);
      const place = String(args?.url ?? args?.name ?? args?.src ?? args?.path ?? task?.fileName ?? setting ?? args?.id ?? cmd);
      tauriInvoke("log_error", { area: areaOf(cmd), place, message: String(e) }).catch(() => {});
    }
    // A message's first line is for the screen; lines under it are technical detail for the Error log only (#162).
    if (typeof e === "string" && e.includes("\n")) throw e.split("\n")[0];
    throw e;
  }
}

export interface ErrorEntry {
  id: number;
  at: number;
  version: string;
  area: string;
  place: string;
  message: string;
  solvedIn: string | null;
  seenAgain: string | null;
}

export type Status = "queued" | "downloading" | "paused" | "completed" | "failed" | "seeding";

export type Kind = "file" | "video" | "social" | "torrent";

export interface Task {
  id: string;
  kind: Kind;
  quality: string | null;
  thumbnail: string | null;
  source: string | null;
  stage: string | null;
  items: number | null;
  infoHash: string | null;
  uploaded: number;
  upSpeed: number;
  peers: number | null;
  seeds: number | null;
  peersSeen: number | null;
  url: string;
  fileName: string;
  path: string;
  category: string;
  status: Status;
  downloaded: number;
  total: number | null;
  speed: number;
  error: string | null;
  connections: number;
  addedAt: number;
  completedAt: number | null;
  queue: string | null;
  speedLimitKbps: number;
  openWhenDone: boolean;
  revealWhenDone: boolean;
  shutdownWhenDone: boolean;
  clip: string | null;
  subs: string | null;
  format: string | null;
  checksum: string | null;
  /** What happened after it finished (checksum, extraction). */
  post: string | null;
  /** T-3: a Site grabber file (Download all / picked): never on the Downloader page. */
  grabber?: boolean;
}

/** T-3: what the Downloader page lists and counts: every download except the Site grabber's files. */
export const downloaderTasks = (tasks: Task[]) => tasks.filter((t) => !t.grabber);

/** Extra choices from the Download video window. */
export interface VideoExtras {
  /** Stream files the browser played (Instagram), joined by WinDM. */
  streams?: string[];
  size?: number;
  clip?: string;
  subs?: string;
  format?: string;
  /** Place in a playlist: the file name starts with "07 - ". */
  number?: number;
  /** A Spotify song: its details are written into the file. */
  song?: { id: string; title: string; artists: string; album?: string; track?: number; cover?: string };
  /** The file name without extension WinDM gives it (File already exists answered), and Overwrite. */
  name?: string;
  /** NEXT_CHANGES 22: also save the English transcript as "<video name>.txt". */
  transcript?: boolean;
  overwrite?: boolean;
}

/** A video or song's name before it's added: WinDM's name, the "name (1)" for Rename, and the file already there. */
export interface VideoTarget {
  base: string;
  renamed: string;
  existing: Existing | null;
}

export interface PlaylistEntry {
  url: string;
  title: string;
  duration: number | null;
  uploader: string | null;
  /** Private / deleted: can't be downloaded. */
  unavailable: boolean;
}

export interface Song {
  id: string;
  title: string;
  artists: string;
  duration: number;
}

export interface SpotifyInfo {
  kind: "track" | "album" | "playlist";
  name: string;
  subtitle: string;
  album: string | null;
  trackNumber: number | null;
  cover: string | null;
  songs: Song[];
  /** Spotify showed only the first 100 songs. */
  limited: boolean;
}

export interface SongMatch {
  url: string;
  title: string;
  duration: number | null;
  /** Within 3 seconds of Spotify's length. */
  same: boolean;
  size: number | null;
}

export const isSpotify = (url: string) => /^https?:\/\/open\.spotify\.com\/(intl-[a-z-]+\/)?(embed\/)?(track|album|playlist)\//i.test(url.trim());

export interface PlaylistInfo {
  title: string;
  entries: PlaylistEntry[];
  thumbnail: string | null;
  site: string | null;
}

/** A file download's connections (from its resume checkpoint), for the download window. */
/** A file already in the folder under the new download's name, and the "name (1)" a rename would use. */
export interface Existing {
  name: string;
  folder: string;
  renamed: string;
  /** The file's type (engine `category_of`), for its icon (fix 3.13). */
  category?: string;
}

export interface Segments {
  supportsRange: boolean;
  total: number | null;
  segments: { start: number; end: number; downloaded: number }[];
  /** Connections working now; `segments` also counts finished pieces. */
  active: number;
}

export interface TaskOptions {
  speedLimitKbps: number;
  /** Left out = not touched: the site's remembered limit stays (fix 18). */
  rememberForSite?: boolean;
  openWhenDone: boolean;
  revealWhenDone: boolean;
  shutdownWhenDone: boolean;
}

/** A queue with its own schedule (see engine.rs `Queue`). */
export interface Queue {
  id: string;
  name: string;
  maxConcurrent: number;
  startEnabled: boolean;
  startTime: string;
  stopEnabled: boolean;
  stopTime: string;
  /** 0 = Monday … 6 = Sunday */
  days: number[];
  repeatEnabled: boolean;
  repeatMinutes: number;
  onDone: "nothing" | "exit" | "sleep" | "shutdown";
  running: boolean;
  nextRun: number | null;
}

export const MAIN_QUEUE = "main";

export interface Settings {
  downloadDir: string;
  connections: number;
  /** Downloads › Connections per server: all downloads from one site share these (Round J). */
  connectionsPerServer: number;
  maxConcurrent: number;
  retryMinutes: number;
  categoryFolders: boolean;
  speedLimitKbps: number;
  scheduleStartEnabled: boolean;
  scheduleStart: string;
  scheduleStopEnabled: boolean;
  scheduleStop: string;
  /** "dark" (default, owner 2026-11-25), "light", "system" or "custom". Frosted ("glass") removed 2026-12-20. */
  theme: "dark" | "light" | "system" | "custom";
  /** Custom theme inputs (Appearance page): #RRGGBB colors and contrast 0–100. */
  customAccent: string;
  customBackground: string;
  customContrast: number;
  /** The dark look the title-bar theme button goes back to: the last of Dark / Custom picked in Settings
   * (owner, 2026-12-20). "" = none picked yet. */
  darkTheme: "" | "dark" | "custom";
  clipboardWatch: boolean;
  uploadLimitKbps: number;
  altEnabled: boolean;
  altDownKbps: number;
  altUpKbps: number;
  altScheduleEnabled: boolean;
  altFrom: string;
  altTo: string;
  altDays: "every" | "weekdays" | "weekends";
  publicTrackers: boolean;
  siteLimits: Record<string, number>;
  showDownloadWindow: boolean;
  /** The download window shows "Download complete" at the end (off = it closes itself). */
  showCompleteWindow: boolean;
  sortBy: "none" | "type" | "site" | "date";
  proxyMode: "system" | "none" | "custom";
  proxyUrl: string;
  extractArchives: boolean;
  confirmBrowserDownloads: boolean;
  /** When a new file's name is already in its folder (pop-ups plan part 4). */
  onFileExists: "ask" | "rename" | "overwrite" | "skip";
  torrentQueueing: boolean;
  maxActiveTorrents: number;
  seedRatioEnabled: boolean;
  seedRatio: number;
  seedTimeEnabled: boolean;
  seedMinutes: number;
  seedAction: "stop" | "remove";
  seedAfter: "stop" | "seed";
  youtubeCookiesOnBlock: boolean;
  /** Video & music › Fast quality list (on by default). */
  fastQualityList?: boolean;
  /** Appearance › Font ("" = Segoe UI) and Size (100 / 112 / 125 %). */
  fontFamily: string;
  uiSize: number;
  /** Windows notifications while WinDM isn't on screen, and which events send one. */
  notifyWindows: boolean;
  notifyFinished: boolean;
  notifyFailed: boolean;
  notifyTorrent: boolean;
  notifyQueue: boolean;
  notifyNeedsYou: boolean;
  /** General › Start with Windows (hidden in the tray) and what the close button does. */
  startWithWindows: boolean;
  closeAction: "tray" | "exit";
  /** Downloads: seconds without data before trying again, keep the PC awake, when all finish, remove from the list. */
  serverWaitSecs: number;
  keepAwake: boolean;
  allDoneAction: "nothing" | "sleep" | "shutdown" | "exit";
  removeFinished: "never" | "now" | "day" | "week";
  /** Video & music › Music. */
  musicFormat: "mp3" | "m4a" | "opus";
  playlistFolder: boolean;
  coverTags: boolean;
  /** NEXT_CHANGES 22: "Also download the transcript", remembered for the next video. */
  videoTranscript?: boolean;
  /** Browser (kept in WinDM, copied by the add-on): send browser downloads here, video button, sites to skip. */
  browserTakeover: boolean;
  videoButton: boolean;
  skipSites: string[];
  /** General › Copied links to ignore (Round H). */
  clipboardIgnore?: string[];
  /** Advanced › Browser name WinDM uses: windm, edge, chrome, firefox or custom (Round H). */
  userAgent?: string;
  userAgentCustom?: string;
  /** Advanced › Let other apps send downloads (aria2 RPC, Round H). */
  rpcEnabled?: boolean;
  rpcPort?: number;
  rpcSecret?: string;
  /** Browser › Only these file types (empty = all) and Smallest file to take (KB, 0 = any), synced to the add-on. */
  browserTypes: string[];
  browserMinKb: number;
  /** Torrents › UPnP (after a restart); Video tools › Update automatically; the last day yt-dlp updated. */
  upnp: boolean;
  /** Torrents › Connection (all after a restart): Fixed port + its number, uTP, DHT, Local peers, Connections per torrent. */
  torrentFixedPort: boolean;
  torrentPort: number;
  torrentUtp: boolean;
  torrentDht: boolean;
  torrentLsd: boolean;
  torrentPeerLimit: number;
  toolsAutoUpdate: boolean;
  /** About › Update automatically (default on): new WinDM versions download in the background. */
  appAutoUpdate: boolean;
  /** Q-9: the welcome card on the empty Downloader page was finished or dismissed (off only on a new install). */
  welcomeDone?: boolean;
  ytdlpUpdated: string;
}

export interface ToolsStatus {
  ytDlp: boolean;
  ffmpeg: boolean;
  deno: boolean;
  folder: string;
  /** The day the yt-dlp program in use was written (fetched or updated), "YYYY-MM-DD" (S-21). */
  ytDlpDate?: string | null;
}

/** Settings › Video tools › Check tools: one tool's version, or why it doesn't start. */
export interface ToolCheck {
  tool: "yt-dlp" | "ffmpeg" | "deno";
  version: string | null;
  error: string | null;
}

export interface AppState {
  tasks: Task[];
  settings: Settings;
  accent: string[] | null;
  tools: ToolsStatus;
  queues: Queue[];
  platform: string;
}

export interface Quality {
  id: string;
  label: string;
  size: number | null;
  /** Picker note, e.g. "MP4 · 60 fps". */
  note?: string;
  /** The files that get downloaded and joined (FEEDBACK #16). */
  parts?: { video: string; videoSize: number | null; audio: string | null; audioSize: number | null };
  /** The size is the site's estimate. */
  approx?: boolean;
}

export interface VideoInfo {
  title: string;
  thumbnail: string | null;
  duration: number | null;
  uploader: string | null;
  site: string | null;
  qualities: Quality[];
  audios: Quality[];
  subtitles: string[];
}

export interface LinkInfo {
  /** The link as WinDM downloads it (wrapped links unwrapped, arXiv → its PDF). */
  url: string;
  fileName: string;
  size: number | null;
  resumable: boolean;
  category: string;
}

/** Where a saved site's page keeps the files taken off its list (sitegrabber.tsx). */
export const HIDDEN_SITE_FILES = "windm-hidden-site-files";
const hiddenSiteFiles = (): unknown[] => {
  try {
    return JSON.parse(localStorage.getItem(HIDDEN_SITE_FILES) ?? "[]");
  } catch {
    return [];
  }
};

export const api = {
  errorLog: () => invoke<ErrorEntry[]>("error_log"),
  clearErrors: (solved: boolean) => invoke("clear_errors", { solved }),
  /** Owner #145: delete single entries (Activity list when `activity`). */
  deleteLogEntries: (ids: number[], activity: boolean) => invoke("delete_log_entries", { ids, activity }),
  /** Owner #144: what happened (starts, downloads, tools, browser), not only errors. */
  activityLog: () => invoke<ErrorEntry[]>("activity_log"),
  clearActivity: () => invoke("clear_activity"),
  /** Owner Q15: everything as one text file in the download folder; returns its path. */
  exportLog: () => invoke<string>("export_log"),
  getState: () => invoke<AppState>("get_state"),
  analyzeVideo: (url: string) => invoke<VideoInfo>("analyze_video", { url }),
  addMedia: (a: {
    kind: Kind;
    url: string;
    quality: string;
    title?: string;
    thumbnail?: string;
    source?: string;
    directory?: string;
    start: boolean;
    queue?: string;
    extras?: VideoExtras;
  }) => invoke<Task>("add_media", a),
  analyzePlaylist: (url: string) => invoke<PlaylistInfo>("analyze_playlist", { url }),
  /** Spotify (phase 4): the song / list, and the same song on YouTube Music. */
  spotifyRead: (url: string) => invoke<SpotifyInfo>("spotify_read", { url }),
  spotifyFind: (artists: string, title: string, duration: number) => invoke<SongMatch | null>("spotify_find", { artists, title, duration }),
  openSpotifyWindow: (url: string) => invoke("open_spotify_window", { url }),
  /** The Download video window (quality picker) for a pasted video link (FEEDBACK #32). */
  openVideoWindow: (url: string) => invoke("open_video_window", { url }),
  /** Add download (a file link pasted in WinDM or + Add): the same small window as a browser download. */
  openAddWindow: (url: string) => invoke("open_add_window", { url }),
  /** The file a new download would replace (File already exists), or null when the name is free. */
  /** `except`: the download this window already started in the background (its own file doesn't count). */
  fileExists: (url: string, fileName?: string, directory?: string, except?: string, nth?: number) => invoke<Existing | null>("file_exists", { url, fileName, directory, except, nth }),
  answerExists: (id: string, choice: string) => invoke("answer_exists", { id, choice }),
  videoTarget: (url: string, quality: string, directory?: string, extras?: VideoExtras, except?: string) => invoke<VideoTarget | null>("video_target", { url, quality, directory, extras, except }),
  /** Opens a web link in the default browser (only http / https). */
  openInBrowser: (url: string) => invoke("open_in_browser", { url }),
  /** The Download playlist window (phase 4). */
  openPlaylistWindow: (url: string) => invoke("open_playlist_window", { url }),
  speedStats: () => invoke<SpeedStats>("speed_stats"),
  lastSvgs: () => invoke<{ page: string; title: string; items: { name: string; svg: string; source: string }[]; at: number } | null>("last_svgs"),
  listFolderGrabs: (kind: "Link Grabber" | "SVG Grabber" | "GIFs") => invoke<FolderGrab[]>("list_folder_grabs", { kind }),
  listGrabFiles: (kind: "Link Grabber" | "SVG Grabber" | "GIFs", site: string) => invoke<{ path: string; name: string; size: number; at: number }[]>("list_grab_files", { kind, site }),
  openPath: (path: string) => invoke("open_folder", { path }),
  renameTask: (id: string, name: string) => invoke("rename_task", { id, name }),
  windowPayload: (id: string) => invoke<unknown>("window_payload", { id }),
  openDownloadWindow: (id: string) => invoke("open_download_window", { id }),
  listSvgGrabs: () => invoke<SvgGrabRow[]>("list_svg_grabs"),
  getSvgGrab: (id: string) => invoke<{ page: string; title: string; items: { name: string; svg: string; source: string }[]; at: number }>("get_svg_grab", { id }),
  deleteSvgGrab: (id: string) => invoke("delete_svg_grab", { id }),
  savePage: (url: string, format: "html" | "pdf" | "png") => invoke<string>("save_page", { url, format }),
  copyFiles: (paths: string[]) => invoke("copy_files", { paths }),
  copyFilesTo: (paths: string[], dir: string) => invoke<number>("copy_files_to", { paths, dir }),
  /** `onExists`: what to do with a name already in the folder ("rename" = "name (1)", the default). Answers the folder
   * and the names the files really got (5.06). */
  /** `page` (T-4): the page's address or a page folder's name: that page's own folder. */
  saveFiles: (kind: "SVG Grabber" | "Link Grabber" | "GIFs" | "GIFs & Stickers", site: string, files: { name: string; data: string; base64: boolean }[], onExists?: "rename" | "overwrite" | "skip", page?: string) =>
    invoke<{ folder: string; names: string[] }>("save_files", { kind, site, files, onExists, page }),
  /** Which of these names are already in that folder (File already exists for saved files). */
  existingNames: (kind: "SVG Grabber" | "Link Grabber" | "GIFs" | "GIFs & Stickers", site: string, names: string[], page?: string) => invoke<Existing[]>("existing_names", { kind, site, names, page }),
  grabFolder: (kind: "SVG Grabber" | "Link Grabber" | "GIFs" | "GIFs & Stickers", site: string, page?: string) => invoke<string>("grab_folder", { kind, site, page }),
  /** Open folder / Show in folder: a file is shown selected in its folder, a folder opens. */
  openFolder: (path: string) => invoke("open_folder", { path, reveal: true }),
  listGifs: () => invoke<SavedGif[]>("list_gifs"),
  readMedia: (path: string) => invoke<string>("read_media", { path }),
  confirmDownload: (id: string, taskId: string | null, started: boolean) => invoke("confirm_download", { id, taskId, started }),
  /** FEEDBACK #2: answer a Download file / video window whose download already started in the background. */
  prestartedTask: (id: string) => invoke<Task | null>("prestarted_task", { id }),
  /** NEXT_CHANGES 22: "Also download the transcript" for a video that started early (hidden). */
  setTaskTranscript: (id: string, on: boolean) => invoke("set_task_transcript", { id, on }),
  answerPrestarted: (id: string, action: "start" | "later" | "cancel", o: { fileName?: string; directory?: string; queue?: string } = {}) => invoke<Task>("answer_prestarted", { id, action, ...o }),
  grabPage: (url: string, depth: number) => invoke<GrabResult>("grab_page", { url, depth }),
  /** 5.08: the running grab ends and answers with the files found so far (`stopped`). */
  stopGrab: () => invoke<void>("stop_grab"),
  describeLinks: (urls: string[]) => invoke<GrabbedLink[]>("describe_links", { urls }),
  installTools: (force: boolean) => invoke<ToolsStatus>("install_tools", { force }),
  checkTools: () => invoke<ToolCheck[]>("check_tools"),
  appUpdateState: () => invoke<AppUpdateState>("app_update_state"),
  appUpdatePrompt: () => invoke<UpdatePrompt | null>("app_update_prompt"),
  appUpdateCheck: () => invoke("app_update_check"),
  appUpdateDownload: () => invoke("app_update_download"),
  appUpdateInstall: () => invoke("app_update_install"),
  torrentInspect: (src: string) => invoke<TorrentInfo>("torrent_inspect", { src }),
  addTorrent: (a: { src: string; name?: string; onlyFiles?: number[]; directory?: string; start: boolean }) => invoke<Task>("add_torrent", a),
  /** null: the torrent is no longer in the list (just deleted, fix 4.10). */
  torrentFiles: (id: string) => invoke<TorrentFile[] | null>("torrent_files", { id }),
  torrentDetails: (id: string) => invoke<TorrentDetails | null>("torrent_details", { id }),
  torrentSetFiles: (id: string, files: number[]) => invoke("torrent_set_files", { id, files }),
  /** Copy magnet link: a magnet link per torrent, also for one added from a .torrent file or web link. */
  torrentMagnets: (ids: string[]) => invoke<string[]>("torrent_magnets", { ids }),
  /** The owner's link rule (links.rs `Route`): which page a link belongs to; never fails. */
  linkRoute: (url: string) => invoke<{ route: LinkRoute | null; byName: boolean; link: boolean }>("link_route", { url }).catch(() => ({ route: null, byName: false, link: true })),
  /** A small window's "Open in Site grabber" / "Open in Torrents": the main window on that page with the link. */
  openLinkInMain: (page: "site" | "torrents", url: string) => invoke("open_link_in_main", { page, url }),
  resolveLink: (url: string) => invoke<{ url: string; fileName: string | null }>("resolve_link", { url }),
  pageShot: (url: string) => invoke<string>("page_shot", { url }),
  grabSvgs: (url: string) => invoke<unknown>("grab_svgs", { url }),
  // 5.14: the counts leave out the files taken off a site's page, as the page does.
  savedSites: () => invoke<SavedSite[]>("saved_sites", { hidden: hiddenSiteFiles() }),
  siteFiles: (site: string) => invoke<SiteFile[]>("site_files", { site }),
  hideSite: (site: string) => invoke("hide_site", { site }),
  analyzeUrl: (url: string, confirmId?: string, fileName?: string) => invoke<LinkInfo>("analyze_url", { url, confirmId, fileName }),
  addTask: (a: { url: string; fileName?: string; directory?: string; connections?: number; start: boolean; queue?: string; checksum?: string; confirmId?: string; overwrite?: boolean; grabber?: boolean }) =>
    invoke<Task>("add_task", a),
  pause: (id: string) => invoke("pause_task", { id }),
  resume: (id: string) => invoke("resume_task", { id }),
  remove: (id: string, deleteFile: boolean) => invoke("remove_task", { id, deleteFile }),
  pauseAll: () => invoke("pause_all"),
  resumeAll: () => invoke("resume_all"),
  setSettings: (settings: Settings) => invoke("set_settings", { settings }),
  /** Font families installed on this PC (Settings › Font; read when the page opens). */
  listFonts: () => invoke<string[]>("list_fonts"),
  open: (id: string, reveal: boolean) => invoke("open_task", { id, reveal }),
  /** The Sign in window's answer (Round G): kept for that download in memory, then it tries again. */
  signIn: (id: string, user: string, password: string) => invoke("sign_in", { id, user, password }),
  /** Settings › Proxy login, kept in Windows' password store: [user name, a password is saved] (never the password). */
  proxyLogin: () => invoke<[string, boolean] | null>("proxy_login"),
  setProxyLogin: (user: string, password: string) => invoke("set_proxy_login", { user, password }),
  /** Why WinDM can't save downloads in this folder (6.03), or null. */
  downloadDirProblem: (path: string) => invoke<string | null>("download_dir_problem", { path }),
  /** A-3: the engine's own proxy address check (engine/net.rs `proxy_url_problem`); "" = it can be used. */
  proxyProblem: (url: string) => invoke<string | null>("proxy_problem", { url }).then((why) => why ?? ""),
  /** Site grabber › Save to: why WinDM can't save the files in this folder, or null (5.13). */
  saveToProblem: (path: string) => invoke<string | null>("save_to_problem", { path }),
  /** aria2 RPC: "Ready on port 6800", or why not, or "" (off). */
  rpcState: () => invoke<string>("rpc_state"),
  missingFiles: () => invoke<string[]>("missing_files"),
  fileIcon: (path: string) => invoke<string | null>("file_icon", { path }),
  openExtensionFolder: () => invoke<string>("open_extension_folder"),
  /** Opens the signed Firefox add-on in Firefox, which asks to add it. */
  installFirefoxAddon: () => invoke<void>("install_firefox_addon"),
  /** Settings › Browser: [browser, seconds since the add-on last asked for its settings], or null. */
  addonStatus: () => invoke<[string, number] | null>("addon_status"),
  openLogFolder: () => invoke("open_log_folder"),
  exportSettings: (path: string, local: Record<string, string>) => invoke("export_settings", { path, local }),
  /** Returns the window's own choices from the file (localStorage keys) to put back. */
  importSettings: (path: string) => invoke<Record<string, string> | null>("import_settings", { path }),
  resetSettings: () => invoke<Settings>("reset_settings"),
  putQueue: (queue: Queue) => invoke<Queue>("put_queue", { queue }),
  deleteQueue: (id: string) => invoke("delete_queue", { id }),
  /** false: the queue has no downloads, so it wasn't started (FEEDBACK #171). */
  startQueue: (id: string) => invoke<boolean>("start_queue", { id }),
  stopQueue: (id: string) => invoke("stop_queue", { id }),
  setTaskQueue: (ids: string[], queue: string | null) => invoke("set_task_queue", { ids, queue }),
  moveTask: (id: string, delta: number) => invoke("move_task", { id, delta }),
  cancelQueueAction: () => invoke("cancel_queue_action"),
  /** Repeating queues that started again by themselves after a restart (row 19), each given once. */
  takeResumedQueues: () => invoke<string[]>("take_resumed_queues"),
  taskSegments: (id: string) => invoke<Segments | null>("task_segments", { id }),
  setTaskOptions: (id: string, options: TaskOptions) => invoke("set_task_options", { id, options }),
  /** A flyout as a window of its own at (x, y) on the screen (logical px), so it can reach past the window (#55). */
  /** Shows (true) or closes (false) the flyout; one per window, a second click closes it. */
  /** `top`: the button's top edge on the screen; with it the flyout opens above the button when there's no room under it. */
  openFlyout: (kind: "speed" | "prespeed" | "when" | "queues", id: string, x: number, y: number, width: number, height: number, show = true, top?: number) =>
    invoke<boolean>("open_flyout", { kind, id, x, y, width, height, show, top }),
  /** From a small window's page: drawn and sized, show the window. */
  titleBarColor: (color: string) => invoke("title_bar_color", { color }),
  windowReady: (size?: { width: number; height: number }) => invoke("window_ready", { width: size?.width ?? null, height: size?.height ?? null }),
  /** WinDM's main window with Settings open at that page ("speed" for the limit dialog). */
  openSettingsPage: (page: string) => invoke("open_settings_page", { page }),
  /** From a flyout page: it lost the focus or got Esc. */
  flyoutDone: () => invoke("flyout_done"),
  /** Closes the flyouts of the window with this id (a click elsewhere in it). */
  hideFlyouts: (id: string) => invoke("hide_flyouts", { id }),
  openDefaultApps: () => invoke("open_default_apps"),
  setTaskUrl: (id: string, url: string) => invoke("set_task_url", { id, url }),
};

/** Merges the rows the engine changed ("tasks-patch", launch review M6) into the list. Rows that didn't change keep
 * their object, so memoized rows don't re-render. `null` = a row we don't know: fetch the whole state instead. */
export function patchTasks(list: Task[], changed: Task[]): Task[] | null {
  const byId = new Map(changed.map((t) => [t.id, t]));
  let found = 0;
  const next = list.map((t) => {
    const c = byId.get(t.id);
    if (!c) return t;
    found++;
    return c;
  });
  return found === byId.size ? next : null;
}

/** Listens to the whole list ("tasks") and to changed rows ("tasks-patch"); calls `refetch` when a patch names a row
 * this window doesn't have. Returns the unlisten function. */
/** Calls `onHidden` when a flyout of the window with this id closes (event "flyout-hidden" = the flyout's label). */
export function onFlyoutHidden(id: string, onHidden: () => void): () => void {
  const safe = id.replace(/[^A-Za-z0-9_-]/g, "").slice(0, 64);
  const un = listen<string>("flyout-hidden", (e) => {
    if (e.payload.endsWith(`-${safe}`)) onHidden();
  });
  return () => {
    un.then((f) => f());
  };
}

/** While a flyout of this window is open, a press anywhere in the window except a flyout button (data-flyout-button)
 *  closes it (owner, 2026-11-28: Speed stayed open when Download later ▾ or the window was clicked). */
export function closeFlyoutsOnPress(id: string): () => void {
  const press = (e: PointerEvent) => {
    if (e.target instanceof Element && e.target.closest("[data-flyout-button]")) return;
    api.hideFlyouts(id).catch(() => {});
  };
  window.addEventListener("pointerdown", press, { capture: true });
  return () => window.removeEventListener("pointerdown", press, { capture: true });
}

export function listenTasks(set: (f: (st: AppState | null) => AppState | null) => void, refetch: () => void): () => void {
  // React may run an updater twice (StrictMode) or later than the event: ask for the whole state once, outside it.
  let fetching = false;
  const fetchOnce = () => {
    if (fetching) return;
    fetching = true;
    setTimeout(() => {
      fetching = false;
      refetch();
    }, 0);
  };
  const subs = [
    listen<Task[]>("tasks", (e) => set((st) => (st ? { ...st, tasks: e.payload } : st))),
    listen<Task[]>("tasks-patch", (e) =>
      set((st) => {
        if (!st) return st;
        const tasks = patchTasks(st.tasks, e.payload);
        if (!tasks) {
          fetchOnce();
          return st;
        }
        return { ...st, tasks };
      }),
    ),
  ];
  return () => subs.forEach((p) => p.then((f) => f()));
}

/** The main window's listener: every change goes to the task store (taskstore.ts); only changes that are more than
 * progress update the app's state, so a running download doesn't re-render the whole window (M6 part 2). */
export function listenMainTasks(set: (f: (st: AppState | null) => AppState | null) => void, refetch: () => void): () => void {
  let fetching = false;
  const fetchOnce = () => {
    if (fetching) return;
    fetching = true;
    setTimeout(() => {
      fetching = false;
      refetch();
    }, 0);
  };
  const subs = [
    listen<Task[]>("tasks", (e) => {
      taskStore.set(e.payload);
      set((st) => (st ? { ...st, tasks: e.payload } : st));
    }),
    listen<Task[]>("tasks-patch", (e) => {
      const structural = taskStore.patch(e.payload);
      if (structural === null) return fetchOnce();
      if (!structural.length) return;
      set((st) => {
        if (!st) return st;
        const tasks = patchTasks(st.tasks, structural);
        return tasks ? { ...st, tasks } : st;
      });
    }),
  ];
  return () => subs.forEach((p) => p.then((f) => f()));
}

/** About how big an MP3 of this length is: WinDM makes MP3s at yt-dlp's best VBR (`--audio-quality 0`, ~245 kbit/s;
 *  Edge add-on test 2026-11-29: the source stream's size was shown, 447 KB for an 838 KB MP3). */
export const mp3Size = (seconds: number | null | undefined): number | null => (seconds && seconds > 0 ? Math.round((seconds * 245000) / 8) : null);

export function formatBytes(n: number | null | undefined): string {
  if (n == null) return "Unknown";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
}

export const statusLabel: Record<Status, string> = {
  queued: "Queued",
  downloading: "Downloading",
  paused: "Paused",
  completed: "Completed",
  failed: "Failed",
  seeding: "Seeding",
};

/** A saved GIF / sticker (Downloads\GIFs & Stickers\<site>). */
export interface SavedGif {
  path: string;
  name: string;
  site: string;
  size: number;
  modified: number;
}

/** Numbers for the speed panel (backend stats.rs). */
export interface SpeedStats {
  samples: { t: number; down: number; up: number }[];
  downNow: number;
  upNow: number;
  peakDown: number;
  peakUp: number;
  avgDown: number;
  avgUp: number;
  hourDown: number;
  hourUp: number;
  todayDown: number;
  weekDown: number;
  weekUp: number;
  monthDown: number;
  monthUp: number;
  todayUp: number;
  downloadsRunning: number;
  torrentsRunning: number;
  connections: number;
  freeSpace: number | null;
  downloadDir: string;
  /** The download limit in use now (KB/s, 0 = none): the slower speed while its switch or schedule applies (S-17). */
  limitKbps: number;
}

/** A file found by the page grabber or handed over by the browser extension. */
export interface GrabbedLink {
  url: string;
  name: string;
  ext: string;
  category: string;
  size: number | null;
  page: string;
}

export interface GrabResult {
  links: GrabbedLink[];
  pages: number;
  /** 5.08: Stop was pressed. */
  stopped: boolean;
  /** 5.08: it ended at the 100-page (or 2000-file) limit with pages left. */
  capped: boolean;
}

export interface TorrentFile {
  index: number;
  name: string;
  length: number;
  included: boolean;
  progress: number;
}

export interface TorrentDetails {
  infoHash: string;
  savePath: string;
  state: string;
  error: string | null;
  total: number;
  downloaded: number;
  uploaded: number;
  downBps: number;
  upBps: number;
  seeds: number;
  peers: number;
  peersSeen: number;
  connecting: number;
  pieces: number;
  pieceSize: number;
  havePieces: number;
  pieceMap: number[];
  private: boolean;
  comment: string | null;
  createdBy: string | null;
  creationDate: number | null;
  trackers: { url: string; public: boolean }[];
  peerList: { addr: string; client: string | null; kind: string | null; state: string; downloaded: number; uploaded: number }[];
  files: TorrentFile[];
}

export interface TorrentInfo {
  infoHash: string;
  name: string;
  total: number;
  files: TorrentFile[];
}

/** Which window handles a link: magnet/.torrent → torrents, video sites (incl. X and Instagram, via yt-dlp, no login) → video, else a file. */
export function linkKind(url: string): Kind {
  if (/^magnet:/i.test(url.trim()) || /\.torrent(\?|#|$)/i.test(url.trim())) return "torrent";
  let host = "";
  try {
    host = new URL(url).hostname.toLowerCase();
  } catch {
    return "file";
  }
  // A stream's playlist (HLS .m3u8, DASH .mpd), e.g. copied from the browser's Inspect: the video window joins it
  // with yt-dlp instead of saving the small playlist text (owner, FEEDBACK #12).
  try {
    if (/\.(m3u8|mpd)$/i.test(new URL(url).pathname)) return "video";
  } catch {
    /* not a link: handled below */
  }
  const is = (d: string) => host === d || host.endsWith("." + d);
  if (["x.com", "twitter.com", "instagram.com", "youtube.com", "youtu.be", "vimeo.com", "tiktok.com", "dailymotion.com", "twitch.tv", "facebook.com", "reddit.com", "soundcloud.com", "bilibili.com", "open.spotify.com"].some(is)) return "video";
  return "file";
}

export type LinkRoute = "file" | "video" | "torrent" | "site";

/** Where a pasted or copied link should open (owner §4): a website → Site grabber, a video site → the video
 *  window, magnet/.torrent → Torrents, a direct file → Download file. The engine decides (links.rs `route_by_name`,
 *  else the server's content type); a link it can't tell about opens the Download file window. */
export async function routeLink(url: string): Promise<LinkRoute> {
  return (await sureRoute(url)) ?? "file";
}

/** routeLink, but null when it can't tell (the link didn't answer, or answered with an error). The copied-link toast
 *  only offers links it is sure will download (owner, 2026-11-29: not for web pages such as a meeting link). */
export async function sureRoute(url: string): Promise<LinkRoute | null> {
  return (await api.linkRoute(url)).route;
}

/** The owner's link rule: words for a link that belongs to another page. The first three are the engine's (links.rs),
 *  filled in by `loadEngineWords` (A-3). */
export const LINK_WORDS = {
  notALink: "",
  webPage: "",
  torrent: "",
  /** Q-3: the engine's words for a download whose folder is gone (commands/tasks.rs MISSING_FOLDER). */
  missingFolder: "",
  notAPage: "This is a download link, not a web page.",
  torrentNotAPage: "This is a torrent link, not a web page.",
  pageNotATorrent: "This is a web page, not a torrent.",
  fileNotATorrent: "This is a download link, not a torrent.",
  oneLink: "Only one link can be added at a time.",
};

/** S-3: two or more links pasted at once: only the first is kept (`more`: others were left out). Links are split
 *  where the pasted text has spaces or line breaks; a link inside another link's address stays one link. */
export function firstLink(text: string): { link: string; more: boolean } {
  const links = text.split(/\s+/).filter((t) => t && isUrl(normalizeUrl(t)));
  return links.length > 1 ? { link: links[0], more: true } : { link: text.trim(), more: false };
}

/** S-3 in a link box: a paste of several links puts only the first in; a link pasted next to a link already in the
 *  box is refused. Returns true when it said no (the caller shows `LINK_WORDS.oneLink`). */
export function pasteOneLink(e: { clipboardData: DataTransfer; currentTarget: HTMLInputElement; preventDefault(): void }, set: (v: string) => void): boolean {
  const text = e.clipboardData.getData("text");
  const el = e.currentTarget;
  const start = el.selectionStart ?? el.value.length;
  const end = el.selectionEnd ?? el.value.length;
  const rest = (el.value.slice(0, start) + el.value.slice(end)).trim();
  const one = firstLink(text);
  if (rest && isUrl(normalizeUrl(rest)) && text.split(/\s+/).some((t) => isUrl(t))) {
    e.preventDefault();
    return true;
  }
  if (!one.more) return false;
  e.preventDefault();
  set(el.value.slice(0, start) + one.link + el.value.slice(end));
  return true;
}

export function isUrl(text: string) {
  return /^(https?:\/\/|magnet:\?)\S+$/i.test(text.trim()) || isWrappedLink(text) || /^arxiv:\S+$/i.test(text.trim());
}

export function formatDuration(sec: number | null) {
  if (!sec) return "";
  const s = Math.round(sec);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  return h ? `${h}:${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}` : `${m}:${String(r).padStart(2, "0")}`;
}

export function timeLeft(t: Task) {
  if (t.status !== "downloading" || !t.total || t.speed <= 0) return "";
  const s = Math.round((t.total - t.downloaded) / t.speed);
  if (s < 60) return `${s} s left`;
  if (s < 3600) return `${Math.floor(s / 60)} min left`;
  return `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min left`;
}

/** The folder separator a path already uses: "/" on Linux, "\\" on Windows. */
export const pathSep = (dir: string) => (dir.includes("/") && !dir.includes("\\") ? "/" : "\\");

/** A folder inside `<Download folder>\WinDM` (owner, 2026-11-28), e.g. windmPath(dir, "Video"). */
export function windmPath(downloadDir: string, ...parts: string[]) {
  const sep = pathSep(downloadDir);
  return [downloadDir.replace(/[\\/]+$/, ""), "WinDM", ...parts].join(sep);
}
/** Where a download of this type goes: WinDM\<type> (owner, 2026-12-28: no Downloader level; same names as the
 *  backend's folders, engine/mod.rs `type_dir`). */
export function typeFolder(downloadDir: string, category: string) {
  const name: Record<string, string> = { video: "Video", music: "Music", documents: "Documents", compressed: "Compressed", programs: "Programs", images: "Images" };
  return windmPath(downloadDir, name[category] ?? "Other");
}

/** Fix 2.10: names sorted by the system's language. Linux started with LANG=C / C.UTF-8 / POSIX gives the page ICU's
 *  POSIX order ("en-US-u-va-posix": every capital before every small letter, "Me…" before "alpine…"); that locale
 *  is used without its POSIX part. Any other language (Windows, Linux in a real language) stays as it was. */
const SORT_LOCALE = new Intl.Collator().resolvedOptions().locale.replace(/-u-va-posix$/, "");
export const compareText = (a: string, b: string, options?: Intl.CollatorOptions) => a.localeCompare(b, SORT_LOCALE, options);

export function hostOf(url: string) {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

/** T-4: the folder name of a grabbed page (WinDM\Site grabber\<site>\<page>): its address path without a short
 *  ending, "/" as "-" (example.com/blog/my-post.html → "blog-my-post"); the home page is "home". The twin of site.rs
 *  `page_folder` (test/twins.json runs the same cases on both). */
export function pageFolder(url: string): string {
  let path = "";
  try {
    path = new URL(url).pathname;
  } catch {
    return "home";
  }
  try {
    path = decodeURIComponent(path);
  } catch {
    /* kept as it is */
  }
  path = path.replace(/^\/+|\/+$/g, "");
  const dot = path.lastIndexOf(".");
  if (dot >= 0 && path.length - dot - 1 <= 5 && !path.slice(dot + 1).includes("/")) path = path.slice(0, dot);
  let clean = [...path].map((ch) => (ch === "/" ? "-" : /[<>:"\\|?*\u0000-\u001f\u007f-\u009f]/.test(ch) ? "_" : ch)).join("");
  clean = clean.split(/\s+/).filter(Boolean).join(" ");
  clean = [...clean].slice(0, 80).join("").replace(/^[.\- ]+|[.\- ]+$/g, "");
  return clean || "home";
}

/** 5.02: the page each saved site was last saved from, for its "Grab again" (it opened https://<site>/). Kept in this
 * PC's WinDM data (localStorage), keyed like the site's folder (engine `grab_folder`); without user name or password. */
const SITE_PAGES = "windm-site-pages";
export function rememberPage(page: string | null | undefined) {
  try {
    const u = new URL(page ?? "");
    if (u.protocol !== "http:" && u.protocol !== "https:") return;
    u.username = "";
    u.password = "";
    u.hash = "";
    const all = JSON.parse(localStorage.getItem(SITE_PAGES) ?? "{}");
    const site = hostOf(u.href).replace(/[<>:"/\\|?*]/g, "_").trim();
    all[site] = u.href;
    all[`${site}/${pageFolder(u.href)}`] = u.href; // T-4: a saved page's own Grab again
    localStorage.setItem(SITE_PAGES, JSON.stringify(all));
  } catch {
    /* only this session */
  }
}
/** `site`, or "site/page folder" for one page (T-4). */
export function rememberedPage(site: string): string | undefined {
  try {
    const v = JSON.parse(localStorage.getItem(SITE_PAGES) ?? "{}")[site];
    return typeof v === "string" ? v : undefined;
  } catch {
    return undefined;
  }
}

/** Adds https:// to a pasted address that has no scheme ("www.instagram.com/reel/…"). */
/** v1.6: thunder:// flashget:// qqdl:// links and arXiv paper numbers (arxiv:1706.03762, hep-th/9901001). */
export function isWrappedLink(text: string) {
  return /^(thunder|flashget|qqdl):\/\/\S+$/i.test(text.trim());
}
export function isArxivCode(text: string) {
  return /^(arxiv:)?(\d{2}(0[1-9]|1[0-2])\.\d{4,5}|[a-z]+(-[a-z]+)*(\.[A-Z]{2})?\/\d{2}(0[1-9]|1[0-2])\d{3})(v\d+)?$/i.test(text.trim());
}

export function normalizeUrl(text: string) {
  const t = text.trim();
  if (isArxivCode(t)) return t;
  if (/^[a-z][a-z0-9+.-]*:/i.test(t)) return t;
  if (/^[\w-]+(\.[\w-]+)+(:\d+)?(\/|\?|#|$)/.test(t)) return `https://${t}`;
  return t;
}

/** Playlist or channel pages (yt-dlp reads them as a list of videos). */
/** A YouTube link: only YouTube videos get a transcript (NEXT_CHANGES 22). */
export function isYouTube(url: string) {
  try {
    const host = new URL(url).hostname.toLowerCase();
    return ["youtube.com", "youtu.be", "youtube-nocookie.com"].some((d) => host === d || host.endsWith("." + d));
  } catch {
    return false;
  }
}

export function isPlaylist(url: string) {
  return /[?&]list=|\/playlist\b|\/@[^/]+\/(videos|shorts|streams)\b|\/channel\/|\/c\/[^/]+\/videos/i.test(url);
}

/** One past SVG grab (Site grabber > SVGs table). */
export interface SvgGrabRow {
  id: string;
  page: string;
  title: string;
  site: string;
  count: number;
  size: number;
  at: number;
}

/** A site in the Site grabber's sidebar: everything saved from it in the three folders. */
export interface SavedSite {
  site: string;
  count: number;
  size: number;
  at: number;
  /** T-4: its pages (one folder each), newest first. */
  pages?: { page: string; count: number; at: number }[];
}

/** A file saved from a site, with the folder it's in. */
export interface SiteFile {
  path: string;
  name: string;
  size: number;
  at: number;
  kind: "Link Grabber" | "SVG Grabber" | "GIFs";
  /** T-4: the page folder it is in; none = saved in the site's own folder (before T-4, or a GIF). */
  page?: string;
}

/** One site folder in WinDM\Link Grabber (Site grabber > Links & images table). */
export interface FolderGrab {
  site: string;
  folder: string;
  count: number;
  size: number;
  at: number;
}

/** Automatic app updates (`appupdate.rs`), also sent as the "app-update" event. */
export type AppUpdateState =
  | { state: "idle" }
  | { state: "checking" }
  | { state: "latest" }
  | { state: "available"; version: string; versions: VersionNotes[] }
  | { state: "downloading"; version: string; percent: number }
  | { state: "ready"; version: string }
  | { state: "waiting"; version: string }
  | { state: "failed"; message: string };

/** The update window (owner, 2026-12-06): the new version and what's new in it. */
/** What's new in one version (newest first; every version newer than yours). */
export type VersionNotes = { version: string; notes: string[] };
export type UpdatePrompt = { version: string; versions: VersionNotes[] };

/** The update's state in a few words (Settings › General, under the version). */
export function updateText(u: AppUpdateState | null): string | undefined {
  switch (u?.state) {
    case "checking":
      return "Checking for updates…";
    case "latest":
      return "You have the latest version";
    case "available":
      return `Update available: WinDM ${u.version}`;
    case "downloading":
      return `Downloading WinDM ${u.version}… ${u.percent} %`;
    case "ready":
      return `Installing WinDM ${u.version}… WinDM restarts by itself`;
    case "waiting":
      return `WinDM ${u.version} installs when your downloads finish`;
    case "failed":
      return u.message;
    default:
      return undefined;
  }
}
