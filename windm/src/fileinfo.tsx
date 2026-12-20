// "Download file" and "Download video" windows (v2, Figma "WinDM v2.2 – Download flow" → Download file window, and
// "§3 Download video · quality picker"). Since v1.7 the download starts in the background as soon as the window opens
// (FEEDBACK #2, owner 2026-11-25): hidden from WinDM's lists until Start download / Download later; Cancel deletes it.
// Videos start early only when their quality was already picked on the page.
import { useEffect, useRef, useState } from "react";
import { makeStyles } from "@fluentui/react-components";
import { Spinner } from "./ui/Spinner";
import { Radio, RadioGroup } from "./ui/Toggles";
import { emit, listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, AppState, formatBytes, hostOf, mp3Size, typeFolder, isPlaylist, isSpotify, isUrl, linkKind, LinkInfo, normalizeUrl, Queue, Quality, Settings, statusLabel, Task, VideoInfo } from "./api";
import { I } from "./icons";
import { NameIcon } from "./fileicon";
import { pickFolder } from "./pages";
import { Button } from "./ui/Button";
import { Field } from "./ui/Field";
import { Switcher } from "./ui/Switcher";
import { FormRow, Note, RowError, WindowBody } from "./ui/Window";
import { applyPreSpeed, StartFooter } from "./startfooter";
import { useExistsCheck } from "./exists";
import { c } from "./theme";

export interface PendingDownload {
  id: string;
  url: string;
  fileName: string | null;
  /** What the browser already knows (owner §21). */
  size?: number | null;
  mime?: string | null;
  /** The download already running in the background, and its folder (FEEDBACK #2). */
  taskId?: string;
  folder?: string;
}

/** A quality picked in the list under a video on a web page (extension). */
export interface PendingVideo {
  id: string;
  url: string;
  quality: string;
  title: string | null;
  thumbnail: string | null;
  site: string | null;
  label: string | null;
  size: number | null;
  /** Instagram: the video and sound tracks the browser played. */
  streams?: string[];
  taskId?: string;
  folder?: string;
  /** The rows the page's menu showed: listed at once while WinDM's own lookup still runs (owner, 2026-12-20). */
  formats?: { id: string; label: string; size: number | null }[];
}

const typeLabels: Record<string, string> = { video: "Video", music: "Music", documents: "Document", compressed: "Compressed", programs: "Program", images: "Image", other: "File" };

