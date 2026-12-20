// WinDM browser integration (Chrome and Edge, Manifest V3):
// - takes over the browser's downloads (segmented, resumable in WinDM),
// - "Download with WinDM" button on videos (content.js) and right-click menu,
// - "Download all links" / "Download selected links" (WinDM shows a checklist),
// - lists the videos and HLS/DASH streams a page plays (popup + badge count),
// - take-over rules (size, file types, excluded sites; hold Alt to skip),
// - SVG grabber (popup) and Save GIF/sticker (hover button, right-click),
// - Instagram reels saved from the video the page plays (no login),
// - magnet / .torrent links go to WinDM's torrents.
// Talks to WinDM through the native messaging host (windm-nmhost), which the
// WinDM installer registers and which starts WinDM if it isn't running.
// No accounts and no logins (owner's rule: WinDM is standalone).
// Original implementation against Chrome's public extensions APIs.

const NATIVE_HOST_ID = "com.windm.host";

/** @type {chrome.runtime.Port | null} */
let hostPort = null;

/** In-memory mirror of active/recent downloads, persisted to storage.local
 *  on every change so the popup (and a restarted service worker) can read it. */
let downloads = {};

async function loadDownloadsFromStorage() {
  const { downloads: stored } = await chrome.storage.local.get("downloads");
  downloads = stored || {};
}

function saveDownloadsToStorage() {
  chrome.storage.local.set({ downloads });
}

function connectToHost() {
  if (hostPort) return hostPort;
  console.log("windm: connecting to native host", NATIVE_HOST_ID);
  hostPort = chrome.runtime.connectNative(NATIVE_HOST_ID);
  hostPort.onMessage.addListener((msg) => {
    console.log("windm: host message", JSON.stringify(msg));
    handleHostMessage(msg);
  });
  hostPort.onDisconnect.addListener(() => {
    const err = chrome.runtime.lastError;
    console.warn("windm: host disconnected", err && err.message);
    hostPort = null;
    // Requests still waiting get their answer now, not after their time runs out ("WinDM didn't answer").
    for (const id of Object.keys(pending)) {
      pending[id]({ type: "error", message: `WinDM's browser helper stopped${err && err.message ? ` (${err.message})` : ""}. Try again.` });
      delete pending[id];
    }
    for (const id of Object.keys(handoff)) {
      handoff[id](false);
      delete handoff[id];
    }
    for (const w of pingWaiters.splice(0)) w(null);
  });
  return hostPort;
}

/** Replies to one-shot requests (grab), keyed by request id. */
const pending = {};

/**
 * Every value as WinDM reads it: text as text, a size as a whole number. A value of another kind (a size with a
 * decimal point, a number for a quality) made WinDM's helper refuse the request (owner's Edge, 2026-12-02).
 */
function clean(msg) {
  const out = { ...msg };
  for (const k of ["url", "quality", "label", "title", "thumbnail", "site", "referer", "user_agent", "cookies", "name", "page"]) {
    if (out[k] !== undefined && out[k] !== null && typeof out[k] !== "string") out[k] = String(out[k]);
  }
  if ("size" in out) {
    const n = Math.round(Number(out.size));
    out.size = Number.isFinite(n) && n > 0 ? n : null;
  }
  if ("streams" in out) out.streams = Array.isArray(out.streams) ? out.streams.filter((s) => typeof s === "string") : [];
  if ("headers" in out) out.headers = playerHeaders(out.headers);
  return out;
}

/**
 * One request to WinDM through the helper. When its answer takes longer than `timeoutMs`, the helper is asked whether
 * WinDM runs (#22, owner 2026-12-19): running or just starting → keep waiting (the helper always answers in the end:
 * WinDM's reply, "busy", or "not running"); off → "not running" now. Before, "WinDM didn't answer. Is it running?" showed
 * whenever WinDM was slow, also while it ran.
 */
function request(msg, timeoutMs = 15000) {
  msg = clean(msg);
  return new Promise((resolve) => {
    pending[msg.id] = resolve;
    connectToHost().postMessage(msg);
    let missed = 0;
    const check = async () => {
      if (!pending[msg.id]) return;
      const app = await appState();
      if (!pending[msg.id]) return;
      if (app === "running" || app === "starting") return void setTimeout(check, timeoutMs);
      // The helper reads one message at a time while it starts WinDM for a handed-over download (up to 15 s): one
      // missed ping is waited out. (A helper that stopped is noticed at once: onDisconnect answers every request.)
      if (app === null && ++missed < 2) return void setTimeout(check, timeoutMs);
      delete pending[msg.id];
      resolve({
        type: "error",
        message:
          app === "off"
            ? "WinDM isn't running. Open WinDM and try again."
            : app === "helper"
              ? "WinDM didn't answer. Is it running?" // an older helper that can't tell
              : "WinDM's browser helper didn't answer. Restart the browser and try again.",
      });
    };
    setTimeout(check, timeoutMs);
  });
}

/**
 * A video's qualities. If YouTube shows its bot check, WinDM answers
 * "needs_cookies" (only when its setting allows it): then, and only then,
 * youtube.com's cookies from this browser are sent for this one video (logged
 * in or not; never other sites, never kept). Owner's one exception to "no cookies".
 */
const ytCookiesFor = {};
async function videoFormats(url, storeId) {
  // A lookup started early for this page (below) is reused instead of running yt-dlp twice.
  const early = prefetch.running && prefetch.running.url === url ? await prefetch.running.done : null;
  // Every site but YouTube: the site's cookies go along (owner's rule 2026-11-23: a download the browser hands over
  // takes its site's session; WinDM never logs in itself), so a page the browser can play is read the same way.
  // YouTube keeps its own rule: its cookies only after its bot check (below).
  const siteCookies = isYouTube(url) ? null : await cookiesFor(url, storeId);
  const first =
    early && early.type === "formats" ? early : await request({ type: "formats", id: nextId(), url, ...(siteCookies ? { cookies: siteCookies } : {}) }, 130000);
  if (!first || first.type !== "needs_cookies") return first;
  const cookies = await youtubeCookies();
  if (!cookies) return { type: "error", message: "YouTube wants to check this network. Try again later or on another network." };
  const second = await request({ type: "formats", id: nextId(), url, cookies }, 130000);
  if (second && second.type === "formats") ytCookiesFor[url] = cookies;
  return second;
}

function isYouTube(url) {
  const h = hostOf(url);
  return /(^|\.)(youtube\.com|youtube-nocookie\.com)$/i.test(h) || h === "youtu.be";
}

