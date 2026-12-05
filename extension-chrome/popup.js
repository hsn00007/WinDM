// WinDM pop-up (Figma 175060-11913). Builds DOM with textContent only (URLs and names are untrusted).
const $ = (id) => document.getElementById(id);
const IS_FIREFOX = chrome.runtime.getURL("").startsWith("moz-extension:");
const browserName = IS_FIREFOX ? "Firefox" : (navigator.userAgentData && navigator.userAgentData.brands.some((b) => /Edge/i.test(b.brand))) || /Edg\//.test(navigator.userAgent) ? "Edge" : "the browser";

function formatBytes(n) {
  if (!n) return "";
  const units = ["B", "KB", "MB", "GB"];
  let v = n, i = 0;
  while (v >= 1024 && i < units.length - 1) { v /= 1024; i++; }
  return `${v.toFixed(v < 10 && i > 0 ? 1 : 0)} ${units[i]}`;
}
function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}
function icon(name, cls = "ico") {
  const box = el("span", cls);
  const img = el("img");
  img.src = `images/ui/${name}.svg`;
  img.alt = "";
  box.append(img);
  return box;
}

// A short answer in the footer, then back to the take-over line.
let footTimer = null;
async function footer(text, err) {
  clearTimeout(footTimer);
  const f = $("footText");
  if (text) {
    f.className = `grow ${err ? "err" : "msg"}`;
    f.textContent = text;
    footTimer = setTimeout(() => footer(), 4000);
    return;
  }
  const { takeover = true } = await chrome.storage.local.get("takeover");
  f.className = "grow";
  f.textContent = takeover ? `Downloads from ${browserName} go to WinDM` : `Downloads stay in ${browserName}`;
}
const answer = (r, ok) => (r && r.type === "accepted" ? footer(ok) : footer((r && r.message) || "WinDM isn't available", true));

function videoRow(name, sub, thumb, onDownload) {
  const row = el("div", "video");
  if (thumb) {
    const img = el("img", "thumb");
    img.src = thumb;
    img.alt = "";
    img.referrerPolicy = "no-referrer";
    row.append(img);
  } else {
    const box = el("span", "thumb");
    box.append(icon("video"));
    row.append(box);
  }
  const lines = el("div", "grow lines");
  lines.append(el("span", "name", name), el("span", "sub", sub));
  const b = el("button", "icon-btn");
  b.title = "Download this video";
  b.append(icon("download"));
  b.onclick = () => {
    b.disabled = true;
    onDownload((ok) => (b.disabled = ok));
  };
  row.append(lines, b);
  return row;
}