const useStyles = makeStyles({
  head: { display: "flex", alignItems: "center", gap: "12px", minWidth: 0 },
  headText: { display: "flex", flexDirection: "column", gap: "2px", flex: 1, minWidth: 0 },
  name: { fontSize: "14px", lineHeight: "20px", fontWeight: 600, color: c.text, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  line: { fontSize: "12px", lineHeight: "16px", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  thumb: { width: "112px", height: "63px", objectFit: "cover", borderRadius: "6px", flexShrink: 0 },
  hint: { fontSize: "13px", lineHeight: "18px", color: c.text3, whiteSpace: "nowrap" },
  grow: { flex: 1, minWidth: 0 },
  // quality picker
  quality: { display: "flex", flexDirection: "column", gap: "8px", alignItems: "flex-start" },
  list: { alignSelf: "stretch", display: "flex", flexDirection: "column", gap: "2px", padding: "4px", borderRadius: "8px", backgroundColor: c.infoPanel },
  row: { display: "flex", alignSelf: "stretch", width: "100%", boxSizing: "border-box", alignItems: "center", gap: "10px", padding: "6px 10px", borderRadius: "6px", ":hover": { backgroundColor: c.hover } },
  rowOn: { backgroundColor: c.hover },
  radioIndicator: { margin: 0 },
  radioLabel: { flex: 1, display: "flex", alignItems: "center", gap: "10px", padding: 0, fontSize: "12px", color: c.text2, cursor: "pointer" },
  // At least 56 px so "1080p", "720p" line up; wider names ("Best audio") grow on one line (owner, 2026-11-28 late).
  qName: { minWidth: "56px", flexShrink: 0, whiteSpace: "nowrap", color: c.text },
});

function SaveTo({ directory, setDirectory, placeholder }: { directory: string; setDirectory: (d: string) => void; placeholder: string }) {
  const s = useStyles();
  return (
    <FormRow label="Save to">
      <Field className={s.grow} value={directory} placeholder={placeholder} onChange={(_, d) => setDirectory(d.value)} />
      <Button
        icon={<I.Folder size={14} />}
        onClick={async () => {
          const d = await pickFolder(directory || placeholder);
          if (d) setDirectory(d);
        }}
      >
        Browse
      </Button>
    </FormRow>
  );
}

export function FileInfoDialog({ pending, settings, onDone, queues }: { pending: PendingDownload; settings: Settings; onDone: (started: Task | null) => void; queues?: Queue[] }) {
  const s = useStyles();
  const [info, setInfo] = useState<LinkInfo | null>(null);
  const [fileName, setFileName] = useState(pending.fileName ?? "");
  const [nameEdited, setNameEdited] = useState(false);
  const [directory, setDirectory] = useState(pending.folder ?? "");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let alive = true;
    api
      .analyzeUrl(pending.url, pending.id, pending.fileName ?? undefined)
      .then((i) => {
        if (!alive) return;
        // The browser's own name and size win over what the link alone says (owner §20).
        setInfo({ ...i, size: pending.size ?? i.size });
        setFileName((n) => n || i.fileName);
      })
      .catch(() => alive && setInfo({ url: pending.url, fileName: pending.fileName ?? "", size: pending.size ?? null, resumable: false, category: "other" }));
    return () => {
      alive = false;
    };
  }, [pending.id]);

  const exists = useExistsCheck(settings);
  const finish = async (mode: "start" | "later" | "cancel", queue?: string) => {
    setBusy(true);
    try {
      // File already exists (pop-ups plan part 4): asked here when you press Start download / Download later.
      const choice = mode === "cancel" ? "rename" : await exists.check({ url: pending.url, fileName: fileName.trim() || pending.fileName || undefined, directory: directory || pending.folder || undefined, except: pending.taskId ?? undefined });
      if (choice === null) return setBusy(false); // Cancel: back to the window
      if (choice === "skip") mode = "cancel";
      if (mode === "cancel") {
        await applyPreSpeed(pending.id, []);
        if (pending.taskId) await api.answerPrestarted(pending.taskId, "cancel");
        await api.confirmDownload(pending.id, null, false);
        return onDone(null);
      }
      const start = mode === "start";
      const name = nameEdited ? fileName.trim() || undefined : undefined;
      const dir = directory && directory !== pending.folder ? directory : undefined;
      // Overwrite: the early start (already saving under a free name) is thrown away; a new one takes the old name.
      if (choice === "overwrite" && pending.taskId) await api.answerPrestarted(pending.taskId, "cancel");
      const task =
        pending.taskId && choice !== "overwrite"
          ? await api.answerPrestarted(pending.taskId, mode, { fileName: name, directory: dir, queue: start ? undefined : queue })
          : await api.addTask({ url: pending.url, fileName: fileName.trim() || undefined, directory: directory || pending.folder || undefined, start, queue: start ? undefined : queue, confirmId: pending.id, overwrite: choice === "overwrite" });
      await applyPreSpeed(pending.id, [task.id]);
      await api.confirmDownload(pending.id, task.id, start);
      onDone(start ? task : null);
    } catch {
      setBusy(false);
    }
  };

  const name = fileName || info?.fileName || "";
  const category = info?.category ?? "other";
  const host = hostOf(pending.url);
  if (exists.view) return exists.view;
  return (
    <WindowBody role="dialog" aria-label="Download file">
      <div className={s.head}>
        <NameIcon name={name} category={category} size={32} />
        <div className={s.headText} style={{ gap: 0 }}>
          <span className={s.name} title={name}>
            {name || "…"}
          </span>
          <span className={s.line} style={{ color: c.text3 }} title={pending.url}>
            {!info ? (
              <Spinner size="extra-tiny" label="Reading the file size…" labelPosition="after" style={{ justifyContent: "flex-start" }} />
            ) : (
              [typeLabels[category] ?? "File", info.size ? formatBytes(info.size) : "size unknown", info.resumable ? "can resume" : null, host ? `from ${host}` : null].filter(Boolean).join(" · ")
            )}
          </span>
        </div>
      </div>
      <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
        <FormRow label="File name">
          <Field
            className={s.grow}
            value={fileName}
            onChange={(_, d) => {
              setFileName(d.value);
              setNameEdited(true);
            }}
          />
        </FormRow>
        <SaveTo directory={directory} setDirectory={setDirectory} placeholder={typeFolder(settings.downloadDir, category)} />
      </div>
      <StartFooter id={pending.id} url={pending.url} queues={queues} busy={busy} onCancel={() => finish("cancel")} onLater={(q) => finish("later", q)} onStart={() => finish("start")} />
    </WindowBody>
  );
}