/**
 * The qualities of a stream the page played (Round F), asked the way the page asked for it. One lookup per stream:
 * a second ask while the first runs (or after it found the qualities) gets its answer, so the early lookup below and
 * the click never run yt-dlp twice. `early` (asked when the stream was caught, before any click, owner 2026-12-20:
 * "fetching the qualities takes a lot of time"): no cookies, and WinDM isn't started for it.
 */
const streamLookups = new Map(); // stream address → { done, at, early }
async function streamFormats(m, storeId, early) {
  const hit = streamLookups.get(m.url);
  if (hit && Date.now() - hit.at < 25 * 60000) {
    const r = await hit.done;
    if (r && r.type === "formats") return r;
    if (early) return r;
  }
  const done = (async () => {
    const cookies = early ? null : await cookiesFor(m.url, storeId);
    // `stream`: a list the tab loaded (not a page in a frame): WinDM may read it itself first (quick list).
    const stream = !!(m.stream || (m.kind && m.kind.includes("stream")));
    return request({ type: "formats", id: nextId(), url: m.url, cookies, referer: m.referer || null, user_agent: m.ua || null, headers: m.headers || {}, ...(early ? { early: true } : {}), ...(stream ? { stream: true } : {}) }, 130000);
  })();
  const mine = { done, at: Date.now(), early: !!early };
  streamLookups.set(m.url, mine);
  if (streamLookups.size > 100) streamLookups.delete(streamLookups.keys().next().value);
  const r = await done;
  if ((!r || r.type !== "formats") && streamLookups.get(m.url) === mine) streamLookups.delete(m.url);
  return r;
}

// yt-dlp's answer behind a quick list (WinDM started it with the quick answer; this waits for that same run).
async function fullFormats(m, storeId) {
  const cookies = await cookiesFor(m.url, storeId);
  return request({ type: "formats", id: nextId(), url: m.url, cookies, referer: m.referer || null, user_agent: m.ua || null, headers: m.headers || {}, full: true }, 130000);
}

// A caught stream's qualities are looked up at once (the first 3 streams a tab), so the Download video menu opens
// without waiting for yt-dlp.
const earlyPerTab = new Map();
async function earlyStream(tabId, url) {
  const { [`media_${tabId}`]: list = [] } = await chrome.storage.session.get(`media_${tabId}`);
  const m = list.find((x) => x.url === url);
  // a list the player asked for again is the same lookup, not one of the 3 (owner's test 2026-12-20: a player read its
  // master list twice and the quality it then played was never looked up early)
  if (!m || m.drm || streamLookups.has(url)) return;
  const n = earlyPerTab.get(tabId) || 0;
  if (n >= 3) return;
  earlyPerTab.set(tabId, n + 1);
  streamFormats(m, undefined, true).catch(() => {});
}
chrome.tabs.onRemoved.addListener((tabId) => earlyPerTab.delete(tabId));

/**
 * Early quality lookup (owner, 2026-11-24, FEEDBACK #1): when a video page opens or a video is
 * hovered, WinDM looks up its qualities and keeps them 30 minutes, so the menu is usually ready
 * at the click. One at a time; while one runs, only the newest page waits. Never sends cookies.
 */
const prefetch = { running: null, next: null };
// A player in a frame is looked up with the page it sits in as referrer (#25, content.js `framePage`).
function prefetchFormats(url, page) {
  if (prefetch.running) {
    if (prefetch.running.url !== url) prefetch.next = { url, page };
    return;
  }
  const via = page && page.referer ? { referer: page.referer, user_agent: page.ua || null } : {};
  const done = request({ type: "formats", id: nextId(), url, early: true, ...via }, 130000).catch(() => null);
  prefetch.running = { url, done };
  done.then(() => {
    prefetch.running = null;
    const next = prefetch.next;
    prefetch.next = null;
    if (next) prefetchFormats(next.url, next.page);
  });
}

/**
 * Firefox (same code, own manifest: docs/plans/firefox-addon.md). Firefox keeps a site's cookies inside another site's
 * page (an embedded player) in a box of their own (Total Cookie Protection), and returns only the normal box unless
 * asked with `partitionKey`; with first-party isolation on it needs `firstPartyDomain` (null = any). A container tab
 * has its own cookie store. https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/API/cookies/getAll
 */
const IS_FIREFOX = chrome.runtime.getURL("").startsWith("moz-extension:");
function cookieQuery(query, storeId) {
  if (!IS_FIREFOX) return query;
  return { ...query, partitionKey: {}, firstPartyDomain: null, ...(storeId ? { storeId } : {}) };
}

/** youtube.com cookies only, as a Netscape cookies.txt text. */
async function youtubeCookies() {
  if (!chrome.cookies) return null;
  const all = await chrome.cookies.getAll(cookieQuery({ domain: "youtube.com" }));
  return netscape(all.filter((c) => c.domain === "youtube.com" || c.domain.endsWith(".youtube.com")));
}

/** The cookies the browser would send with this one link (a stream the page plays, Round F; owner's rule 2026-11-23:
 *  a download handed to WinDM may take its site's cookies along). */
async function cookiesFor(url, storeId) {
  if (!chrome.cookies) return null;
  return netscape(await chrome.cookies.getAll(cookieQuery({ url }, storeId)).catch(() => []));
}

function netscape(cookies) {
  const lines = cookies
    .map((c) =>
      [
        c.hostOnly || c.domain.startsWith(".") ? c.domain : "." + c.domain,
        c.hostOnly ? "FALSE" : "TRUE",
        c.path,
        c.secure ? "TRUE" : "FALSE",
        c.expirationDate ? Math.floor(c.expirationDate) : 0,
        c.name,
        c.value,
      ].join("\t"),
    );
  return lines.length ? "# Netscape HTTP Cookie File\n" + lines.join("\n") + "\n" : null;
}

/** The helper's answer to a ping (null: no answer in 3 s). Several may wait at once; one pong answers them all. */
const pingWaiters = [];
function pingHost() {
  return new Promise((resolve) => {
    let done = false;
    const w = (pong) => {
      if (done) return;
      done = true;
      const i = pingWaiters.indexOf(w);
      if (i >= 0) pingWaiters.splice(i, 1);
      resolve(pong);
    };
    pingWaiters.push(w);
    try {
      connectToHost().postMessage({ type: "ping" });
    } catch {
      w(null);
    }
    setTimeout(() => w(null), 3000);
  });
}

/** The popup asks whether WinDM can be reached (the helper answers). */
function ping() {
  return pingHost().then((pong) => !!pong);
}

