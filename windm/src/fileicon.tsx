// File icons: the icon Windows shows for the file type (e.g. VLC for .mp4
// when VLC is the default player), read by the backend command `file_icon`
// (SHGetFileInfoW). Windows' answer is remembered between starts (localStorage), so rows show it at once instead of a
// stand-in (owner, 2026-11-28). When Windows has none: a Hugeicons icon per category (owner's pick, 2026-11-28; was
// Fluent Color). https://hugeicons.com (free, MIT)
import { useEffect, useState } from "react";
import { api, Task } from "./api";
import { I } from "./icons";

export const kindIcon: Record<string, JSX.Element> = {
  video: <I.KindVideo />,
  music: <I.KindMusic />,
  documents: <I.KindDocument />,
  compressed: <I.KindArchive />,
  programs: <I.KindProgram />,
  images: <I.KindImage />,
  social: <I.KindSocial />,
  torrent: <I.KindTorrent />,
  other: <I.KindOther />,
};

const STORE = "windm-file-icon:";
function stored(query: string | null): string | null {
  if (!query || !query.startsWith("file")) return null;
  try {
    return localStorage.getItem(STORE + query);
  } catch {
    return null;
  }
}
function store(query: string, src: string) {
  if (!query.startsWith("file")) return; // file types only, not every program's own icon
  try {
    localStorage.setItem(STORE + query, src);
  } catch {
    /* only a convenience */
  }
}

// One request per file type (or per program for .exe/.lnk/.ico, which have their own icon).
const cache = new Map<string, Promise<string | null>>();

function iconQuery(t: Task): string | null {
  if (t.kind === "social" || t.kind === "torrent") return null;
  let ext = /\.([a-z0-9]{1,5})$/i.exec(t.fileName)?.[1]?.toLowerCase() ?? "";
  // A video's name has no extension until yt-dlp finishes; WinDM always saves
  // videos as .mp4 and "Audio only" as .mp3, so show that file type's icon from the start.
  // NEXT_CHANGES 22: the add-on's "Download transcript" row saves only a .txt.
  if (t.kind === "video" && t.quality === "transcript") ext = "txt";
  else if (t.kind === "video" && !["mp4", "mp3"].includes(ext)) ext = t.quality?.startsWith("audio") ? (t.format && t.format !== "mp3" && t.format !== "original" ? t.format : t.format === "original" ? "m4a" : "mp3") : t.format && t.format !== "mp4" ? t.format : "mp4";
  if (["exe", "lnk", "ico"].includes(ext) && t.status === "completed") return t.path;
  return ext ? `file.${ext}` : "file";
}

export function FileIcon({ task, size = 20 }: { task: Task; size?: number }) {
  const query = iconQuery(task);
  const [src, setSrc] = useState<string | null>(() => stored(query));
  useEffect(() => {
    if (!query) return setSrc(null);
    const known = stored(query);
    if (known) setSrc(known);
    let alive = true;
    let timer = 0;
    // Right after start-up Windows' shell sometimes has no icon yet; rows already showing kept the plain icon while
    // the info panel (asked later) got the right one (v1.8 test #65). So a failed lookup is asked again, 3 times.
    const ask = (tries: number) => {
      let p = cache.get(query);
      if (!p) {
        const q = query;
        p = api.fileIcon(q).catch(() => null);
        // A failed lookup isn't kept: the next row (or the next visit) asks again (FEEDBACK #44).
        p.then((v) => v === null && cache.get(q) === p && cache.delete(q));
        cache.set(q, p);
      }
      p.then((v) => {
        if (!alive) return;
        if (v) {
          setSrc(v);
          store(query, v);
        }
        else if (tries > 0) timer = window.setTimeout(() => ask(tries - 1), 1500);
      });
    };
    ask(3);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [query]);
  if (src) return <img src={src} width={size} height={size} alt="" style={{ flexShrink: 0, objectFit: "contain" }} />;
  return <span style={{ fontSize: size, display: "flex", flexShrink: 0, color: "var(--v2-text2)" }}>{kindIcon[task.category] ?? kindIcon.other}</span>;
}

/** The Windows icon for a file name that isn't a download yet (page grabber). */
export function NameIcon({ name, category, size = 20 }: { name: string; category: string; size?: number }) {
  return <FileIcon task={{ kind: "file", fileName: name, category, status: "queued", quality: null, path: "" } as unknown as Task} size={size} />;
}