const size = (q: { size: number | null; approx?: boolean }) => (q.size ? `${q.approx ? "about " : ""}${formatBytes(q.size)}` : "");

/** Download video: the picked video with its quality picker (Video / Audio only), then the download window opens. */
export function VideoConfirmDialog({ pending, settings, onDone, queues, tools, tasks, onSettled }: { pending: PendingVideo; settings: Settings; onDone: (started: Task | null) => void; queues?: Queue[]; tools?: AppState["tools"]; tasks?: Task[]; onSettled?: () => void }) {
  const s = useStyles();
  const [directory, setDirectory] = useState(pending.folder ?? "");
  const [busy, setBusy] = useState(false);
  const streams = !!pending.streams?.length; // Instagram: the browser's own tracks, no choice
  // The page's menu rows (sent with the pick) show at once; WinDM's own lookup replaces them when it's in (owner,
  // 2026-12-20: "Finding qualities…" waited for yt-dlp although the menu already had the qualities).
  const [info, setInfo] = useState<VideoInfo | null>(() => {
    const rows = streams ? [] : pending.formats ?? [];
    if (!rows.some((f) => f.id !== "best" && !f.id.startsWith("audio"))) return null;
    const q = (f: { id: string; label: string; size: number | null }): Quality => ({ id: f.id, label: f.label, size: f.size });
    return { title: pending.title ?? "", thumbnail: pending.thumbnail, duration: null, uploader: null, site: pending.site, qualities: rows.filter((f) => !f.id.startsWith("audio")).map(q), audios: rows.filter((f) => f.id.startsWith("audio")).map(q), subtitles: [] };
  });
  // Why the video couldn't be read, shown in the window instead of an empty quality list (owner, 2026-12-01). A link
  // with no video at all (an Instagram photo post) can't be started.
  const [lookupErr, setLookupErr] = useState("");
  const noVideo = /no video formats found|there is no video in this post/i.test(lookupErr);
  const [tab, setTab] = useState<"video" | "audio">(pending.quality.startsWith("audio") ? "audio" : "video");
  const [chosen, setChosen] = useState(pending.quality);

  // The qualities are known (or the lookup failed): the window can show at its final size (owner, 2026-12-03: it
  // opened sized for "Finding qualities…", then shrank, leaving empty space at the bottom for a moment).
  useEffect(() => {
    if (streams || info) onSettled?.();
  }, [streams, info]);
  useEffect(() => {
    if (streams) return;
    let alive = true;
    // Looked up already when the page's quality list opened (kept 30 minutes), so this is quick.
    api
      .analyzeVideo(pending.url)
      .then((v) => alive && setInfo(v))
      // Lookup failed: the quality picked on the page is the only row (Start still works).
      .catch((e) => {
        if (!alive) return;
        setLookupErr(String(e));
        // The page's rows stay when the lookup failed (the error shows with them).
        if (pending.formats?.some((f) => f.id !== "best" && !f.id.startsWith("audio"))) return;
        setInfo({ title: "", thumbnail: null, duration: null, uploader: null, site: null, qualities: pending.quality.startsWith("audio") ? [] : [{ id: pending.quality, label: pending.label ?? pending.quality, size: pending.size }], audios: pending.quality.startsWith("audio") ? [{ id: pending.quality, label: pending.label ?? "Best audio", size: pending.size }] : [], subtitles: [] });
      });
    return () => {
      alive = false;
    };
  }, [pending.url]);

  const videos = (info?.qualities ?? []).filter((q) => q.id !== "best" && q.id !== "audio");
  // Audio from this window is saved in Settings › Music format (MP3 by default). An MP3's size comes from the length,
  // not the source stream (Edge test 2026-11-29); M4A / Opus keep about the stream's size.
  const musicFormat = (settings.musicFormat ?? "mp3").toUpperCase();
  const audios: Quality[] = (info?.audios ?? []).map((a) => ({ ...a, size: musicFormat === "MP3" ? mp3Size(info?.duration) ?? a.size : a.size }));
  const rows: Quality[] = tab === "video" ? videos : audios;
  // "best" picked on the page = the top row.
  const pickedRow = chosen === "best" ? videos[0]?.id ?? "best" : chosen;
  const current = rows.find((q) => q.id === pickedRow) ?? [...videos, ...audios].find((q) => q.id === pickedRow);
  const unchanged = (q: string) => q === pending.quality || (pending.quality === "best" && q === videos[0]?.id);

  const exists = useExistsCheck(settings);
  const start = async (later = false, queue?: string) => {
    setBusy(true);
    try {
      let task: Task;
      const newFolder = directory && directory !== pending.folder ? directory : undefined;
      // File already exists for videos too (owner, 2026-11-28): WinDM's name for it, asked before it's added.
      // The folder it will really use: another quality (Audio only → Music) is sorted again by WinDM, so the window's
      // first folder (Video) is only right for the quality it opened with (owner, 2026-11-29: no question the 2nd time).
      const where = newFolder ?? (unchanged(chosen) ? pending.folder : undefined);
      // The early start (same quality and folder) writes this very name: it isn't "already there".
      const early = pending.taskId && unchanged(chosen) && !newFolder ? pending.taskId : undefined;
      const target = streams ? null : await api.videoTarget(pending.url, chosen, where ?? undefined, undefined, early).catch(() => null);
      const choice = await exists.decide(target?.existing);
      if (choice === null) return setBusy(false);
      if (choice === "skip") return cancel();
      const named = target ? { name: choice === "overwrite" ? target.base : target.existing ? target.renamed : target.base, overwrite: choice === "overwrite" } : {};
      if (pending.taskId && unchanged(chosen) && !newFolder && choice !== "overwrite") {
        task = await api.answerPrestarted(pending.taskId, later ? "later" : "start", { queue: later ? queue : undefined });
      } else {
        // Another quality or folder: the early start is thrown away and the new one starts now.
        if (pending.taskId) await api.answerPrestarted(pending.taskId, "cancel");
        task = await api.addMedia({
          kind: "video",
          url: pending.url,
          quality: chosen,
          title: title ?? undefined,
          thumbnail: thumbnail ?? undefined,
          source: site ?? undefined,
          directory: newFolder,
          start: !later,
          queue: later ? queue : undefined,
          extras: streams ? { streams: pending.streams, size: pending.size ?? undefined } : named,
        });
      }
      await applyPreSpeed(pending.id, [task.id]);
      onDone(later ? null : task);
    } catch {
      setBusy(false);
    }
  };
  const cancel = async () => {
    setBusy(true);
    await applyPreSpeed(pending.id, []);
    if (pending.taskId) await api.answerPrestarted(pending.taskId, "cancel").catch(() => {});
    onDone(null);
  };

  // A link pasted in WinDM comes without them: the lookup fills them in (FEEDBACK #32).
  const title = pending.title ?? (info?.title || null);
  const thumbnail = pending.thumbnail ?? info?.thumbnail ?? null;
  const site = pending.site ?? info?.site ?? null;
  const audio = chosen.startsWith("audio");
  if (exists.view) return exists.view;
  const headLine = noVideo ? "No video" : current ? [current.label, current.note?.split(" · ")[0], size(current)].filter(Boolean).join(" · ") : [pending.label ?? (audio ? `Audio only · ${musicFormat}` : "Best quality · MP4"), pending.size ? formatBytes(pending.size) : null].filter(Boolean).join(" · ");
  return (
    <WindowBody role="dialog" aria-label="Download video">
      <div className={s.head}>
        {thumbnail ? <img className={s.thumb} src={thumbnail} alt="" /> : <NameIcon name={audio ? "a.mp3" : "a.mp4"} category={audio ? "music" : "video"} size={32} />}
        <div className={s.headText}>
          <span className={s.name} title={title ?? pending.url}>
            {title ?? (info ? pending.url : "Reading the video…")}
          </span>
          <span className={s.line} style={{ color: c.text2 }}>
            {headLine}
          </span>
          {site && (
            <span className={s.line} style={{ color: c.text3 }}>
              from {site}
            </span>
          )}
        </div>
      </div>
      <ToolsNote tools={tools} />
      {!pending.taskId && tasks?.some((t) => t.url === pending.url) && (
        <Note tone="warning">This video is already in your list. Downloading it again saves a second copy.</Note>
      )}
      {lookupErr && (
        <RowError>{noVideo ? "This post has no video, so there's nothing to download. WinDM saves videos, not photos." : lookupErr}</RowError>
      )}
      {!streams && !noVideo && !(lookupErr && rows.length === 0) && (
        <div className={s.quality}>
          <Switcher
            label="Video or audio"
            items={[
              { value: "video", label: "Video" },
              { value: "audio", label: "Audio only" },
            ]}
            value={tab}
            onChange={(t) => {
              setTab(t);
              const first = (t === "video" ? videos : info?.audios ?? [])[0];
              if (first) setChosen(first.id);
            }}
          />
          <RadioGroup className={s.list} value={pickedRow} onChange={(_, d) => setChosen(d.value)} aria-label="Quality">
            {!info ? (
              <Spinner size="extra-tiny" label="Finding qualities…" labelPosition="after" style={{ justifyContent: "flex-start", padding: "6px 10px" }} />
            ) : (
              rows.map((q) => {
                const [first, ...rest] = q.label.split(" · ");
                return (
                  <Radio
                    key={q.id}
                    value={q.id}
                    className={`${s.row} ${q.id === pickedRow ? s.rowOn : ""}`}
                    indicator={{ className: s.radioIndicator }}
                    label={{
                      className: s.radioLabel,
                      children: (
                        <>
                          <span className={s.qName} style={{ fontWeight: q.id === pickedRow ? 600 : 400 }}>
                            {first}
                          </span>
                          <span className={s.grow}>{q.note ?? rest.join(" · ")}</span>
                          <span>{size(q)}</span>
                        </>
                      ),
                    }}
                  />
                );
              })
            )}
          </RadioGroup>
        </div>
      )}
      <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
        <SaveTo directory={directory} setDirectory={setDirectory} placeholder={typeFolder(settings.downloadDir, tab === "audio" ? "music" : "video")} />
      </div>
      <StartFooter id={pending.id} url={pending.url} queues={queues} busy={busy} ready={!noVideo} onCancel={cancel} onLater={(q) => start(true, q)} onStart={() => start()} />
    </WindowBody>
  );
}