/** Whether WinDM runs, as the helper sees it: "running", "starting", "off"; "helper" from an older helper that only
 *  answers that it's there; null when the helper doesn't answer. */
async function appState() {
  const pong = await pingHost();
  return pong ? pong.app || "helper" : null;
}

function handleHostMessage(msg) {
  if (msg.type === "pong") {
    for (const w of pingWaiters.slice()) w(msg);
    return;
  }
  const id = msg.id;
  if (pending[id]) {
    pending[id](msg);
    delete pending[id];
    return;
  }
  switch (msg.type) {
    case "started":
      if (handoff[id]) {
        handoff[id](true);
        delete handoff[id];
      }
      downloads[id] = { ...downloads[id], state: "downloading", totalSize: msg.total_size, downloaded: 0 };
      break;
    case "progress":
      if (downloads[id]) {
        downloads[id].downloaded = msg.downloaded;
        downloads[id].totalSize = msg.total_size;
      }
      break;
    case "completed":
      if (downloads[id]) {
        downloads[id].state = "completed";
        downloads[id].path = msg.path;
      }
      break;
    case "paused":
      if (downloads[id]) downloads[id].state = "paused";
      break;
    case "error":
      if (handoff[id]) {
        handoff[id](false);
        delete handoff[id];
      }
      if (downloads[id]) {
        downloads[id].state = "error";
        downloads[id].error = msg.message;
      }
      break;
    default:
      return;
  }
  saveDownloadsToStorage();
}

function nextId() {
  return `d${Date.now()}_${Math.floor(Math.random() * 1e6)}`;
}

/** Hand a URL off to WinDM instead of letting the browser download it itself. */
/**
 * What the browser knows about a download it hands over, so WinDM can download it the way the
 * browser would (owner, 2026-11-23: so everything downloads): the final file name,
 * size and type, the page it came from, the browser's identity and that link's cookies.
 * The cookies go only to WinDM, only for this download; WinDM keeps them encrypted.
 */