async function init() {
  footer();
  // Firefox lets people switch off an add-on's access to sites (MDN, manifest.json host_permissions): without it no
  // download or video is seen. Ask again from here; the request must come straight from the click.
  if (IS_FIREFOX && chrome.permissions) {
    const all = { origins: ["<all_urls>"] };
    chrome.permissions.contains(all).then((has) => ($("access").hidden = has), () => {});
    $("allow").onclick = () => chrome.permissions.request(all).then((ok) => ($("access").hidden = ok), () => {});
  }
  chrome.runtime.sendMessage({ type: "ping" }, (r) => {
    const ok = !chrome.runtime.lastError && r && r.ok;
    $("dot").className = `dot ${ok ? "on" : "off"}`;
    $("statusText").textContent = ok ? "Connected" : "Not connected";
    if (!ok) footer("Can't reach WinDM. Install or open WinDM, then restart the browser.", true);
  });
  const show = (what) => chrome.runtime.sendMessage({ type: "grab_page", url: `windm:${what}`, kind: what }, (r) => answer(r, "Opened in WinDM"));
  $("settings").onclick = () => show("settings");
  $("openApp").onclick = () => show("app");

  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  const url = tab && tab.url;
  const web = !!url && /^https?:/.test(url);

  // Videos on this page: the page's own video (YouTube / X data), then the videos and streams it played.
  const page = web ? await new Promise((resolve) => chrome.tabs.sendMessage(tab.id, { type: "page_video" }, { frameId: 0 }, (r) => resolve(chrome.runtime.lastError ? null : r))) : null;
  const media = web ? await new Promise((resolve) => chrome.runtime.sendMessage({ type: "list_media", tabId: tab.id }, (r) => resolve((r && r.media) || []))) : [];
  const rows = [];
  const grabVideo = (link) => (done) =>
    chrome.runtime.sendMessage({ type: "grab_video", url: link }, (r) => {
      answer(r, "Opened in WinDM. Pick a quality there.");
      done(r && r.type === "accepted");
    });
  if (page) {
    const top = page.formats.find((f) => /^\d+$/.test(f.id));
    const sub = [top ? `${top.id}p` : "", "MP4", top && top.size ? formatBytes(top.size) : ""].filter(Boolean).join(" · ");
    rows.push(videoRow(page.title || "Video", sub, page.thumbnail, grabVideo(page.url)));
  }
  for (const m of media.slice().reverse()) rows.push(videoRow(m.name, [m.kind, formatBytes(m.size)].filter(Boolean).join(" · "), null, grabVideo(m.url)));
  $("videosTitle").textContent = `Videos on this page · ${rows.length}`;
  if (rows.length) $("videos").replaceChildren(...rows);
  else $("videos").replaceChildren(el("div", "empty", web ? "No videos yet. Play the video, then open this again." : "Not a web page"));

  $("svgs").disabled = !web;
  $("svgs").onclick = () => {
    $("svgs").disabled = true;
    footer("Collecting SVGs…");
    chrome.runtime.sendMessage({ type: "grab_svgs", tab: { id: tab.id, url, title: tab.title } }, (r) => {
      $("svgs").disabled = false;
      answer(r, r && r.count ? `${r.count} SVGs opened in WinDM.` : "Opened in WinDM");
    });
  };
  $("grabPage").disabled = !web;
  $("grabPage").onclick = () => chrome.runtime.sendMessage({ type: "grab_page", url, kind: "page" }, (r) => answer(r, "Opened in WinDM's Site grabber"));

  // Change: the take-over switch and rules.
  $("change").onclick = () => {
    const open = $("changeView").hidden;
    $("changeView").hidden = !open;
    $("mainView").hidden = open;
    $("change").textContent = open ? "Done" : "Change";
  };
  // The switch and the skip list are kept in WinDM (Settings › Browser): get WinDM's copy first.
  await chrome.runtime.sendMessage({ type: "sync_prefs", force: true }).catch(() => {});
  const { rules = {} } = await chrome.storage.local.get("rules");
  const fields = { minSize: "minSizeKB", types: "types", exclude: "exclude" };
  for (const [elId, key] of Object.entries(fields)) {
    const input = $(elId);
    input.value = rules[key] ?? (key === "minSizeKB" ? 0 : "");
    input.onchange = async () => {
      const { rules: cur = {} } = await chrome.storage.local.get("rules");
      cur[key] = key === "minSizeKB" ? Math.max(0, Number(input.value) || 0) : input.value.trim();
      await chrome.storage.local.set({ rules: cur });
      if (key === "exclude") chrome.runtime.sendMessage({ type: "set_prefs", change: { skip_sites: cur.exclude.split(/[\s,;]+/).filter(Boolean) } }).catch(() => {});
      // Kept in WinDM too since 1.9.19 (Settings › Browser).
      if (key === "types") chrome.runtime.sendMessage({ type: "set_prefs", change: { types: cur.types.split(/[\s,;]+/).filter(Boolean) } }).catch(() => {});
      if (key === "minSizeKB") chrome.runtime.sendMessage({ type: "set_prefs", change: { min_size_kb: cur.minSizeKB } }).catch(() => {});
    };
  }
  const box = $("takeover");
  const { takeover = true } = await chrome.storage.local.get("takeover");
  box.checked = takeover;
  box.onchange = () =>
    chrome.storage.local
      .set({ takeover: box.checked })
      .then(() => chrome.runtime.sendMessage({ type: "set_prefs", change: { takeover: box.checked } }).catch(() => {}))
      .then(() => footer());
}

init();