/** What the Add download window gets: the link pasted in WinDM ("" for + Add). */
export interface PendingAdd {
  id: string;
  url: string;
}

/** A video link opens its own window (Download video / playlist / audio); this one closes (owner, 2026-11-28). */
function openVideoWindow(url: string) {
  return isSpotify(url) ? api.openSpotifyWindow(url) : isPlaylist(url) ? api.openPlaylistWindow(url) : api.openVideoWindow(url);
}

/** Add download (Figma pop-ups frame 25:12339 / 100:20809): a file link pasted in WinDM or + Add, in the same small
 *  window as a browser download (owner, 2026-11-28, pop-ups plan part 1). The heading appears once the link is read. */
export function AddWindow({ pending, settings, queues, tasks, onDone }: { pending: PendingAdd; settings: Settings; queues?: Queue[]; tasks: Task[]; onDone: (started: Task | null) => void }) {
  const s = useStyles();
  const [url, setUrl] = useState(normalizeUrl(pending.url));
  const [info, setInfo] = useState<LinkInfo | null>(null);
  const [fileName, setFileName] = useState("");
  const [directory, setDirectory] = useState("");
  const [checking, setChecking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const analyze = async (raw = url) => {
    const u = normalizeUrl(raw).trim();
    if (u !== raw) setUrl(u);
    if (!u) return;
    // A video page typed here: its own window opens instead (owner's pick, 2026-11-28).
    if (linkKind(u) === "video") {
      await openVideoWindow(u).catch(() => {});
      return getCurrentWindow().destroy();
    }
    if (linkKind(u) !== "file") return;
    setChecking(true);
    setError("");
    try {
      const i = await api.analyzeUrl(u);
      // wrapped links and arXiv codes come back as the real link
      if (i.url && i.url !== u) setUrl(i.url);
      setInfo(i);
      setFileName(i.fileName);
    } catch (e) {
      setInfo(null);
      const msg = String(e);
      // A Drive file that needs the browser's Google sign-in: open it there; its Download comes back through the
      // extension with the browser's cookies (owner, FEEDBACK #33).
      if (msg.startsWith("needs-browser:")) {
        api.openInBrowser(u).catch(() => {});
        setError("This file needs your Google sign-in, so it opened in your browser. Click Download there and WinDM takes over.");
      } else setError(msg);
    } finally {
      setChecking(false);
    }
  };
  useEffect(() => {
    if (pending.url) analyze(pending.url);
  }, [pending.id]);
  // A pasted or typed link is read by itself a moment after the last key (owner, 2026-11-29: the name stayed empty
  // until Enter, and the first Start download only read the link). Enter and leaving the field still read at once.
  const readSoon = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(readSoon.current), []);

  // Connections and Checksum are not asked here (owner, V2_UI_CHANGES §11): the Settings default is used.
  const exists = useExistsCheck(settings);
  const submit = async (start: boolean, queue?: string) => {
    setBusy(true);
    try {
      // File already exists (pop-ups plan part 4): asked here when you press Start download / Download later.
      const choice = await exists.check({ url: normalizeUrl(url), fileName: fileName.trim() || undefined, directory: directory || undefined });
      if (choice === null) return setBusy(false);
      if (choice === "skip") {
        await applyPreSpeed(pending.id, []);
        return onDone(null);
      }
      const task = await api.addTask({ url: normalizeUrl(url), fileName: fileName.trim() || undefined, directory: directory || undefined, connections: settings.connections, start, queue: start ? undefined : queue, overwrite: choice === "overwrite" });
      await applyPreSpeed(pending.id, [task.id]);
      // No download window: the main window says it was added (the toast the old in-window dialog showed).
      if (start && !settings.showDownloadWindow) emit("windm-added", task.fileName).catch(() => {});
      onDone(start ? task : null);
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };
  const dup = tasks.find((t) => t.url === normalizeUrl(url));
  const category = info?.category ?? "other";
  const shown = fileName || info?.fileName || "";
  if (exists.view) return exists.view;
  return (
    <WindowBody role="dialog" aria-label="Add download">
      {/* The header keeps its place while the link is read (owner, 2026-11-28: the window grew and shrank when the
          details arrived): the loading ring and "Reading the link…" first, then the file in the same space. */}
      {info ? (
        <div className={s.head}>
          <NameIcon name={shown} category={category} size={32} />
          <div className={s.headText}>
            <span className={s.name} title={shown}>
              {shown}
            </span>
            <span className={s.line} style={{ color: c.text2 }}>
              {[typeLabels[category] ?? "File", info.size ? formatBytes(info.size) : "size unknown", info.resumable ? "can be paused and resumed" : "can't be resumed if paused"].join(" · ")}
            </span>
          </div>
        </div>
      ) : (
        checking && (
          <div className={s.head}>
            <Spinner size="small" style={{ width: 32, height: 32 }} />
            <div className={s.headText}>
              <span className={s.name}>Reading the link…</span>
              <span className={s.line} style={{ color: c.text2 }}>
                {hostOf(url) ?? url}
              </span>
            </div>
          </div>
        )
      )}
      <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
        <FormRow label="Address">
          <Field
            className={s.grow}
            value={url}
            placeholder="https://"
            autoFocus
            onChange={(_, d) => {
              setUrl(d.value);
              setInfo(null);
              window.clearTimeout(readSoon.current);
              if (isUrl(d.value)) readSoon.current = window.setTimeout(() => analyze(d.value), 400);
            }}
            onBlur={() => {
              window.clearTimeout(readSoon.current);
              if (!info) analyze();
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                window.clearTimeout(readSoon.current);
                analyze();
              }
            }}
          />
        </FormRow>
        {error && <RowError>{error}</RowError>}
        {dup && (
          // Duplicate check (PRD 6.2): the same link is already in the list.
          <Note tone="warning" action={dup.status === "completed" ? <Button onClick={() => api.open(dup.id, false)}>Open file</Button> : undefined}>
            Already in your list: {dup.fileName} ({statusLabel[dup.status].toLowerCase()}). Starting it again saves a second copy.
          </Note>
        )}
        <FormRow label="File name">
          <Field className={s.grow} value={fileName} onChange={(_, d) => setFileName(d.value)} />
        </FormRow>
        <SaveTo directory={directory} setDirectory={setDirectory} placeholder={typeFolder(settings.downloadDir, category)} />
      </div>
      <StartFooter
        id={pending.id}
        url={url}
        queues={queues}
        busy={busy}
        ready={!!url.trim()}
        onCancel={() => applyPreSpeed(pending.id, []).then(() => onDone(null))}
        onLater={(q) => submit(false, q)}
        onStart={() => submit(true)}
      />
    </WindowBody>
  );
}