async function browserSession(item, url) {
  let found = item;
  for (let i = 0; i < 10 && !(found.filename && found.totalBytes > 0); i++) {
    await new Promise((r) => setTimeout(r, 300));
    const [again] = await chrome.downloads.search({ id: item.id });
    if (again) found = again;
  }
  let cookie = null;
  try {
    const all = await chrome.cookies.getAll(cookieQuery({ url }, item.cookieStoreId));
    if (all.length) cookie = all.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch {
    /* no cookies */
  }
  const name = (found.filename || "").split(/[\\/]/).pop() || null;
  return {
    name,
    session: {
      cookie,
      referrer: found.referrer || item.referrer || null,
      user_agent: navigator.userAgent,
      size: found.totalBytes > 0 ? found.totalBytes : found.fileSize > 0 ? found.fileSize : null,
      mime: found.mime || item.mime || null,
    },
  };
}

function captureDownload(url, suggestedFilename, session) {
  const id = nextId();
  downloads[id] = {
    id,
    url,
    filename: suggestedFilename || null,
    state: "starting",
    downloaded: 0,
    totalSize: null,
    startedAt: Date.now(),
  };
  saveDownloadsToStorage();

  console.log("windm: capturing download", id, url);
  connectToHost().postMessage({
    type: "download",
    id,
    url,
    filename: suggestedFilename || null,
    directory: null, // let the host default to the OS downloads folder
    connections: null, // let the host use its own default
    session: session || null,
  });
  return id;
}

/** Browser downloads WinDM is taking over: WinDM request id → callback(ok). */
const handoff = {};

// ---- Take-over rules (popup): smallest size, only some file types, never on
// some sites; holding Alt while clicking a link lets the browser download it.

const DEFAULT_RULES = { minSizeKB: 0, types: "", exclude: "" };
let bypassUntil = 0;

function listOf(text) {
  return String(text || "")
    .split(/[\s,;]+/)
    .map((x) => x.trim().toLowerCase().replace(/^\*?\./, ""))
    .filter(Boolean);
}

function hostOf(u) {
  try {
    return new URL(u).hostname.toLowerCase();
  } catch {
    return "";
  }
}

/** Why the browser keeps this download, or null if WinDM should take it. */
function keepInBrowser(item, url, rules) {
  if (Date.now() < bypassUntil) {
    bypassUntil = 0;
    return "Alt was held";
  }
  const sites = listOf(rules.exclude);
  const hosts = [hostOf(url), hostOf(item.referrer || "")].filter(Boolean);
  if (sites.some((s) => hosts.some((h) => h === s || h.endsWith("." + s)))) return "excluded site";
  const types = listOf(rules.types);
  const name = (item.filename || "").split(/[\\/]/).pop() || new URL(url).pathname.split("/").pop() || "";
  const ext = (/\.([a-z0-9]{1,8})$/i.exec(name) || [])[1];
  if (types.length && !(ext && types.includes(ext.toLowerCase()))) return "file type not in the list";
  const size = item.totalBytes > 0 ? item.totalBytes : item.fileSize;
  if (rules.minSizeKB > 0 && size > 0 && size < rules.minSizeKB * 1024) return "smaller than the minimum";
  return null;
}

/** The same link arriving again within 10 seconds is ignored. */
const sentAt = new Map();
function recentlySent(url) {
  const now = Date.now();
  for (const [u, t] of sentAt) if (now - t > 10000) sentAt.delete(u);
  if (sentAt.has(url)) return true;
  sentAt.set(url, now);
  return false;
}

// ---- The browser's own download pop-up (FEEDBACK #5, #21; owner 2026-11-26: hide it). While take-over is on,
// Edge's pop-up stays off, so a download WinDM takes never flashes there first. A download the browser keeps
// (rules, Alt+click, blob:, WinDM can't take it) turns it back on until no kept download is running.
// https://developer.chrome.com/docs/extensions/reference/api/downloads#method-setUiOptions ("downloads.ui")
const kept = new Set();
function browserUi(on) {
  if (chrome.downloads.setUiOptions) chrome.downloads.setUiOptions({ enabled: on }).catch(() => {});
}
async function syncBrowserUi() {
  const { takeover = true } = await chrome.storage.local.get("takeover");
  browserUi(!takeover || kept.size > 0);
}
function keepVisible(id) {
  kept.add(id);
  browserUi(true);
}
chrome.downloads.onChanged.addListener((d) => {
  if (kept.has(d.id) && d.state && d.state.current !== "in_progress") {
    kept.delete(d.id);
    syncBrowserUi();
  }
});
chrome.storage.onChanged.addListener((c, area) => area === "local" && c.takeover && syncBrowserUi());
chrome.runtime.onStartup.addListener(syncBrowserUi);
syncBrowserUi();

// ---- Settings kept in WinDM (Settings › Browser, owner 2026-11-29): Send browser downloads to WinDM, Video button on
// web pages, Sites to skip. WinDM is the source; the add-on keeps the last copy in storage (used when WinDM isn't
// running). Asked at most every 30 s: at start, when a page loads (content.js) and when the pop-up opens.
const browserLabel = IS_FIREFOX ? "Firefox" : (navigator.userAgentData && navigator.userAgentData.brands.some((b) => /Edge/i.test(b.brand))) || /Edg\//.test(navigator.userAgent) ? "Edge" : "Chrome";
let prefsAt = 0;
function storePrefs(reply) {
  if (!reply || reply.type !== "prefs") return false;
  return chrome.storage.local.get("rules").then(({ rules = DEFAULT_RULES }) =>
    chrome.storage.local
      .set({
        takeover: reply.takeover,
        videoButton: reply.video_button,
        // Only these file types / Smallest file to take: in WinDM since 1.9.19 (an older WinDM doesn't send them).
        rules: { ...rules, exclude: reply.skip_sites.join(" "), ...(Array.isArray(reply.types) ? { types: reply.types.join(", "), minSizeKB: reply.min_size_kb || 0 } : {}) },
      })
      .then(() => true)
  );
}
async function syncPrefs(force) {
  if (!force && Date.now() - prefsAt < 30000) return;
  prefsAt = Date.now();
  let reply = await request({ type: "prefs", id: nextId(), browser: browserLabel }, 4000);
  if (!reply || reply.type !== "prefs") return;
  // Once: what the pop-up had before WinDM kept these (its switch, a skip list typed there) goes over to WinDM, so the
  // first sync doesn't replace the person's own choices with WinDM's defaults.
  const { rules = DEFAULT_RULES, prefsMoved, rulesMoved, takeover = true } = await chrome.storage.local.get(["rules", "prefsMoved", "rulesMoved", "takeover"]);
  // Once (1.9.19): the pop-up's file types and smallest size go over to WinDM, which keeps them from then on.
  // Marked as moved only once WinDM has them, so a WinDM that closes in between can't wipe the pop-up's list.
  if (!rulesMoved && Array.isArray(reply.types)) {
    const change = {};
    if (reply.types.length === 0 && listOf(rules.types).length > 0) change.types = listOf(rules.types);
    if (!reply.min_size_kb && rules.minSizeKB > 0) change.min_size_kb = rules.minSizeKB;
    if (Object.keys(change).length) {
      const moved = await request({ type: "set_prefs", id: nextId(), ...change }, 4000);
      if (!moved || moved.type !== "prefs") return;
      reply = moved;
    }
    await chrome.storage.local.set({ rulesMoved: true });
  }
  if (!prefsMoved) {
    await chrome.storage.local.set({ prefsMoved: true });
    const change = {};
    if (takeover !== reply.takeover) change.takeover = takeover;
    if (reply.skip_sites.length === 0 && listOf(rules.exclude).length > 0) change.skip_sites = listOf(rules.exclude);
    if (Object.keys(change).length) return storePrefs(await request({ type: "set_prefs", id: nextId(), ...change }, 4000));
  }
  await chrome.storage.local.set({ prefsMoved: true });
  return storePrefs(reply);
}
/** The pop-up changed the switch or the skip list: WinDM keeps it (its answer is stored back). */
async function setPrefs(change) {
  return storePrefs(await request({ type: "set_prefs", id: nextId(), ...change }, 4000));
}
chrome.runtime.onStartup.addListener(() => syncPrefs(true));
syncPrefs(true);

chrome.downloads.onCreated.addListener(async (item) => {
  const { takeover = true, rules = DEFAULT_RULES } = await chrome.storage.local.get(["takeover", "rules"]);
  const url = item.finalUrl || item.url;
  if (!takeover) return;
  // Only a download that has just started. When the browser starts again it reports its old
  // download history too; those must never be sent to WinDM (owner: 20-30 windows at once).
  const started = Date.parse(item.startTime || "");
  // Firefox reports every new download with exists: false (its file isn't written yet; Firefox test 2026-12-05), so
  // there only the start time tells a new download from history.
  if (item.state !== "in_progress" || (item.exists === false && !IS_FIREFOX) || !(started > 0) || Date.now() - started > 30000) return;
  if (!/^https?:/i.test(url)) return keepVisible(item.id); // blob:, data: and file: stay in the browser
  if (recentlySent(url)) return;
  const keep = keepInBrowser(item, url, { ...DEFAULT_RULES, ...rules });
  if (keep) {
    keepVisible(item.id);
    return console.log("windm: browser keeps download:", keep);
  }
  // Pause the browser's copy while WinDM answers: if WinDM can't take it,
  // the browser simply continues, so nothing is ever lost.
  chrome.downloads.pause(item.id, () => void chrome.runtime.lastError);
  const handled = (ok) => {
    if (ok) {
      chrome.downloads.cancel(item.id, () => {
        void chrome.runtime.lastError;
        // A small file on a fast link can finish before the pause above (Edge add-on test 2026-11-29: a copy stayed
        // in Downloads): WinDM has it, so the browser's finished copy goes.
        chrome.downloads.search({ id: item.id }, (found) => {
          void chrome.runtime.lastError;
          const done = found && found[0] && found[0].state === "complete" && found[0].exists !== false;
          const erase = () => chrome.downloads.erase({ id: item.id });
          if (done) chrome.downloads.removeFile(item.id, () => (void chrome.runtime.lastError, erase()));
          else erase();
        });
      });
    } else {
      keepVisible(item.id);
      chrome.downloads.resume(item.id, () => void chrome.runtime.lastError);
    }
  };
  if (item.mime === "application/x-bittorrent" || /\.torrent(\?|#|$)/i.test(url)) {
    const reply = await grab(url, "torrent");
    handled(reply.type === "accepted");
  } else {
    const { name, session } = await browserSession(item, url);
    const id = captureDownload(url, name || (item.filename ? item.filename.split(/[\\/]/).pop() : null), session);
    handoff[id] = handled;
    setTimeout(() => {
      if (handoff[id]) {
        handoff[id](false);
        delete handoff[id];
      }
    }, 20000);
  }
});

// ---- Send a page with a video to WinDM (it opens its quality window)

function grab(url, kind) {
  return request({ type: "grab", id: nextId(), url, kind: kind || "video" });
}

// ---- Media on the page (videos, audio, HLS .m3u8 and DASH .mpd streams),
// noticed from the responses the page loads; listed in the popup with a count
// on the toolbar icon. Kept in session storage (the worker can sleep).

const MEDIA_TYPES = /^(video\/|audio\/|application\/(vnd\.apple\.mpegurl|x-mpegurl|dash\+xml))/i;
const SEGMENT = /\.(ts|m4s|m4f|cmfv|cmfa|vtt|webvtt)(\?|$)/i;

function mediaKind(url, type) {
  if (/\.m3u8(\?|$)/i.test(url) || /mpegurl/i.test(type)) return "HLS stream";
  if (/\.mpd(\?|$)/i.test(url) || /dash\+xml/i.test(type)) return "DASH stream";
  if (/^audio\//i.test(type)) return "Audio";
  return "Video";
}

// The headers a browser always sets itself; any other header a player sent (Origin, a player's own X-… header) is kept
// with the caught request and sent again by WinDM (#25: servers behind players in frames refuse requests without
// Origin). WinDM checks them again (`media::clean_headers`).
const OWN_HEADERS = new Set([
  "host", "cookie", "referer", "user-agent", "range", "content-length", "content-type", "connection", "keep-alive", "transfer-encoding",
  "te", "upgrade", "proxy-authorization", "proxy-connection", "expect", "if-range", "if-none-match", "if-modified-since", "accept-encoding",
  "accept", "accept-language", "cache-control", "pragma", "priority", "dnt", "upgrade-insecure-requests",
]);
function playerHeaders(list) {
  const out = {};
  const pairs = Array.isArray(list) ? list.map((x) => [x.name, x.value]) : Object.entries(list || {});
  for (const [k, v] of pairs) {
    const name = String(k || "").toLowerCase();
    if (!/^[a-z0-9_-]{1,64}$/.test(name) || OWN_HEADERS.has(name) || name.startsWith("sec-") || typeof v !== "string" || !v || v.length > 2048) continue;
    if (Object.keys(out).length < 16) out[name] = v;
  }
  return out;
}

// Round F: the referrer, user agent and the player's other headers (#25) the page sent with each request it made for
// media, so WinDM can ask for a caught stream the same way (some video servers check them). Recent requests only.
const sentHeaders = new Map();
chrome.webRequest.onSendHeaders.addListener(
  (d) => {
    if (d.tabId < 0) return;
    const h = (n) => ((d.requestHeaders || []).find((x) => x.name.toLowerCase() === n) || {}).value || "";
    sentHeaders.delete(d.url);
    sentHeaders.set(d.url, { referer: h("referer"), ua: h("user-agent"), headers: playerHeaders(d.requestHeaders) });
    if (sentHeaders.size > 300) sentHeaders.delete(sentHeaders.keys().next().value);
  },
  { urls: ["http://*/*", "https://*/*"], types: ["media", "xmlhttprequest", "other"] },
  // Chrome / Edge show Referer and Cookie only with "extraHeaders"; Firefox shows them anyway and refuses the word.
  IS_FIREFOX ? ["requestHeaders"] : ["requestHeaders", "extraHeaders"],
);

// Never DRM (owner): a stream list that names a DRM system (Widevine, PlayReady, FairPlay) or SAMPLE-AES, and a DASH
// list with ContentProtection, are marked "drm"; WinDM never fetches keys or licences. A list that names other lists
// (HLS master) is marked "master": it holds every quality.
async function inspectStream(tabId, url) {
  let text = "";
  try {
    const r = await fetch(url, { credentials: "include" });
    if (!r.ok) return;
    text = (await r.text()).slice(0, 200000);
  } catch {
    return;
  }
  const drm = /#EXT-X-(SESSION-)?KEY:[^\n]*(METHOD=SAMPLE-AES|KEYFORMAT="?(?!identity\b)[a-z])/i.test(text) || /<ContentProtection\b/i.test(text);
  const master = /\.mpd(\?|$)/i.test(url) || /dash\+xml|<MPD\b/i.test(text) || /#EXT-X-STREAM-INF/i.test(text);
  const key = `media_${tabId}`;
  const { [key]: list = [] } = await chrome.storage.session.get(key);
  const m = list.find((x) => x.url === url);
  if (!m) return;
  Object.assign(m, { drm, master });
  await chrome.storage.session.set({ [key]: list });
}

async function addMedia(tabId, entry) {
  const key = `media_${tabId}`;
  const { [key]: list = [] } = await chrome.storage.session.get(key);
  const id = entry.url.split("?")[0];
  if (list.some((m) => m.url.split("?")[0] === id)) return false;
  list.push(entry);
  await chrome.storage.session.set({ [key]: list.slice(-30) });
  chrome.action.setBadgeBackgroundColor({ tabId, color: "#0067c0" });
  chrome.action.setBadgeText({ tabId, text: String(Math.min(list.length, 99)) });
  return true;
}

// #25: a stream list with no .m3u8 / .mpd in its address and a type that says nothing (text/plain, octet-stream, none),
// as players behind embeds serve them: caught by what it starts with (#EXTM3U, <MPD). Only small or unsized answers
// (a list is a few KB; pieces are bigger and their size is known), only the first bytes are read, each address once,
// and at most 40 a minute per tab. The frame that loaded it reads it (content.js `sniff_list`: the player's own Origin
// and Referer, which strict servers check); the add-on itself only when that frame can't answer.
const VAGUE_TYPE = /^(|text\/plain|application\/octet-stream|binary\/octet-stream|application\/x-binary|application\/binary|application\/unknown|text\/html)$/i;
const NOT_A_LIST = /\.(js|css|json|html?|php|png|jpe?g|gif|webp|svg|ico|woff2?|ttf|ts|m4s|m4f|mp4|webm|vtt|webvtt|srt|key|aac|mp3)(\?|$)/i;
const sniffed = new Map(); // tab + address without query → when it was read
const listSeen = new Map(); // address without query → "HLS stream" / "DASH stream" (known: no read needed again)
const sniffBudget = new Map(); // tab → [times]
async function sniffList(d, type, header) {
  if (!VAGUE_TYPE.test(type.split(";")[0].trim()) || NOT_A_LIST.test(d.url) || SEGMENT.test(d.url)) return;
  if (/(^|\.)(googlevideo\.com|youtube\.com|google\.com|gstatic\.com|doubleclick\.net|googlesyndication\.com)$/i.test(hostOf(d.url))) return;
  const length = Number((header("content-length") || {}).value || 0);
  if (length > 256 * 1024 || (header("content-range") || {}).value) return;
  const id = d.url.split("?")[0];
  const now = Date.now();
  const sent = sentHeaders.get(d.url) || {}; // the player's own request (a read below is a new one)
  const add = (kind) =>
    addMedia(d.tabId, { url: d.url, kind, size: 0, name: decodeURIComponent(new URL(d.url).pathname.split("/").pop() || "stream"), referer: sent.referer || "", ua: sent.ua || "", headers: sent.headers || {}, at: now });
  if (listSeen.has(id)) return void add(listSeen.get(id)).then(async (added) => added && (await inspectStream(d.tabId, d.url), earlyStream(d.tabId, d.url)));
  const key = `${d.tabId} ${id}`;
  if (sniffed.has(key)) return;
  const times = (sniffBudget.get(d.tabId) || []).filter((t) => now - t < 60000);
  if (times.length >= 40) return;
  times.push(now);
  sniffBudget.set(d.tabId, times);
  sniffed.set(key, now);
  if (sniffed.size > 2000) sniffed.delete(sniffed.keys().next().value);
  // The player often asks for its list before the add-on's script in that frame is ready (it starts when the frame
  // has loaded): asked again for up to ~6 s.
  const ask = () =>
    new Promise((resolve) => {
      const timer = setTimeout(() => resolve(null), 9000);
      chrome.tabs.sendMessage(d.tabId, { type: "sniff_list", url: d.url }, { frameId: d.frameId || 0 }, (r) => {
        clearTimeout(timer);
        resolve(chrome.runtime.lastError ? undefined : r); // undefined: nobody there (yet)
      });
    });
  let fromFrame = await ask();
  for (let i = 0; fromFrame === undefined && i < 4; i++) {
    await new Promise((r) => setTimeout(r, 1500));
    fromFrame = await ask();
  }
  let head = fromFrame && typeof fromFrame.head === "string" ? fromFrame.head : "";
  if (!fromFrame) try {
    const ctrl = new AbortController();
    const timer = setTimeout(() => ctrl.abort(), 8000);
    const r = await fetch(d.url, { credentials: "include", signal: ctrl.signal });
    if (r.ok && r.body) {
      const reader = r.body.getReader();
      const { value } = await reader.read();
      head = new TextDecoder().decode((value || new Uint8Array()).slice(0, 4096));
      reader.cancel().catch(() => {});
    }
    clearTimeout(timer);
  } catch {
    head = "";
  }
  // Not read (refused, gone, timed out): may be tried again later. Read and not a list: never again.
  if (!head) return void sniffed.delete(key);
  const kind = listKind(head);
  if (!kind) return;
  listSeen.set(id, kind);
  if (listSeen.size > 500) listSeen.delete(listSeen.keys().next().value);
  if (await add(kind)) await inspectStream(d.tabId, d.url), earlyStream(d.tabId, d.url);
}

/** "HLS stream" / "DASH stream" from a list's first bytes, else null. */
function listKind(head) {
  const text = String(head || "").replace(/^\uFEFF/, "").trimStart();
  if (/^#EXTM3U/.test(text)) return "HLS stream";
  if (/^(<\?xml[^>]*>\s*)?(<!--[\s\S]*?-->\s*)*<MPD[\s>]/i.test(text)) return "DASH stream";
  return null;
}

// onResponseStarted, not onHeadersReceived: it also fires for a video the browser plays from its cache (a page seen
// before; add-on test 2026-12-02: BitChute's file was never caught on the second visit).
chrome.webRequest.onResponseStarted.addListener(
  (d) => {
    if (d.tabId < 0 || d.statusCode >= 400) return;
    const header = (n) => (d.responseHeaders || []).find((h) => h.name.toLowerCase() === n);
    const type = (header("content-type") || {}).value || "";
    const manifest = /\.(m3u8|mpd)(\?|$)/i.test(d.url);
    if (!manifest && !MEDIA_TYPES.test(type)) return void sniffList(d, type, header);
    // YouTube is handled from the page address (Download video), and stream
    // pieces aren't downloads on their own.
    if (/(^|\.)googlevideo\.com$/i.test(hostOf(d.url)) || SEGMENT.test(d.url)) return;
    if (IG_HOST.test(hostOf(d.url))) return; // Instagram tracks are handled below (video + sound together)
    // A stream's piece the player fetched itself (MPEG-TS pieces with no .ts in the address, owner's test 2026-12-20:
    // a movie page saved one 1.6 MB piece instead of the film). A whole .ts video the page plays is a "media" request.
    if (d.type !== "media" && /^(video|audio)\/(mp2t|iso\.segment)/i.test(type)) return;
    const range = /\/(\d+)$/.exec((header("content-range") || {}).value || "");
    const size = range ? Number(range[1]) : Number((header("content-length") || {}).value || 0);
    const kind = mediaKind(d.url, type);
    if (!kind.includes("stream") && size > 0 && size < 512 * 1024) return; // short clips and pieces
    const sent = sentHeaders.get(d.url) || {};
    addMedia(d.tabId, { url: d.url, kind, size: kind.includes("stream") ? 0 : size, name: decodeURIComponent(new URL(d.url).pathname.split("/").pop() || "media"), referer: sent.referer || "", ua: sent.ua || "", headers: sent.headers || {}, at: Date.now() }).then(
      // Once per stream: a live stream's list is asked for again every few seconds.
      async (added) => added && kind.includes("stream") && (await inspectStream(d.tabId, d.url), earlyStream(d.tabId, d.url)),
    );
  },
  { urls: ["http://*/*", "https://*/*"], types: ["media", "xmlhttprequest", "other"] },
  ["responseHeaders"],
);

// ---- Instagram (no login): Instagram blocks yt-dlp for people who aren't
// logged in, so on Instagram WinDM saves the reel the browser is playing. The
// page plays it as two tracks (video, sound) from Instagram's video servers in
// byte-range pieces; without the range parameters each link is the whole
// track. WinDM downloads both and joins them with FFmpeg. No cookies are read.

const IG_HOST = /(^|\.)(cdninstagram\.com|fbcdn\.net)$/i;

function igTrack(rawUrl, headers) {
  let u;
  try {
    u = new URL(rawUrl);
  } catch {
    return null;
  }
  if (!IG_HOST.test(u.hostname) || !/\.mp4$/i.test(u.pathname)) return null;
  const start = Number(u.searchParams.get("bytestart") || 0);
  u.searchParams.delete("bytestart");
  u.searchParams.delete("byteend");
  let tag = "";
  try {
    tag = atob(decodeURIComponent(u.searchParams.get("efg") || "").replace(/-/g, "+").replace(/_/g, "/"));
  } catch {
    /* no tag: decide by the content type */
  }
  const type = ((headers || []).find((h) => h.name.toLowerCase() === "content-type") || {}).value || "";
  const audio = /audio/i.test(tag) || /^audio\//i.test(type);
  const range = /\/(\d+)$/.exec(((headers || []).find((h) => h.name.toLowerCase() === "content-range") || {}).value || "");
  // The tag names the reel ("xpv_asset_id"): the video and sound of one reel share it.
  let asset = "";
  try {
    asset = String(JSON.parse(tag).xpv_asset_id || "");
  } catch {
    /* older tags: paired by time */
  }
  return { url: u.toString(), kind: audio ? "audio" : "video", size: range ? Number(range[1]) : 0, t: Date.now(), start, asset };
}

// onResponseStarted, not onHeadersReceived: it also fires for a video the browser plays from its cache (a page seen
// before; add-on test 2026-12-02: BitChute's file was never caught on the second visit).
chrome.webRequest.onResponseStarted.addListener(
  (d) => {
    if (d.tabId < 0 || d.statusCode >= 400) return;
    const track = igTrack(d.url, d.responseHeaders);
    if (!track) return;
    const key = `ig_${d.tabId}`;
    chrome.storage.session.get(key).then((r) => {
      const old = (r[key] || []).find((x) => x.url === track.url);
      const list = (r[key] || []).filter((x) => x.url !== track.url);
      // Instagram preloads the next reels (only their first piece); the reel on screen keeps
      // asking for further pieces while it plays. Count both to tell them apart (owner: wrong reel).
      list.push({ ...track, hits: (old ? old.hits : 0) + 1, maxStart: Math.max(old ? old.maxStart : 0, track.start), first: old ? old.first : track.t, size: track.size || (old ? old.size : 0) });
      chrome.storage.session.set({ [key]: list.slice(-30) });
    });
  },
  { urls: ["https://*.cdninstagram.com/*", "https://*.fbcdn.net/*"], types: ["media", "xmlhttprequest", "other"] },
  ["responseHeaders"],
);

/**
 * The reels the Instagram tab loaded, the one playing first. A reel is "playing" when its video
 * track was asked for more than its first piece. `sure` is false when WinDM can't tell which reel is
 * on screen: then the page shows thumbnails of the last few to pick from (owner).
 */
async function igStreams(tabId) {
  const key = `ig_${tabId}`;
  const list = (await chrome.storage.session.get(key))[key] || [];
  const playing = (x) => x.hits >= 2 && x.maxStart > 0;
  const videos = list.filter((x) => x.kind === "video").sort((a, b) => Number(playing(b)) - Number(playing(a)) || b.t - a.t);
  const audios = list.filter((x) => x.kind === "audio");
  const reels = videos.slice(0, 6).map((v) => {
    const same = v.asset && audios.find((a) => a.asset === v.asset);
    // no shared tag: the sound track that was busy at the same time
    const near = audios.filter((a) => playing(a) === playing(v)).sort((a, b) => Math.abs(a.t - v.t) - Math.abs(b.t - v.t))[0];
    return { video: v, audio: same || near || null, playing: playing(v) };
  });
  const sure = reels.length > 0 && reels[0].playing && !(reels[1] && reels[1].playing && Math.abs(reels[0].video.t - reels[1].video.t) < 2000);
  return { video: reels[0] ? reels[0].video : null, audio: reels[0] ? reels[0].audio : null, reels, sure };
}

// A new page in the tab: start a new list (its main request comes before the media's).
chrome.webRequest.onBeforeRequest.addListener(
  (d) => {
    if (d.tabId < 0) return;
    chrome.storage.session.remove(`media_${d.tabId}`);
    chrome.storage.session.remove(`ig_${d.tabId}`);
    chrome.action.setBadgeText({ tabId: d.tabId, text: "" });
  },
  { urls: ["http://*/*", "https://*/*"], types: ["main_frame"] },
);
chrome.tabs.onRemoved.addListener((tabId) => chrome.storage.session.remove(`media_${tabId}`));

// ---- Right-click menu

chrome.runtime.onInstalled.addListener(() => {
  // Pages already open keep the old content script, which can't reach this new copy (owner, v1.9.5 test #8): give
  // them a fresh one (the old one steps aside, content.js). Browser pages and the store refuse; that's fine.
  chrome.tabs.query({ url: ["http://*/*", "https://*/*"] }, (tabs) => {
    for (const tab of tabs) chrome.scripting.executeScript({ target: { tabId: tab.id, allFrames: true }, files: ["content.js"] }).catch(() => {});
  });
  // The page readers too (Edge add-on test 2026-11-29: an X post opened before the update waited ~5 s for WinDM's
  // own lookup instead of showing its qualities at once). YouTube's open video is read at once; X and Instagram see
  // what loads from now on.
  const readers = [
    { file: "page-data.js", url: ["https://www.youtube.com/*", "https://m.youtube.com/*", "https://x.com/*", "https://twitter.com/*", "https://mobile.x.com/*"] },
    { file: "ig-page.js", url: ["https://www.instagram.com/*"] },
  ];
  for (const r of readers)
    chrome.tabs.query({ url: r.url }, (tabs) => {
      for (const tab of tabs) chrome.scripting.executeScript({ target: { tabId: tab.id }, files: [r.file], world: "MAIN" }).catch(() => {});
    });
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({ id: "windm-link", title: "Download with WinDM", contexts: ["link", "image", "video", "audio"] });
    chrome.contextMenus.create({ id: "windm-video", title: "Download video from this page with WinDM", contexts: ["page", "video"] });
    chrome.contextMenus.create({ id: "windm-all", title: "Download all links with WinDM", contexts: ["page", "link"] });
    chrome.contextMenus.create({ id: "windm-selected", title: "Download selected links with WinDM", contexts: ["selection"] });
    chrome.contextMenus.create({ id: "windm-gif", title: "Save GIF/sticker with WinDM", contexts: ["image", "video"] });
  });
});

// ---- GIFs & stickers: saved by WinDM into Downloads\GIFs & Stickers\<site>.

function saveGif(url, page, name) {
  return request({ type: "gif", id: nextId(), url, page, name: name || null });
}

// ---- SVG grabber: the page script collects the SVGs; .svg files it only
// knows by address are fetched here (the extension may read any site, the
// page script may not), then everything goes to WinDM's SVG grabber page.

async function grabSvgs(tab) {
  const found = await new Promise((resolve) =>
    chrome.tabs.sendMessage(tab.id, { type: "collect_svgs" }, { frameId: 0 }, (r) => resolve(chrome.runtime.lastError ? null : r)),
  );
  if (!found) return { type: "error", message: "Reload the page once, then try again." };
  const items = found.items.slice();
  const queue = found.urls.slice();
  const worker = async () => {
    while (queue.length) {
      const u = queue.shift();
      try {
        const res = await fetch(u.url, { credentials: "omit" });
        const text = await res.text();
        if (/<svg[\s>]/i.test(text) && text.length < 2_000_000) items.push({ name: u.name, svg: text.slice(text.indexOf("<svg")), source: u.source });
      } catch {
        /* unreachable file: skip it */
      }
    }
  };
  await Promise.all(Array.from({ length: 8 }, worker));
  if (items.length === 0) return { type: "error", message: "No SVGs found on this page." };
  const reply = await request({ type: "svgs", id: nextId(), page: tab.url, title: tab.title || "", items });
  return reply.type === "accepted" ? { type: "accepted", count: items.length } : reply;
}

/** Send the page's links (all, or only those in the selection) to WinDM's checklist. */
function sendLinks(tab, frameId, selection) {
  chrome.tabs.sendMessage(tab.id, { type: "collect_links", selection }, { frameId: frameId || 0 }, (reply) => {
    if (chrome.runtime.lastError || !reply || !reply.links || reply.links.length === 0) return;
    request({ type: "links", id: nextId(), page: tab.url, urls: reply.links.map((l) => l.url), names: reply.links.map((l) => l.name) });
  });
}

chrome.contextMenus.onClicked.addListener((info, tab) => {
  if (info.menuItemId === "windm-link") {
    const url = info.srcUrl || info.linkUrl;
    if (url && /^magnet:/i.test(url)) grab(url, "torrent");
    else if (url && /^https?:/.test(url)) captureDownload(url, null);
  } else if (info.menuItemId === "windm-video") {
    grab(info.frameUrl || info.pageUrl, "video");
  } else if (info.menuItemId === "windm-gif" && info.srcUrl && /^https?:/i.test(info.srcUrl)) {
    saveGif(info.srcUrl, info.pageUrl || (tab && tab.url) || "", null);
  } else if ((info.menuItemId === "windm-all" || info.menuItemId === "windm-selected") && tab) {
    sendLinks(tab, info.frameId, info.menuItemId === "windm-selected");
  }
});

chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  if (message && message.type === "grab_page") {
    grab(message.url, message.kind).then(sendResponse);
    return true;
  }
  if (message && message.type === "prefetch_formats") {
    prefetchFormats(message.url, message.referer ? { referer: message.referer, ua: message.ua } : null);
    return false;
  }
  if (message && message.type === "video_formats") {
    // Firefox: a container tab's own cookies (cookieStoreId); Chrome / Edge have none and pass undefined.
    const store = _sender.tab && _sender.tab.cookieStoreId;
    (message.full ? fullFormats(message, store) : message.referer !== undefined ? streamFormats(message, store) : videoFormats(message.url, store)).then(sendResponse);
    return true;
  }
  if (message && message.type === "page_streams" && _sender.tab) {
    // Round F: the streams and video files this tab loaded, newest first, for the Download video button on sites
    // WinDM doesn't know by name; with the tab's title for the file name.
    const key = `media_${_sender.tab.id}`;
    chrome.storage.session.get(key).then((r) => sendResponse({ media: (r[key] || []).slice().reverse(), title: _sender.tab.title || "" }));
    return true;
  }
  if (message && message.type === "tab_page" && _sender.tab) {
    // A player inside a frame (Dailymotion's on its own page, a news site's embed) asks for the page it sits on.
    sendResponse({ url: _sender.tab.url || "", title: _sender.tab.title || "" });
    return false;
  }
  if (message && message.type === "save_gif") {
    saveGif(message.url, message.page, message.name).then(sendResponse);
    return true;
  }
  if (message && message.type === "grab_svgs" && message.tab) {
    grabSvgs(message.tab).then(sendResponse);
    return true;
  }
  if (message && message.type === "ig_streams" && _sender.tab) {
    igStreams(_sender.tab.id).then(sendResponse);
    return true;
  }
  if (message && message.type === "sync_prefs") {
    syncPrefs(!!message.force).then(() => sendResponse(true), () => sendResponse(false));
    return true;
  }
  if (message && message.type === "set_prefs") {
    setPrefs(message.change || {}).then(sendResponse, () => sendResponse(false));
    return true;
  }
  if (message && message.type === "video_download") {
    // youtube.com cookies go along only if this video's qualities needed them; a caught stream takes its own site's.
    const stream = message.referer !== undefined;
    const cookies = stream ? null : ytCookiesFor[message.url] || null;
    delete ytCookiesFor[message.url];
    (stream || (!cookies && !isYouTube(message.url)) ? cookiesFor(message.url, _sender.tab && _sender.tab.cookieStoreId) : Promise.resolve(cookies))
      .then((c) =>
        request({ type: "video", id: nextId(), url: message.url, quality: message.quality, title: message.title || null, thumbnail: message.thumbnail || null, site: message.site || null, label: message.label || null, size: message.size || null, streams: message.streams || [], formats: Array.isArray(message.formats) ? message.formats : [], cookies: c, ...(stream ? { referer: message.referer || null, user_agent: message.ua || null, headers: message.headers || {} } : {}) }),
      )
      .then(sendResponse);
    return true;
  }
  if (message && message.type === "grab_video") {
    grab(message.url, "video").then(sendResponse);
    return true;
  }
  if (message && message.type === "bypass") {
    bypassUntil = Date.now() + 10000; // the next download (Alt+click) stays in the browser
    return false;
  }
  if (message && message.type === "list_media") {
    const key = `media_${message.tabId}`;
    chrome.storage.session.get(key).then((r) => sendResponse({ media: r[key] || [] }));
    return true;
  }
  if (message && message.type === "send_links" && message.tab) {
    sendLinks(message.tab, 0, false);
    return false;
  }
  if (message && message.type === "ping") {
    ping().then((ok) => sendResponse({ ok }));
    return true;
  }
  if (message && message.type === "list_downloads") {
    sendResponse({ downloads });
    return true;
  }
  if (message && message.type === "cancel_download" && message.id) {
    connectToHost().postMessage({ type: "cancel", id: message.id });
    return false;
  }
  return false;
});

loadDownloadsFromStorage();
