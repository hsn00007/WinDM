// WinDM on Instagram (v1.5, ticket 07): find the reel on screen by its own code.
// Runs in the page (MAIN world) on instagram.com only. It reads the page's own data (the JSON the page
// already received, no extra requests, no cookies) and tells the WinDM content script which video and
// sound tracks belong to which post code. Field names as in yt-dlp's Instagram extractor
// (https://github.com/yt-dlp/yt-dlp/blob/master/yt_dlp/extractor/instagram.py): media items have
// `pk`/`id`, `video_versions`, `video_dash_manifest`, `image_versions2`; older nodes have `shortcode`,
// `video_url`, `dash_info.video_dash_manifest`. The post code is the pk written in base 64 (`_pk_to_id`).
(() => {
  if (window.__windmIg) return;
  window.__windmIg = true;
  const CHARS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
  const MEDIA_HOST = /(^|\.)(cdninstagram\.com|fbcdn\.net)$/i;

  function pkToCode(pk) {
    try {
      let n = BigInt(String(pk).split("_")[0]);
      if (n <= 0n) return "";
      let out = "";
      while (n > 0n) {
        out = CHARS[Number(n % 64n)] + out;
        n /= 64n;
      }
      return out;
    } catch {
      return "";
    }
  }
  const mediaUrl = (u) => {
    try {
      const x = new URL(u);
      return x.protocol === "https:" && MEDIA_HOST.test(x.hostname) ? x.toString() : "";
    } catch {
      return "";
    }
  };

  function dashTracks(xml) {
    const out = [];
    try {
      const doc = new DOMParser().parseFromString(xml, "application/xml");
      for (const rep of doc.getElementsByTagName("Representation")) {
        const set = rep.parentElement;
        const mime = rep.getAttribute("mimeType") || (set && set.getAttribute("mimeType")) || "";
        const base = rep.getElementsByTagName("BaseURL")[0];
        const url = base ? mediaUrl(base.textContent.trim()) : "";
        if (!url) continue;
        out.push({
          url,
          kind: /audio/i.test(mime) ? "audio" : "video",
          bandwidth: Number(rep.getAttribute("bandwidth")) || 0,
          height: Number(rep.getAttribute("height")) || 0,
          width: Number(rep.getAttribute("width")) || 0,
          size: Number(rep.getAttribute("FBContentLength")) || 0,
        });
      }
    } catch {
      /* not a manifest */
    }
    return out;
  }

  function fromItem(o) {
    const code = (typeof o.code === "string" && o.code) || (typeof o.shortcode === "string" && o.shortcode) || pkToCode(typeof o.id === "string" ? o.id : typeof o.pk === "string" ? o.pk : "");
    if (!code) return null;
    const manifest = o.video_dash_manifest || (o.dash_info && o.dash_info.video_dash_manifest);
    const tracks = typeof manifest === "string" ? dashTracks(manifest) : [];
    // video_versions / video_url are single files with picture and sound together
    const muxed = [];
    if (Array.isArray(o.video_versions)) for (const v of o.video_versions) if (v && mediaUrl(v.url)) muxed.push({ url: mediaUrl(v.url), kind: "muxed", height: Number(v.height) || 0, width: Number(v.width) || 0, bandwidth: 0, size: 0 });
    if (typeof o.video_url === "string" && mediaUrl(o.video_url)) muxed.push({ url: mediaUrl(o.video_url), kind: "muxed", height: 0, bandwidth: 0, size: 0 });
    if (!tracks.length && !muxed.length) return null;
    const cands = o.image_versions2 && Array.isArray(o.image_versions2.candidates) ? o.image_versions2.candidates : [];
    const thumb = (cands.length && mediaUrl(cands[cands.length - 1].url)) || mediaUrl(o.display_url || "") || "";
    // FEEDBACK #19: the reel's author and caption name it (owner: "author · caption").
    const user = o.user || o.owner || {};
    const author = typeof user.username === "string" ? user.username : "";
    const edges = o.edge_media_to_caption && Array.isArray(o.edge_media_to_caption.edges) ? o.edge_media_to_caption.edges : [];
    const caption = (o.caption && typeof o.caption.text === "string" && o.caption.text) || (edges[0] && edges[0].node && edges[0].node.text) || "";
    return { code, tracks: tracks.concat(muxed), thumb, author, caption };
  }

  function walk(o, found, depth) {
    if (!o || typeof o !== "object" || depth > 40 || found.length > 200) return;
    if (Array.isArray(o)) {
      for (const x of o) walk(x, found, depth + 1);
      return;
    }
    if (o.video_dash_manifest || o.video_versions || o.video_url || o.dash_info) {
      const item = fromItem(o);
      if (item) found.push(item);
    }
    for (const k in o) {
      const v = o[k];
      if (v && typeof v === "object") walk(v, found, depth + 1);
    }
  }

  function scanText(text) {
    if (typeof text !== "string" || text.length < 50 || !/video_dash_manifest|video_versions|video_url/.test(text)) return;
    const found = [];
    const parse = (t) => {
      try {
        walk(JSON.parse(t), found, 0);
        return true;
      } catch {
        return false;
      }
    };
    const body = text.replace(/^for \(;;\);/, "");
    if (!parse(body)) for (const line of body.split("\n")) if (line.trim()) parse(line);
    if (!found.length) return;
    for (const item of found) {
      store.delete(item.code);
      store.set(item.code, item);
    }
    while (store.size > 150) store.delete(store.keys().next().value);
    window.postMessage({ __windmIg: true, items: found }, location.origin);
  }
  // Everything seen so far, for the WinDM content script when it starts later than this script.
  const store = new Map();
  window.addEventListener("message", (e) => {
    if (e.source === window && e.data && e.data.__windmIgAsk) window.postMessage({ __windmIg: true, items: [...store.values()] }, location.origin);
  });
  const interesting = (u) => /\/(graphql|api\/v1|api\/graphql)/.test(String(u || ""));

  const origFetch = window.fetch;
  window.fetch = function (...args) {
    const p = origFetch.apply(this, args);
    try {
      const u = args[0] && typeof args[0] === "object" ? args[0].url : args[0];
      if (interesting(u))
        p.then((r) => r.clone().text().then(scanText)).catch(() => {});
    } catch {
      /* never get in the page's way */
    }
    return p;
  };
  const origOpen = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (method, url, ...rest) {
    try {
      if (interesting(url))
        this.addEventListener("load", () => {
          try {
            if (this.responseType === "" || this.responseType === "text") scanText(this.responseText);
          } catch {
            /* ignore */
          }
        });
    } catch {
      /* never get in the page's way */
    }
    return origOpen.call(this, method, url, ...rest);
  };
  // The data that came with the page itself.
  const scanScripts = () => {
    for (const s of document.querySelectorAll('script[type="application/json"]')) scanText(s.textContent);
  };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", scanScripts);
  else scanScripts();
})();