/** The tool being fetched right now ("tools-progress" from the engine, whichever window started it): its progress,
 * "done" once every tool is in, or null (none being fetched, or the fetch failed). */
function useToolsProgress() {
  const [p, setP] = useState<{ name: string; done: number; total: number | null } | "done" | null>(null);
  useEffect(() => {
    const un = listen<[string, number, number | null]>("tools-progress", (e) => {
      const [name, done, total] = e.payload;
      setP(name === "" ? "done" : name === "failed" ? null : { name, done, total });
    });
    return () => void un.then((f) => f());
  }, []);
  return p;
}

const TOOL_NAMES: Record<string, string> = { "yt-dlp": "yt-dlp", ffmpeg: "FFmpeg", deno: "Deno" };

/** yt-dlp / FFmpeg not there yet (Figma 100:20856): say so and offer to get them now. */
function ToolsNote({ tools }: { tools?: AppState["tools"] }) {
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const progress = useToolsProgress();
  if (!tools || (tools.ytDlp && tools.ffmpeg) || progress === "done") return null;
  const getting =
    progress &&
    `Getting ${TOOL_NAMES[progress.name] ?? progress.name} (first time only): ${formatBytes(progress.done)}${progress.total ? ` of ${formatBytes(progress.total)}` : ""}`;
  return (
    <Note
      tone="info"
      action={
        <Button
          disabled={busy}
          icon={busy ? <Spinner size="extra-tiny" /> : <I.Download size={16} />}
          onClick={async () => {
            setBusy(true);
            try {
              await api.installTools(false);
              location.reload();
            } catch (e) {
              setErr(String(e));
              setBusy(false);
            }
          }}
        >
          {busy ? "Getting tools…" : "Get them now"}
        </Button>
      }
    >
      {err || getting || "The first time you download a video, WinDM gets yt-dlp (about 23 MB) and FFmpeg (about 200 MB) from their official GitHub pages."}
    </Note>
  );
}
