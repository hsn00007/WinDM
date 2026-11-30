// WinDM: a video's qualities from what YouTube / X already loaded (FEEDBACK #29, owner 2026-11-26: "fast like
// Instagram"). Runs in the page (MAIN world) on youtube.com and x.com only, reads the page's own data (no extra
// requests, no cookies) and answers the WinDM content script's question "what do you know about video KEY?".
// The menu shows these qualities at once; WinDM's own lookup still runs and fills in what's missing.
// Field names: YouTube's player response (`videoDetails`, `streamingData.adaptiveFormats` with `height`, `fps`,
// `mimeType`, `contentLength`, `bitrate`, `audioTrack`, `isDrc`), as read by yt-dlp's YouTube extractor
// (https://github.com/yt-dlp/yt-dlp/blob/master/yt_dlp/extractor/youtube/_video.py); X's tweet data
// (`rest_id`, `legacy.extended_entities.media[].video_info.variants`, sizes in the file address "/720x1280/"), as read
// by yt-dlp's Twitter extractor (https://github.com/yt-dlp/yt-dlp/blob/master/yt_dlp/extractor/twitter.py).
(() => {
  // Asked and answered under names of this version ("2", add-on 1.9.11): a copy left in a tab by an older add-on
  // still answers the old names, with the old quality names (Edge add-on test 2026-11-29).
  if (window.__windmPageData2) return;
  window.__windmPageData2 = true;
  const isYouTube = /(^|\.)youtube\.com$/i.test(location.hostname);
  const store = new Map(); // key (YouTube video id / X post id) → info
  const keep = (key, info) => {
    if (!key || !info || !info.formats.length) return;
    store.delete(key);
    store.set(key, info);
    while (store.size > 100) store.delete(store.keys().next().value);
  };
  const qualityLabel = (h) => (h === 2160 ? "2160p (4K)" : h === 1440 ? "1440p (2K)" : `${h}p`);
  // The name YouTube gives a w×h picture (same as WinDM's media.rs `quality_rung`; owner, 2026-11-29: a vertical
  // Short's 1080×1920 is "1080p", not "1920p"): the biggest step it fills by its short side or, at 16:9, its long side.
  const rung = (w, h) => {
    if (!w) return h;
    const short = Math.min(w, h), long = Math.max(w, h);
    return [4320, 2160, 1440, 1080, 720, 480, 360, 240, 144].find((r) => short >= r * 0.95 || long >= (r * 16 / 9) * 0.95) || short;
  };
  // Rows keyed by height (the download picks `height<=id`), named and sorted by that name; one row per name.
  const namedRows = (sizes) => {
    const rows = [...sizes].map(([h, w]) => ({ h, r: rung(w, h) })).sort((a, b) => b.r - a.r || b.h - a.h);
    return rows.filter((x, i) => i === 0 || rows[i - 1].r !== x.r);
  };

  // ---- YouTube: the same picks WinDM makes (media.rs `pick_streams`): for each height the MP4 video at or under
  // it (MP4 first, then height, frame rate, size) plus the best M4A sound.
  function fromPlayer(pr) {
    const id = pr && pr.videoDetails && pr.videoDetails.videoId;
    const all = (pr && pr.streamingData && pr.streamingData.adaptiveFormats) || [];
    if (!id || !all.length) return null;
    const size = (f) => Number(f.contentLength) || 0;
    const mainTrack = (f) => !f.isDrc && (!f.audioTrack || f.audioTrack.audioIsDefault !== false);
    const videos = all.filter((f) => /^video\//.test(f.mimeType || "") && f.height);
    const audios = all.filter((f) => /^audio\//.test(f.mimeType || "") && mainTrack(f));
    const m4a = audios.filter((f) => /^audio\/mp4/.test(f.mimeType)).sort((a, b) => (b.bitrate || 0) - (a.bitrate || 0))[0];
    const bestAudio = Math.max(0, ...audios.map(size));
    const isMp4 = (f) => /^video\/mp4/.test(f.mimeType);
    const pick = (h) =>
      videos
        .filter((f) => f.height <= h)
        .sort((a, b) => isMp4(b) - isMp4(a) || b.height - a.height || (b.fps || 0) - (a.fps || 0) || size(b) - size(a))[0];
    const widths = new Map(); // height → widest picture at that height
    for (const f of videos) if (f.height >= 144) widths.set(f.height, Math.max(widths.get(f.height) || 0, Number(f.width) || 0));
    const total = (v) => (v && size(v) && (!m4a || size(m4a)) ? size(v) + (m4a ? size(m4a) : 0) : null);
    const formats = namedRows(widths).map(({ h, r }) => ({ id: String(h), label: qualityLabel(r), size: total(pick(h)) }));
    if (!formats.length) return null;
    formats.unshift({ id: "best", label: "Best available", size: formats[0].size });
    // The menu says MP3: about its size from the length (~245 kbit/s, WinDM's media.rs `mp3_size`).
    const seconds = Number(pr.videoDetails.lengthSeconds) || 0;
    formats.push({ id: "audio", label: "Best audio", size: seconds ? Math.round((seconds * 245000) / 8) : bestAudio || null });
    const thumbs = (pr.videoDetails.thumbnail && pr.videoDetails.thumbnail.thumbnails) || [];
    return { key: id, info: { title: pr.videoDetails.title || "", thumbnail: thumbs.length ? thumbs[thumbs.length - 1].url : null, site: "Youtube", formats } };
  }
  function addPlayer(pr) {
    const got = fromPlayer(pr);
    if (got) keep(got.key, got.info);
  }
  function youtubeNow(key) {
    for (const sel of ["#movie_player", "#shorts-player"]) {
      const p = document.querySelector(sel);
      try {
        if (p && typeof p.getPlayerResponse === "function") addPlayer(p.getPlayerResponse());
      } catch {
        /* the player isn't ready */
      }
    }
    if (!store.has(key) && window.ytInitialPlayerResponse) addPlayer(window.ytInitialPlayerResponse);
    return store.get(key) || null;
  }

  // ---- X: each post with a video lists its MP4 files ("variants"); the picture size is in the file address.
  function fromTweet(t) {
    const id = t.rest_id || (t.legacy && t.legacy.id_str);
    const legacy = t.legacy || t;
    const media = (legacy.extended_entities && legacy.extended_entities.media) || [];
    const video = media.find((m) => m.video_info && Array.isArray(m.video_info.variants));
    if (!id || !video) return null;
    const widths = new Map(); // height → width, from the file address "/720x1280/"
    for (const v of video.video_info.variants) {
      const m = v.content_type === "video/mp4" && /\/(\d+)x(\d+)\//.exec(v.url || "");
      if (m) widths.set(Number(m[2]), Math.max(widths.get(Number(m[2])) || 0, Number(m[1])));
    }
    const formats = namedRows(widths).map(({ h, r }) => ({ id: String(h), label: qualityLabel(r), size: null }));
    if (!formats.length) return null;
    formats.unshift({ id: "best", label: "Best available", size: null });
    formats.push({ id: "audio", label: "Best audio", size: null });
    const user = (t.core && t.core.user_results && t.core.user_results.result) || {};
    const name = (user.core && user.core.name) || (user.legacy && user.legacy.name) || "";
    const text = String(legacy.full_text || "").replace(/https:\/\/t\.co\/\S+/g, "").trim().split("\n")[0].slice(0, 80);
    return { key: id, info: { title: [name, text].filter(Boolean).join(" - ") || "X video", thumbnail: video.media_url_https || null, site: "Twitter", formats } };
  }
  function walk(o, depth) {
    if (!o || typeof o !== "object" || depth > 60) return;
    if (Array.isArray(o)) {
      for (const x of o) walk(x, depth + 1);
      return;
    }
    if (o.legacy && o.legacy.extended_entities) {
      const got = fromTweet(o);
      if (got) keep(got.key, got.info);
    }
    for (const k in o) if (o[k] && typeof o[k] === "object") walk(o[k], depth + 1);
  }

  // ---- What the page receives later (YouTube's next video / Shorts, X's timeline).
  const watched = isYouTube ? /\/youtubei\/v1\/(player|reel\/reel_item_watch)/ : /\/i\/api\/graphql\/|\/i\/api\/2\//;
  function scan(text) {
    if (typeof text !== "string" || text.length < 50) return;
    let data;
    try {
      data = JSON.parse(text);
    } catch {
      return;
    }
    if (isYouTube) {
      addPlayer(data);
      if (data && data.playerResponse) addPlayer(data.playerResponse);
    } else walk(data, 0);
  }
  const origFetch = window.fetch;
  window.fetch = function (...args) {
    const p = origFetch.apply(this, args);
    try {
      const u = args[0] && typeof args[0] === "object" ? args[0].url : args[0];
      if (watched.test(String(u || ""))) p.then((r) => r.clone().text().then(scan)).catch(() => {});
    } catch {
      /* never get in the page's way */
    }
    return p;
  };
  const origOpen = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (method, url, ...rest) {
    try {
      if (watched.test(String(url || "")))
        this.addEventListener("load", () => {
          try {
            if (this.responseType === "" || this.responseType === "text") scan(this.responseText);
            else if (this.responseType === "json") isYouTube ? addPlayer(this.response) : walk(this.response, 0);
          } catch {
            /* ignore */
          }
        });
    } catch {
      /* never get in the page's way */
    }
    return origOpen.call(this, method, url, ...rest);
  };

  window.addEventListener("message", (e) => {
    if (e.source !== window || !e.data || typeof e.data.__windmAsk2 !== "string") return;
    const key = e.data.__windmAsk2;
    const info = isYouTube ? youtubeNow(key) : store.get(key) || null;
    window.postMessage({ __windmData2: true, key, info }, location.origin);
  });
})();
