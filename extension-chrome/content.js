// "Download with WinDM" button on videos, like IDM's download panel.
// When the pointer is over a video (YouTube, X, Instagram, any site), a small
// button appears at its top-right corner. Clicking it lists the video's
// qualities with their sizes (read by WinDM with yt-dlp); picking one
// downloads it in WinDM.
// Built with DOM methods and textContent only; styles live in a shadow root so
// the page can't change them and they can't change the page.
(() => {
  // After the extension is reloaded or updated, a page that was already open keeps this script, but it can't reach
  // the extension any more (Chrome: "Extension context invalidated"): the menu showed the caption and stopped (owner,
  // v1.9.5 test #8). The extension then puts a fresh copy in (background.js, onInstalled): the old one steps aside.
  if (window.__windmVideoButton && window.__windmVideoButton.retire) window.__windmVideoButton.retire();
  let retired = false;
  const gone = () => {
    try {
      if (!retired && chrome.runtime && chrome.runtime.id) return false;
    } catch {}
    retire();
    return true;
  };
  function retire() {
    retired = true;
    host.remove();
    gifHost.remove();
  }
  window.__windmVideoButton = { retire };

  const MIN_W = 200;
  const MIN_H = 110;

  const host = document.createElement("div");
  host.dataset.windm = "";
  host.style.cssText = "all: initial; position: fixed; z-index: 2147483647; top: 0; left: 0; display: none;";
  const root = host.attachShadow({ mode: "closed" });
  const style = document.createElement("style");
  // Figma "Download video button" + "Quality menu" (175047-10706 / 10709): frost #2C2C2C 98 %, black 20 % border,
  // 8 px corners; rows 7 12, 6 px corners, hover white 5 %; title and sizes white 53 %; divider white 8 %.
  style.textContent = `
    button {
      all: unset; box-sizing: border-box; cursor: pointer; display: flex; align-items: center; gap: 8px;
      padding: 7px 12px; border-radius: 8px;
      font: 600 13px "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif; color: #fff;
      background: rgba(44, 44, 44, 0.98); border: 1px solid rgba(0, 0, 0, 0.2); backdrop-filter: blur(30px);
      transition: background 120ms ease;
    }
    button:hover { background: rgba(50, 50, 50, 0.98); }
    button:active { background: rgba(40, 40, 40, 0.98); }
    button > img { width: 16px; height: 16px; }
    .msg { font-weight: 400; color: rgba(255, 255, 255, 0.8); }
    .menu {
      display: none; position: absolute; top: calc(100% + 6px); right: 0; width: 300px; box-sizing: border-box; padding: 4px;
      background: rgba(44, 44, 44, 0.98); border: 1px solid rgba(0, 0, 0, 0.2); border-radius: 8px;
      box-shadow: 0 8px 16px rgba(0, 0, 0, 0.28); backdrop-filter: blur(30px);
      font: 400 13px "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif; color: #fff;
    }
    .menu.open { display: block; }
    .title { padding: 8px 12px 6px; font-size: 12px; color: rgba(255, 255, 255, 0.53); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
    .item { all: unset; box-sizing: border-box; display: flex; width: 100%; align-items: center; gap: 12px; padding: 7px 12px; border-radius: 6px; cursor: pointer; font-size: 13px; }
    .item { transition: background-color 83ms cubic-bezier(0.33, 0, 0.67, 1); } /* Fluent durationFaster, curveEasyEase */
    .item:hover { background: rgba(255, 255, 255, 0.05); }
    .item:active { background: rgba(255, 255, 255, 0.03); }
    .ico { width: 16px; height: 16px; flex-shrink: 0; display: flex; align-items: center; justify-content: center; }
    .divider { padding: 4px 8px; } .divider::after { content: ""; display: block; height: 1px; background: rgba(255, 255, 255, 0.08); }
    .item .q { flex: 1; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; } /* "2160p 4K" on one line (v1.8 test #60) */
    .item .size { color: rgba(255, 255, 255, 0.53); font-size: 12px; white-space: nowrap; }
    .item .thumb { width: 64px; height: 36px; object-fit: cover; border-radius: 4px; background: #000; flex-shrink: 0; }
    .note { padding: 8px 12px; color: rgba(255, 255, 255, 0.77); }
    .err { color: #ff99a4; }
  `;
  const button = document.createElement("button");
  button.type = "button";
  const icon = document.createElement("img");
  icon.src = chrome.runtime.getURL("images/ui/logo.png");
  icon.alt = "";
  const label = document.createElement("span");
  label.textContent = "Download video";
  button.append(icon, label);
  const menu = document.createElement("div");
  menu.className = "menu";
  const wrap = document.createElement("div");
  wrap.style.position = "relative";
  wrap.append(button, menu);
  root.append(style, wrap);

  let current = null;
  let hideTimer = null;
  let busy = false;

  function place(video) {
    const r = video.getBoundingClientRect();
    if (r.width < MIN_W || r.height < MIN_H) return false;
    host.style.top = `${Math.max(8, r.top + 10)}px`;
    host.style.left = `${Math.max(8, r.right - 10 - (host.offsetWidth || 160))}px`;
    return true;
  }

  // Settings › Browser › Video button on web pages (kept in WinDM, copied here by background.js).
  let buttonOn = true;
  chrome.storage.local.get("videoButton").then(({ videoButton = true }) => (buttonOn = videoButton)).catch(() => {});
  chrome.storage.onChanged.addListener((c, area) => {
    if (area === "local" && c.videoButton) {
      buttonOn = c.videoButton.newValue !== false;
      if (!buttonOn) host.style.display = "none";
    }
  });
  try {
    chrome.runtime.sendMessage({ type: "sync_prefs" }).catch(() => {});
  } catch {}

  function show(video) {
    if (!buttonOn) return;
    if (!document.body.contains(host)) document.documentElement.append(host);
    if (video !== current) prefetch(videoPageUrl(video));
    current = video;
    host.style.display = "block";
    // Placed after it shows: hidden, its width reads 0 and the button jumped ~17 px on the next move (#28).
    if (!place(video)) host.style.display = "none";
    else place(video);
    clearTimeout(hideTimer);
  }

  function hideSoon() {
    clearTimeout(hideTimer);
    hideTimer = setTimeout(() => {
      if (!busy) {
        host.style.display = "none";
        current = null;
      }
    }, 1500);
  }

  // YouTube plays a short preview when the mouse rests on a thumbnail; the button did nothing there (owner, v1.8
  // test #66: only on the video page and Shorts).
  const ytPreview = (v) => /(^|\.)youtube\.com$/.test(location.hostname) && (!/^\/(watch|shorts\/)/.test(location.pathname) || v.closest("ytd-video-preview, #inline-player, #inline-preview-player"));

  // No button on video calls (owner, 2026-11-29: it showed on a Google Meet call and failed with "Unsupported URL"):
  // a video fed live by a camera, a screen share or a call (srcObject = MediaStream) can't be downloaded, on any site,
  // and call sites get none at all.
  const CALL_SITES = /(^|\.)(meet\.google\.com|zoom\.us|zoom\.com|teams\.microsoft\.com|teams\.live\.com|webex\.com|whereby\.com|meet\.jit\.si|discord\.com|app\.slack\.com|web\.skype\.com|daily\.co)$/;
  const callSite = CALL_SITES.test(location.hostname);
  const liveStream = (v) => typeof MediaStream !== "undefined" && v.srcObject instanceof MediaStream;

  function videoAt(x, y) {
    if (callSite) return null;
    for (const v of document.querySelectorAll("video")) {
      if (ytPreview(v) || liveStream(v)) continue;
      const r = v.getBoundingClientRect();
      // GIF-like videos (X "GIF"s) get the Save GIF button instead
      if (r.width >= MIN_W && r.height >= MIN_H && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom && !gifUrlOf(v)) return v;
    }
    return null;
  }

  let pending = false;
  document.addEventListener(
    "mousemove",
    (e) => {
      if (pending || gone()) return;
      // While the quality list is open nothing moves: re-placing the button on
      // every mouse move made the list's hover flicker.
      if (menu.classList.contains("open")) return;
      pending = true;
      requestAnimationFrame(() => {
        pending = false;
        const v = videoAt(e.clientX, e.clientY);
        if (v) show(v);
        else if (current && !host.matches(":hover")) hideSoon();
      });
    },
    { passive: true },
  );
  for (const ev of ["scroll", "resize"]) window.addEventListener(ev, () => current && place(current), { passive: true });
  host.addEventListener("mouseenter", () => clearTimeout(hideTimer));
  host.addEventListener("mouseleave", hideSoon);

  function say(text, ms) {
    label.textContent = text;
    setTimeout(() => {
      label.textContent = "Download video";
      busy = false;
    }, ms);
  }

  // Hold Alt while clicking a link: the browser downloads it itself (WinDM skips it).
  document.addEventListener(
    "click",
    (e) => {
      if (e.altKey && e.target instanceof Element && e.target.closest("a[href]")) chrome.runtime.sendMessage({ type: "bypass" });
    },
    true,
  );

  // "Download all links" / "Download selected links": the links of this frame.
  chrome.runtime.onMessage.addListener((msg, _sender, reply) => {
    if (!msg || msg.type !== "collect_links") return false;
    const sel = window.getSelection();
    const seen = new Set();
    const links = [];
    const add = (url, name) => {
      if (!/^https?:/i.test(url) || seen.has(url)) return;
      seen.add(url);
      links.push({ url, name: (name || "").trim().slice(0, 200) });
    };
    for (const a of document.querySelectorAll("a[href]")) {
      if (msg.selection && !(sel && sel.rangeCount && sel.containsNode(a, true))) continue;
      add(a.href, a.textContent);
    }
    if (!msg.selection) {
      for (const m of document.querySelectorAll("img[src], video[src], audio[src], source[src]")) add(m.src, m.getAttribute("alt"));
    }
    reply({ links });
    return false;
  });

  // Figma's icons (video-01 / headphones, owner's duotone set): images/ui/.
  const VIDEO = "video";
  const HEADPHONES = "audio";
  function svgIcon(name) {
    const box = document.createElement("span");
    box.className = "ico";
    const img = document.createElement("img");
    img.src = chrome.runtime.getURL(`images/ui/${name}.svg`);
    img.alt = "";
    box.append(img);
    return box;
  }

  function formatBytes(n) {
    if (!n) return "";
    const u = ["B", "KB", "MB", "GB"];
    let v = n, i = 0;
    while (v >= 1024 && i < u.length - 1) { v /= 1024; i++; }
    return `${v.toFixed(v < 10 && i > 0 ? 1 : 0)} ${u[i]}`;
  }

  function note(text, err) {
    const d = document.createElement("div");
    d.className = err ? "note err" : "note";
    d.textContent = text;
    menu.replaceChildren(d);
  }

  function closeMenu() {
    menu.classList.remove("open");
    busy = false;
    hideSoon();
  }

  // ---- Instagram: the reel by its own code (v1.5, ticket 07). ig-page.js reads the page's data and
  // sends each post's code with its video and sound tracks.
  const igData = new Map();
  const IG_CODE = /\/(?:reels?|p|tv)\/([A-Za-z0-9_-]{5,})/;
  if (/(^|\.)instagram\.com$/i.test(location.hostname)) {
    window.addEventListener("message", (e) => {
      if (e.source !== window || !e.data || !e.data.__windmIg || !Array.isArray(e.data.items)) return;
      for (const it of e.data.items) {
        if (!it || typeof it.code !== "string" || !Array.isArray(it.tracks)) continue;
        igData.delete(it.code);
        igData.set(it.code, it);
      }
      while (igData.size > 150) igData.delete(igData.keys().next().value);
    });
    window.postMessage({ __windmIgAsk: true }, location.origin);
  }
  // The post a video belongs to: its feed post (<article>) link, else the page address (/reels/CODE/, /p/CODE/).
  function igCodeOf(video) {
    const post = video && video.closest("article");
    if (post) {
      for (const a of post.querySelectorAll("a[href]")) {
        const m = IG_CODE.exec(a.getAttribute("href") || "");
        if (m) return m[1];
      }
    }
    const m = IG_CODE.exec(location.pathname);
    return m ? m[1] : "";
  }

  // FEEDBACK #19 (owner): "author · caption", the caption's first line cut to ~80 characters. Without the page's data:
  // Instagram's page title ('<author> on Instagram: "<caption>"').
  function igName(item) {
    let author = item && item.author ? item.author : "";
    let caption = item && item.caption ? item.caption : "";
    if (!author && !caption) {
      const m = /^(.+?) on Instagram: ["\u201c]([\s\S]*?)["\u201d]?\s*(?:•.*)?$/i.exec(document.title || "");
      if (m) [author, caption] = [m[1], m[2]];
    }
    caption = caption.split("\n").map((l) => l.trim()).find(Boolean) || "";
    if (caption.length > 80) caption = caption.slice(0, 79).trimEnd() + "…";
    return [author, caption].filter(Boolean).join(" · ") || "Instagram video";
  }

  // The Instagram menu: a title, then one row per choice.
  function igMenu(url, titleText) {
    const title = document.createElement("div");
    title.className = "title";
    title.textContent = titleText;
    menu.replaceChildren(title);
    return (label, isAudio, streams, size) => {
      const item = document.createElement("button");
      item.className = "item";
      item.append(svgIcon(isAudio ? HEADPHONES : VIDEO));
      const q = document.createElement("span");
      q.className = "q";
      q.textContent = label;
      const sz = document.createElement("span");
      sz.className = "size";
      sz.textContent = formatBytes(size);
      item.append(q, sz);
      item.addEventListener("click", (ev) => {
        ev.stopPropagation();
        note("Sending to WinDM…");
        chrome.runtime.sendMessage({ type: "video_download", url, quality: isAudio ? "audio" : "best", title: titleText, site: "Instagram", label, size: size || null, streams }, (reply) => {
          if (chrome.runtime.lastError || !reply || reply.type !== "accepted") return note((reply && reply.message) || "WinDM isn't available", true);
          note("Opened in WinDM");
          setTimeout(closeMenu, 1500);
        });
      });
      menu.append(item);
      return item;
    };
  }
  function divider() {
    const line = document.createElement("div");
    line.className = "divider";
    menu.append(line);
  }

  // A reel's quality name like YouTube's (page-data.js `rung`): 720×1280 is "720p", not "1280p".
  function igRung(t) {
    if (!t.width) return t.height;
    const short = Math.min(t.width, t.height), long = Math.max(t.width, t.height);
    return [4320, 2160, 1440, 1080, 720, 480, 360, 240, 144].find((r) => short >= r * 0.95 || long >= (r * 16 / 9) * 0.95) || short;
  }

  // The page's data knows this reel: its best video track + sound track, no guessing.
  function showIgItem(item) {
    const url = `https://www.instagram.com/reel/${item.code}/`;
    const by = (a, b) => b.bandwidth - a.bandwidth || b.height - a.height;
    const videos = item.tracks.filter((t) => t.kind === "video").sort(by);
    const audios = item.tracks.filter((t) => t.kind === "audio").sort(by);
    const muxed = item.tracks.filter((t) => t.kind === "muxed").sort(by);
    const add = igMenu(url, igName(item));
    if (videos.length) {
      const v = videos[0];
      const a = audios[0];
      add(`${v.height ? `${igRung(v)}p · ` : ""}Video with sound · MP4`, false, a ? [v.url, a.url] : [v.url], v.size && (!a || a.size) ? v.size + (a ? a.size : 0) : 0);
    } else if (muxed.length) {
      add(`${muxed[0].height ? `${igRung(muxed[0])}p · ` : ""}Video with sound · MP4`, false, [muxed[0].url], 0);
    }
    if (audios.length) {
      divider();
      add("Sound only · M4A", true, [audios[0].url], audios[0].size);
    }
  }

  // Not in the page's data: WinDM can't be sure which reel is on screen, so small previews of the last
  // few to pick from, with what WinDM knows about each (owner).
  function pickReel(reels, add) {
    const head = document.createElement("div");
    head.className = "title";
    head.textContent = "Which reel? Pick it by its picture";
    menu.replaceChildren(head);
    for (const reel of reels.slice(0, 4)) {
      const both = reel.audio ? [reel.video.url, reel.audio.url] : [reel.video.url];
      const item = add(reel.playing ? "Playing now · MP4" : "Loaded earlier · MP4", false, both, (reel.video.size || 0) + (reel.audio ? reel.audio.size || 0 : 0));
      const thumb = document.createElement("video");
      thumb.src = reel.video.url + "#t=0.5";
      thumb.muted = true;
      thumb.preload = "metadata";
      thumb.playsInline = true;
      thumb.className = "thumb";
      item.replaceChild(thumb, item.firstChild); // the preview instead of the video icon
    }
  }

  // Instagram: first the reel's own code in the page data; otherwise the reel the browser is playing
  // (no login, see background.js).
  function openInstagram(url) {
    const code = igCodeOf(current);
    const known = code && igData.get(code);
    if (known && known.tracks.length) return showIgItem(known);
    chrome.runtime.sendMessage({ type: "ig_streams" }, (r) => {
      if (chrome.runtime.lastError || !r || !r.video) return note("Play the video for a moment, then click Download video again.");
      const add = igMenu(url, igName(null));
      if (!r.sure && r.reels && r.reels.length > 1) return pickReel(r.reels, add);
      const both = r.audio ? [r.video.url, r.audio.url] : [r.video.url];
      add("Video with sound · MP4", false, both, (r.video.size || 0) + (r.audio ? r.audio.size || 0 : 0));
      if (r.audio) {
        divider();
        add("Sound only · M4A", true, [r.audio.url], r.audio.size);
      }
    });
  }

  // Start looking up the qualities before the click (FEEDBACK #1); WinDM keeps them 30 minutes.
  function prefetch(url) {
    if (/(^|\.)instagram\.com$/i.test(location.hostname) || cache.has(url)) return;
    try {
      chrome.runtime.sendMessage({ type: "prefetch_formats", url }, () => void chrome.runtime.lastError);
    } catch {}
  }
  const watchPage = () => /^\/(watch|shorts\/)/.test(location.pathname) && /(^|\.)youtube\.com$/i.test(location.hostname) && prefetch(location.href);

  // Qualities with sizes, listed under the button (owner's choice: pick one
  // here and it downloads, nothing else opens).
  const cache = new Map();
  watchPage();
  document.addEventListener("yt-navigate-finish", watchPage);
  // The page a video belongs to. On feeds (X timeline and similar) many videos share one
  // page, so use the link of the post that holds the video (owner: "Unsupported URL: https://x.com/").
  function videoPageUrl(video) {
    const host = location.hostname.replace(/^www\./, "");
    if ((host === "x.com" || host === "twitter.com" || host === "mobile.x.com") && video) {
      const post = video.closest("article");
      const link = post && [...post.querySelectorAll('a[href*="/status/"]')].map((a) => a.href).find((h) => /\/status\/\d+/.test(h));
      if (link) return link.replace(/(\/status\/\d+).*/, "$1");
    }
    return location.href;
  }
  // ---- FEEDBACK #29: what YouTube / X already loaded (page-data.js reads it in the page), so the menu opens at
  // once like Instagram's. WinDM's lookup still runs; its answer fills the sizes the page didn't have.
  function pageKey(url) {
    try {
      const u = new URL(url);
      if (/(^|\.)youtube\.com$/i.test(u.hostname)) return u.searchParams.get("v") || (/^\/shorts\/([\w-]{6,})/.exec(u.pathname) || [])[1] || "";
      if (/(^|\.)(x|twitter)\.com$/i.test(u.hostname)) return (/\/status\/(\d+)/.exec(u.pathname) || [])[1] || "";
    } catch {
      /* not a link */
    }
    return "";
  }
  function pageData(url) {
    const key = pageKey(url);
    if (!key) return Promise.resolve(null);
    return new Promise((resolve) => {
      const done = (info) => {
        window.removeEventListener("message", on);
        clearTimeout(timer);
        resolve(info && Array.isArray(info.formats) && info.formats.length ? { type: "formats", ...info } : null);
      };
      // Version 2 names: only this add-on's page-data.js answers (not a copy an older add-on left in the tab).
      const on = (e) => e.source === window && e.data && e.data.__windmData2 && e.data.key === key && done(e.data.info);
      const timer = setTimeout(() => done(null), 300);
      window.addEventListener("message", on);
      window.postMessage({ __windmAsk2: key }, location.origin);
    });
  }
  // WinDM's answer fills what the page's data didn't have (sizes, X's real title).
  function merge(page, windm) {
    if (!page) return windm;
    if (!windm || windm.type !== "formats") return page;
    const byId = new Map(windm.formats.map((f) => [f.id, f]));
    const formats = page.formats.map((f) => (f.size || !byId.get(f.id) ? f : { ...f, size: byId.get(f.id).size }));
    return { ...page, title: page.site === "Youtube" ? page.title : windm.title || page.title, thumbnail: page.thumbnail || windm.thumbnail, formats };
  }

  let shown = null; // the qualities in the open menu, and their page
  // Sites whose page address WinDM (yt-dlp) knows; on every other site the button uses the stream the tab plays.
  const KNOWN_SITES = /(^|\.)(youtube\.com|youtube-nocookie\.com|youtu\.be|x\.com|twitter\.com|instagram\.com|vimeo\.com|tiktok\.com|dailymotion\.com|twitch\.tv|facebook\.com|reddit\.com|soundcloud\.com|bilibili\.com)$/i;
  const DRM_TEXT = "This video is protected (DRM), so it can't be saved.";
  function openMenu() {
    busy = true;
    menu.classList.add("open");
    const url = videoPageUrl(current);
    let sending = false;
    const show = (r) => {
      if (sending) return;
      if (!r || r.type !== "formats") return note((r && r.message) || "WinDM isn't available. Open WinDM and try again.", true);
      shown = { url, r };
      const title = document.createElement("div");
      title.className = "title";
      title.textContent = r.title;
      menu.replaceChildren(title);
      let audioStarted = false;
      for (const f of r.formats) {
        const isAudio = f.id.startsWith("audio");
        if (isAudio && !audioStarted) {
          // video choices first, a line, then the audio choices (owner)
          audioStarted = true;
          const line = document.createElement("div");
          line.className = "divider";
          menu.append(line);
        }
        const item = document.createElement("button");
        item.className = "item";
        item.append(svgIcon(isAudio ? HEADPHONES : VIDEO));
        const q = document.createElement("span");
        q.className = "q";
        q.textContent = f.id === "audio" ? "Best audio · MP3" : isAudio ? f.label : f.id === "best" ? "Best quality · MP4" : `${f.label} · MP4`;
        const size = document.createElement("span");
        size.className = "size";
        size.textContent = formatBytes(f.size);
        item.append(q, size);
        item.addEventListener("click", (ev) => {
          ev.stopPropagation();
          sending = true;
          const latest = shown && shown.url === url ? shown.r : r;
          const pickedSize = (latest.formats.find((x) => x.id === f.id) || f).size;
          note("Sending to WinDM…");
          // A caught stream goes as the stream's own link, asked for the way the page asked (Round F).
          const via = latest.via ? { url: latest.via.url, referer: latest.via.referer, ua: latest.via.ua } : { url };
          chrome.runtime.sendMessage({ type: "video_download", ...via, quality: f.id, title: latest.title, thumbnail: latest.thumbnail, site: latest.site, label: q.textContent, size: pickedSize || null }, (reply) => {
            if (chrome.runtime.lastError || !reply || reply.type !== "accepted") return note((reply && reply.message) || "WinDM isn't available", true);
            note("Opened in WinDM");
            setTimeout(closeMenu, 1500);
          });
        });
        menu.append(item);
      }
    };
    if (/(^|\.)instagram\.com$/i.test(location.hostname)) return openInstagram(url);
    const lookupPage = (nothingCaught) => lookupPageFor(url, show, nothingCaught);
    if (!KNOWN_SITES.test(location.hostname)) return openCaught(show, lookupPage);
    lookupPage(false);
  }

  // Round F (owner: "the grabber on every video", like IDM's panel). On a site WinDM doesn't know by name, the list
  // shows the qualities of the stream this tab is playing (the link you'd copy from Inspect), asked for the way the
  // page asked for it. Nothing caught yet: the page's address, as before. Protected (DRM) videos say so instead.
  function openCaught(show, lookupPage) {
    if (current && current.mediaKeys) return note(DRM_TEXT, true);
    note("Finding qualities…");
    chrome.runtime.sendMessage({ type: "page_streams" }, (res) => {
      const list = ((!chrome.runtime.lastError && res && res.media) || []).filter((m) => m.kind !== "Audio");
      if (list.length && list.every((m) => m.drm)) return note(DRM_TEXT, true);
      // A list of every quality first (HLS master, DASH), then streams WinDM couldn't read (players load the list of
      // qualities before the single-quality ones, so the earliest), then single-quality streams, then plain files.
      const rank = (m) => (!m.kind.includes("stream") ? 1 : m.master === true ? 4 : m.master === false ? 2 : 3);
      const pick = list.filter((m) => !m.drm).sort((a, b) => rank(b) - rank(a) || (a.at || 0) - (b.at || 0))[0];
      if (!pick) return lookupPage(true);
      if (cache.has(pick.url)) return show(cache.get(pick.url));
      const ask = { url: pick.url, referer: pick.referer || location.href, ua: pick.ua || navigator.userAgent };
      chrome.runtime.sendMessage({ type: "video_formats", ...ask }, (reply) => {
        let r = chrome.runtime.lastError ? { type: "error", message: "WinDM isn't available" } : reply;
        if (r && r.type === "formats") {
          const title = ((res && res.title) || document.title || "").trim();
          r = { ...r, title: title || r.title, site: location.hostname.replace(/^www\./, ""), via: ask };
          cache.set(pick.url, r);
        }
        if (menu.classList.contains("open")) show(r);
      });
    });
  }

  function lookupPageFor(url, show, nothingCaught) {
    if (cache.has(url)) return show(cache.get(url));
    note("Finding qualities…");
    let page = null;
    let windm = null;
    pageData(url).then((p) => {
      page = p;
      if (p && !windm) show(p); // at once; WinDM's sizes follow
    });
    chrome.runtime.sendMessage({ type: "video_formats", url }, (reply) => {
      windm = chrome.runtime.lastError ? { type: "error", message: "WinDM isn't available" } : reply;
      // A site WinDM doesn't know, and the page hasn't played anything yet (Round F).
      if (nothingCaught && windm && windm.type === "error" && /unsupported url/i.test(windm.message || "")) {
        windm = { type: "error", message: "Play the video for a moment, then press Download video again." };
      }
      const all = merge(page, windm);
      if (all && all.type === "formats" && (!page || windm.type === "formats")) cache.set(url, all);
      if (menu.classList.contains("open")) show(all);
    });
  }

  // Opens on the press, not the click (FEEDBACK #28: on X and YouTube the first click sometimes did nothing);
  // clicks that start inside the button never count as "outside".
  const inside = (e) => e.composedPath().includes(host);
  const toggle = () => (menu.classList.contains("open") ? closeMenu() : openMenu());
  button.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    toggle();
  });
  button.addEventListener("click", (e) => {
    e.preventDefault();
    e.stopPropagation();
    if (e.detail === 0) toggle(); // keyboard (Enter / Space) has no press
  });
  menu.addEventListener("click", (e) => e.stopPropagation());
  document.addEventListener("click", (e) => !inside(e) && menu.classList.contains("open") && closeMenu(), true);
  document.addEventListener("keydown", (e) => e.key === "Escape" && menu.classList.contains("open") && closeMenu());

  // The pop-up's "Videos on this page": this page's own video, from the page's data.
  chrome.runtime.onMessage.addListener((msg, _sender, reply) => {
    if (!msg || msg.type !== "page_video" || window !== window.top) return false;
    pageData(location.href).then((p) => reply(p ? { url: location.href, title: p.title, thumbnail: p.thumbnail, formats: p.formats } : null));
    return true;
  });

  // ---------------------------------------------------------------- GIFs & stickers
  // A small "Save GIF" / "Save sticker" button on GIFs and stickers (owner,
  // v1.3): Instagram, X, Reddit, any site. Saved by WinDM into
  // Downloads\GIFs & Stickers\<site>.

  function gifUrlOf(el) {
    if (!el) return null;
    if (el.tagName === "IMG") {
      const src = el.currentSrc || el.src || "";
      if (!/^https?:/i.test(src)) return null;
      const alt = el.getAttribute("alt") || "";
      if (/\.gif(\?|#|$)/i.test(src) || /(giphy\.com|tenor\.com|\/stickers?\/|sticker)/i.test(src) || /\b(gif|sticker)\b/i.test(alt)) return src;
      return null;
    }
    if (el.tagName === "VIDEO") {
      const src = el.currentSrc || el.src || (el.querySelector("source") || {}).src || "";
      if (!/^https?:/i.test(src)) return null;
      if (/(tweet_video|giphy|tenor|\.gif)/i.test(src)) return src;
      if (el.loop && el.muted && !el.controls && el.duration && el.duration < 20) return src;
    }
    return null;
  }

  function gifName(url, el) {
    try {
      const parts = new URL(url).pathname.split("/").filter(Boolean);
      let name = decodeURIComponent(parts.pop() || "gif");
      // generic names (giphy.gif, 200.gif, source.webp): use the folder before it
      if (/^(giphy|source|\d+|original|tinygif|mediumgif)(\.[a-z0-9]+)?$/i.test(name) && parts.length) name = `${parts.pop()}-${name}`;
      if (!/\.[a-z0-9]{2,5}$/i.test(name)) name += el.tagName === "VIDEO" ? ".mp4" : ".gif";
      return name.slice(0, 120);
    } catch {
      return null;
    }
  }

  const gifHost = document.createElement("div");
  gifHost.dataset.windm = "";
  gifHost.style.cssText = "all: initial; position: fixed; z-index: 2147483647; top: 0; left: 0; display: none;";
  const gifRoot = gifHost.attachShadow({ mode: "closed" });
  const gifStyle = document.createElement("style");
  gifStyle.textContent = style.textContent;
  const gifButton = document.createElement("button");
  gifButton.type = "button";
  gifButton.style.height = "28px";
  const gifIcon = document.createElement("img");
  gifIcon.src = chrome.runtime.getURL("images/icon32.png");
  gifIcon.alt = "";
  const gifLabel = document.createElement("span");
  gifButton.append(gifIcon, gifLabel);
  gifRoot.append(gifStyle, gifButton);
  let gifTarget = null;
  let gifHide = null;
  let gifBusy = false;

  function gifAt(x, y) {
    for (const el of document.elementsFromPoint(x, y)) {
      if (el === host || el === gifHost) return gifTarget;
      if (el.tagName !== "IMG" && el.tagName !== "VIDEO") continue;
      const r = el.getBoundingClientRect();
      if (r.width < 40 || r.height < 40) continue;
      if (gifUrlOf(el)) return el;
    }
    return null;
  }

  function showGif(el) {
    if (!document.documentElement.contains(gifHost)) document.documentElement.append(gifHost);
    const r = el.getBoundingClientRect();
    gifTarget = el;
    const src = gifUrlOf(el) || "";
    if (!gifBusy) gifLabel.textContent = /sticker/i.test(src + (el.getAttribute("alt") || "")) ? "Save sticker" : "Save GIF";
    gifHost.style.top = `${Math.max(4, r.top + 6)}px`;
    gifHost.style.left = `${Math.max(4, r.left + 6)}px`;
    gifHost.style.display = "block";
    clearTimeout(gifHide);
  }

  let gifPending = false;
  document.addEventListener(
    "mousemove",
    (e) => {
      if (gifPending || gifBusy || gone()) return;
      gifPending = true;
      requestAnimationFrame(() => {
        gifPending = false;
        const el = gifAt(e.clientX, e.clientY);
        if (el) showGif(el);
        else if (gifTarget && !gifHost.matches(":hover")) {
          clearTimeout(gifHide);
          gifHide = setTimeout(() => {
            gifHost.style.display = "none";
            gifTarget = null;
          }, 800);
        }
      });
    },
    { passive: true },
  );

  gifButton.addEventListener("click", (e) => {
    e.preventDefault();
    e.stopPropagation();
    if (!gifTarget || gifBusy) return;
    const url = gifUrlOf(gifTarget);
    if (!url) return;
    gifBusy = true;
    gifLabel.textContent = "Saving…";
    chrome.runtime.sendMessage({ type: "save_gif", url, page: location.href, name: gifName(url, gifTarget) }, (reply) => {
      const ok = !chrome.runtime.lastError && reply && reply.type === "accepted";
      gifLabel.textContent = ok ? "Saved to WinDM" : (reply && reply.message) || "WinDM isn't available";
      setTimeout(() => {
        gifBusy = false;
        gifHost.style.display = "none";
        gifTarget = null;
      }, 1800);
    });
  });

  // ---------------------------------------------------------------- SVG grabber
  // Collects every SVG on the page (owner, v1.3): inline <svg> (with <use>
  // sprite references filled in and currentColor set to the text color),
  // sprite <symbol>s, .svg images, <object>/<embed>, CSS backgrounds.
  // Original code; the idea follows SVG Gobbler / SVG Grabber.

  const SVG_NS = "http://www.w3.org/2000/svg";

  function decodeDataSvg(uri) {
    const comma = uri.indexOf(",");
    if (comma < 0) return null;
    const head = uri.slice(0, comma);
    const body = uri.slice(comma + 1);
    try {
      return /;base64/i.test(head) ? atob(body) : decodeURIComponent(body);
    } catch {
      return null;
    }
  }

  function nameOf(el, fallback) {
    const title = el.querySelector && el.querySelector("title");
    const cls = typeof el.className === "object" ? el.className.baseVal : el.className;
    const raw = el.getAttribute("aria-label") || el.id || el.getAttribute("data-icon") || (title && title.textContent) || cls || fallback;
    return String(raw || fallback).trim().split(/\s+/).slice(0, 3).join("-").replace(/[^\w.-]+/g, "-").slice(0, 60) || fallback;
  }

  function fileOf(url) {
    try {
      return decodeURIComponent(new URL(url, location.href).pathname.split("/").pop() || "").replace(/\.svg$/i, "");
    } catch {
      return "";
    }
  }

  function collectSvgs() {
    const items = [];
    const seen = new Set();
    const urls = new Map();
    const add = (name, svg, source) => {
      if (!svg || !/<svg[\s>]/i.test(svg)) return;
      const key = svg.replace(/\s+/g, " ").trim();
      if (seen.has(key) || key.length > 2_000_000) return;
      seen.add(key);
      items.push({ name, svg, source });
    };
    const addUrl = (url, name, source) => {
      if (!url) return;
      if (url.startsWith("data:image/svg+xml")) return add(name, decodeDataSvg(url), source);
      try {
        const abs = new URL(url, location.href).href;
        if (/^https?:/i.test(abs) && !urls.has(abs)) urls.set(abs, { url: abs, name: name || fileOf(abs) || "image", source });
      } catch {
        /* not a URL */
      }
    };
    const serializer = new XMLSerializer();

    let n = 0;
    for (const svg of document.querySelectorAll("svg")) {
      if (svg.parentElement && svg.parentElement.closest("svg")) continue; // part of a bigger SVG
      const onlyDefs = !Array.from(svg.children).some((c) => !["defs", "symbol", "title", "desc", "style"].includes(c.tagName.toLowerCase()));
      if (onlyDefs) continue; // a sprite sheet: its symbols are collected below
      const clone = svg.cloneNode(true);
      for (const use of clone.querySelectorAll("use")) {
        const ref = use.getAttribute("href") || use.getAttribute("xlink:href");
        if (!ref || !ref.startsWith("#")) continue;
        const target = document.getElementById(ref.slice(1));
        if (!target) continue;
        const g = document.createElementNS(SVG_NS, "g");
        for (const a of use.attributes) if (!/^(xlink:)?href$|^(x|y|width|height)$/.test(a.name)) g.setAttribute(a.name, a.value);
        if (target.tagName.toLowerCase() === "symbol") {
          for (const c of target.childNodes) g.append(c.cloneNode(true));
          const vb = target.getAttribute("viewBox");
          if (vb && !clone.getAttribute("viewBox")) clone.setAttribute("viewBox", vb);
        } else g.append(target.cloneNode(true));
        use.replaceWith(g);
      }
      clone.setAttribute("xmlns", SVG_NS);
      const r = svg.getBoundingClientRect();
      if (!clone.getAttribute("viewBox") && r.width && r.height) clone.setAttribute("viewBox", `0 0 ${Math.round(r.width)} ${Math.round(r.height)}`);
      if (!clone.getAttribute("width") && r.width) clone.setAttribute("width", String(Math.round(r.width)));
      if (!clone.getAttribute("height") && r.height) clone.setAttribute("height", String(Math.round(r.height)));
      const cs = getComputedStyle(svg);
      if (cs.color) clone.setAttribute("color", cs.color); // currentColor = the page's text color
      if (!clone.getAttribute("fill") && cs.fill && cs.fill !== "rgb(0, 0, 0)" && !/url\(/.test(cs.fill)) clone.setAttribute("fill", cs.fill);
      n++;
      add(nameOf(svg, `icon-${n}`), serializer.serializeToString(clone), "inline");
    }
    for (const sym of document.querySelectorAll("symbol[id]")) {
      const svg = document.createElementNS(SVG_NS, "svg");
      svg.setAttribute("xmlns", SVG_NS);
      const vb = sym.getAttribute("viewBox");
      if (vb) svg.setAttribute("viewBox", vb);
      for (const c of sym.childNodes) svg.append(c.cloneNode(true));
      add(sym.id, serializer.serializeToString(svg), "sprite");
    }
    for (const img of document.querySelectorAll("img")) {
      const src = img.currentSrc || img.src || "";
      if (/\.svg(\?|#|$)/i.test(src) || src.startsWith("data:image/svg+xml")) addUrl(src, img.getAttribute("alt") || fileOf(src), "image");
    }
    for (const el of document.querySelectorAll("object[data], embed[src], image")) {
      const src = el.getAttribute("data") || el.getAttribute("src") || el.getAttribute("href") || el.getAttribute("xlink:href") || "";
      if (/\.svg(\?|#|$)/i.test(src) || src.startsWith("data:image/svg+xml")) addUrl(src, fileOf(src), "embedded");
    }
    const all = document.querySelectorAll("*");
    for (let i = 0; i < Math.min(all.length, 6000); i++) {
      for (const pseudo of [null, "::before", "::after"]) {
        const cs = getComputedStyle(all[i], pseudo);
        for (const prop of [cs.backgroundImage, cs.maskImage || cs.webkitMaskImage]) {
          if (!prop || prop === "none") continue;
          for (const m of prop.matchAll(/url\(["']?([^"')]+)["']?\)/g)) {
            const u = m[1];
            if (/\.svg(\?|#|$)/i.test(u) || u.startsWith("data:image/svg+xml")) addUrl(u, fileOf(u) || nameOf(all[i], "background"), "css");
          }
        }
      }
    }
    return { items, urls: Array.from(urls.values()).slice(0, 400) };
  }

  chrome.runtime.onMessage.addListener((msg, _sender, reply) => {
    if (!msg || msg.type !== "collect_svgs" || window !== window.top) return false;
    try {
      reply(collectSvgs());
    } catch (e) {
      reply({ items: [], urls: [], error: String(e) });
    }
    return false;
  });
})();
