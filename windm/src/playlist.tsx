// "Download playlist" window (phase 4, Figma "YouTube playlist · pick videos", 175043-10780): the playlist's videos with
// tick boxes, Video / Audio only, the highest quality, a filter. The list shows at once; each video is then looked up
// one after another in the background so its size and quality fill in (owner, 2026-11-25). Files go into a folder
// named after the playlist and are numbered in playlist order (MUSIC_PLAN).
import { useEffect, useMemo, useState } from "react";
import { makeStyles, mergeClasses } from "@fluentui/react-components";
import { Spinner } from "./ui/Spinner";
import { Checkbox } from "./ui/Toggles";
import { api, formatBytes, formatDuration, isYouTube, PlaylistInfo, Queue, Quality, Settings, VideoInfo, pathSep } from "./api";
import { I } from "./icons";
import { NameIcon } from "./fileicon";
import { pickFolder } from "./pages";
import { Button } from "./ui/Button";
import { Field, Option, Select } from "./ui/Field";
import { Grow } from "./ui/Card";
import { Switcher } from "./ui/Switcher";
import { FormRow, WindowBody } from "./ui/Window";
import { applyPreSpeed, StartFooter } from "./startfooter";
import { useExistsMany } from "./exists";
import { c } from "./theme";

export interface PendingPlaylist {
  id: string;
  url: string;
  folder: string;
  musicFolder: string;
}

const QUALITIES = [
  ["best", "Best quality"],
  ["2160", "Up to 2160p"],
  ["1440", "Up to 1440p"],
  ["1080", "Up to 1080p"],
  ["720", "Up to 720p"],
  ["480", "Up to 480p"],
  ["360", "Up to 360p"],
] as const;

export const usePlaylistStyles = makeStyles({
  head: { display: "flex", alignItems: "center", gap: "12px", minWidth: 0 },
  headText: { display: "flex", flexDirection: "column", gap: "2px", flex: 1, minWidth: 0 },
  name: { fontSize: "14px", lineHeight: "20px", fontWeight: 600, color: c.text, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  line: { fontSize: "12px", lineHeight: "16px", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  thumb: { width: "112px", height: "63px", objectFit: "cover", borderRadius: "6px", flexShrink: 0 },
  section: { display: "flex", flexDirection: "column", gap: "8px" },
  toolbar: { display: "flex", alignItems: "center", gap: "8px" },
  box: { display: "flex", flexDirection: "column", padding: "4px", borderRadius: "8px", backgroundColor: c.infoPanel, maxHeight: "300px", overflowY: "auto" },
  row: { display: "flex", alignItems: "center", gap: "10px", padding: "5px 10px", borderRadius: "6px", borderTop: `1px solid ${c.divider}`, fontSize: "12px", lineHeight: "16px" },
  headRow: { padding: "6px 10px", borderTop: "none", color: c.text3 },
  check: { flexShrink: 0 },
  checkIndicator: { margin: 0 },
  num: { width: "20px", flexShrink: 0, color: c.text3 },
  title: { flex: 1, minWidth: 0, display: "flex", flexDirection: "column", overflow: "hidden", whiteSpace: "nowrap" },
  ell: { overflow: "hidden", textOverflow: "ellipsis" },
  sub: { fontSize: "11px", lineHeight: "15px", color: c.text3 },
  len: { color: c.text2, whiteSpace: "nowrap" },
  size: { width: "64px", flexShrink: 0, textAlign: "right", color: c.text2, whiteSpace: "nowrap" },
  summary: { fontSize: "12px", color: c.text2 },
  grow: { flex: 1, minWidth: 0 },
});

/** "1 h 12 min" / "48 min" for the header. */
export function totalLength(sec: number) {
  const m = Math.round(sec / 60);
  return m >= 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m} min`;
}

const height = (q: Quality) => Number(q.id) || 0;

/** The quality a video gets for "up to `max`": the highest it has at or below it. */
function videoQuality(info: VideoInfo, max: string): Quality | undefined {
  const limit = max === "best" ? Infinity : Number(max);
  return info.qualities.filter((q) => height(q) > 0 && height(q) <= limit).sort((a, b) => height(b) - height(a))[0];
}

export function PlaylistWindow({ pending, settings, queues, onDone }: { pending: PendingPlaylist; settings: Settings; queues?: Queue[]; onDone: () => void }) {
  const s = usePlaylistStyles();
  const [list, setList] = useState<PlaylistInfo | null>(null);
  const [error, setError] = useState("");
  const [tab, setTab] = useState<"video" | "audio">("video");
  const [max, setMax] = useState("1080");
  const [filter, setFilter] = useState("");
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [details, setDetails] = useState<Record<string, VideoInfo | null>>({});
  const [directory, setDirectory] = useState<string | null>(null); // null = the playlist's own folder
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    api
      .analyzePlaylist(pending.url)
      .then((p) => {
        setList(p);
        setPicked(new Set(p.entries.flatMap((e, i) => (e.unavailable ? [] : [i]))));
      })
      .catch((e) => setError(String(e)));
  }, [pending.url]);

  // Sizes and qualities, one video after another (owner: "fill in sizes in the background").
  useEffect(() => {
    if (!list) return;
    let alive = true;
    (async () => {
      for (const e of list.entries) {
        if (!alive) return;
        if (e.unavailable) continue;
        const info = await api.analyzeVideo(e.url).catch(() => null);
        if (alive) setDetails((d) => ({ ...d, [e.url]: info }));
      }
    })();
    return () => {
      alive = false;
    };
  }, [list]);

  const clean = (list?.title ?? "Playlist").replace(/[<>:"/\\|?*]/g, " ").trim().slice(0, 120) || "Playlist";
  // Settings › Playlist folder: the playlist gets a folder of its own (on by default).
  const base = tab === "audio" ? pending.musicFolder : pending.folder;
  const folder = directory ?? (settings.playlistFolder === false ? base : `${base}${pathSep(base)}${clean}`);
  const entries = list?.entries ?? [];
  const shown = entries.map((e, i) => ({ e, i })).filter(({ e }) => !filter || e.title.toLowerCase().includes(filter.toLowerCase()));
  const pickable = shown.filter(({ e }) => !e.unavailable);
  const allOn = pickable.length > 0 && pickable.every(({ i }) => picked.has(i));
  const someOn = pickable.some(({ i }) => picked.has(i));
  const maxLabel = max === "best" ? "the best quality" : `the best quality up to ${max}p`;

  // Settings › Music format (MP3 by default). Made before `rowInfo`: `total` below calls it while drawing, and on Audio
  // only a line made later is not there yet (the window went blank, fix 23).
  const musicFormat = (settings.musicFormat ?? "mp3").toUpperCase();
  const rowInfo = (url: string) => {
    const info = details[url];
    if (info === undefined) return { sub: "", size: undefined as number | undefined, approx: false };
    if (info === null) return { sub: "", size: undefined, approx: false };
    if (tab === "audio") {
      const a = info.audios[0];
      return { sub: musicFormat, size: a?.size ?? undefined, approx: !!a?.approx };
    }
    const q = videoQuality(info, max);
    if (!q) return { sub: "", size: undefined, approx: false };
    const missing = max !== "best" && height(q) < Number(max) ? ` (no ${max}p)` : "";
    return { sub: `${q.label}${missing}`, size: q.size ?? undefined, approx: !!q.approx };
  };
  const total = useMemo(() => [...picked].reduce((sum, i) => sum + (entries[i] ? rowInfo(entries[i].url).size ?? 0 : 0), 0), [picked, details, tab, max, list]);
  const looking = entries.some((e) => !e.unavailable && details[e.url] === undefined);

  // NEXT_CHANGES 22: the same remembered tick as the Download video window; one .txt per video (owner, 2026-12-28).
  const [transcript, setTranscript] = useState(!!settings.videoTranscript);
  const offerTranscript = isYouTube(pending.url);
  const wantTranscript = offerTranscript && transcript;

  const exists = useExistsMany(settings);
  const start = async (later: boolean, queue?: string) => {
    if (!list) return;
    setBusy(true);
    try {
      const order = [...picked].sort((a, b) => a - b);
      const quality = tab === "audio" ? "audio" : max;
      // Names already in the folder: one question for all (owner, 2026-11-28 late). The window read every video
      // already, so each name is quick to work out.
      const targets = await Promise.all(order.map((i) => api.videoTarget(list.entries[i].url, quality, folder, { number: i + 1 }).catch(() => null)));
      const choice = await exists.decide(targets.flatMap((t) => (t?.existing ? [t.existing] : [])), order.length);
      if (choice === null) return setBusy(false);
      const added: string[] = [];
      for (const [k, i] of order.entries()) {
        const e = list.entries[i];
        const target = targets[k];
        if (target?.existing && choice === "skip") continue;
        const named = target?.existing ? { name: choice === "overwrite" ? target.base : target.renamed, overwrite: choice === "overwrite" } : {};
        const t = await api.addMedia({
          kind: "video",
          url: e.url,
          quality,
          title: e.title,
          source: list.site ?? undefined,
          directory: folder,
          start: !later,
          queue: later ? queue : undefined,
          extras: { number: i + 1, ...named, transcript: wantTranscript || undefined },
        });
        added.push(t.id);
      }
      await applyPreSpeed(pending.id, added);
      onDone();
    } catch {
      setBusy(false);
    }
  };

  const length = entries.reduce((sum, e) => sum + (e.duration ?? 0), 0);
  // File already exists for the whole playlist, in place of the window's content while it asks.
  if (exists.view) return exists.view;
  return (
    <WindowBody role="dialog" aria-label="Download playlist">
      <div className={s.head}>
        {list?.thumbnail ? <img className={s.thumb} src={list.thumbnail} alt="" /> : <NameIcon name="a.mp4" category="video" size={32} />}
        <div className={s.headText}>
          <span className={s.name} title={list?.title}>
            {list?.title ?? (error ? "Couldn't read this playlist" : "Reading the playlist…")}
          </span>
          <span className={s.line} style={{ color: c.text2 }}>
            {list ? ["Playlist", `${entries.length} videos`, length ? totalLength(length) : null].filter(Boolean).join(" · ") : error || pending.url}
          </span>
          {list?.site && (
            <span className={s.line} style={{ color: c.text3 }}>
              from {list.site}
            </span>
          )}
        </div>
      </div>
      <div className={s.section}>
        <div className={s.toolbar}>
          <Switcher
            label="Video or audio"
            items={[
              { value: "video", label: "Video" },
              { value: "audio", label: "Audio only" },
            ]}
            value={tab}
            onChange={setTab}
          />
          <Grow />
          {tab === "video" && (
            <Select style={{ width: 150, minWidth: 150 }} value={QUALITIES.find(([v]) => v === max)?.[1]} selectedOptions={[max]} onOptionSelect={(_, d) => d.optionValue && setMax(d.optionValue)}>
              {QUALITIES.map(([v, label]) => (
                <Option key={v} value={v}>
                  {label}
                </Option>
              ))}
            </Select>
          )}
          <Field search style={{ width: 150 }} placeholder="Search" aria-label="Search the list" value={filter} onChange={(_, d) => setFilter(d.value)} />
        </div>
        <div className={s.box}>
          <div className={mergeClasses(s.row, s.headRow)}>
            <Checkbox
              className={s.check}
              indicator={{ className: s.checkIndicator }}
              checked={allOn ? true : someOn ? "mixed" : false}
              disabled={!pickable.length}
              aria-label="Select all"
              onChange={() =>
                setPicked((p) => {
                  const n = new Set(p);
                  for (const { i } of pickable) allOn ? n.delete(i) : n.add(i);
                  return n;
                })
              }
            />
            <span className={s.grow}>Select all</span>
            <span>Length</span>
            <span className={s.size} style={{ color: c.text3 }}>
              Size
            </span>
          </div>
          {!list && !error && <Spinner size="extra-tiny" label="Reading the playlist…" labelPosition="after" style={{ justifyContent: "flex-start", padding: "6px 10px" }} />}
          {shown.map(({ e, i }) => {
            const r = e.unavailable ? null : rowInfo(e.url);
            return (
              <div key={i} className={s.row}>
                <Checkbox
                  className={s.check}
                  indicator={{ className: s.checkIndicator }}
                  checked={picked.has(i)}
                  disabled={e.unavailable}
                  aria-label={e.title}
                  onChange={(_, d) =>
                    setPicked((p) => {
                      const n = new Set(p);
                      d.checked ? n.add(i) : n.delete(i);
                      return n;
                    })
                  }
                />
                <span className={s.num}>{i + 1}</span>
                <span className={s.title}>
                  <span className={s.ell} style={{ color: e.unavailable ? c.text2 : c.text }} title={e.title}>
                    {e.unavailable ? e.title.replace(/^\[|\]$/g, "") : e.title}
                  </span>
                  <span className={mergeClasses(s.sub, s.ell)}>{e.unavailable ? "Can't be downloaded" : [e.uploader, r?.sub].filter(Boolean).join(" · ")}</span>
                </span>
                <span className={s.len}>{e.unavailable ? "—" : formatDuration(e.duration)}</span>
                <span className={s.size}>{e.unavailable ? "—" : r?.size ? formatBytes(r.size) : ""}</span>
              </div>
            );
          })}
          {/* A search that leaves nothing says so (fix 3.15: the list was just empty). */}
          {entries.length > 0 && shown.length === 0 && (
            <div className={s.row} style={{ color: c.text2 }}>
              Nothing matches “{filter}”.
            </div>
          )}
        </div>
        <span className={s.summary}>
          {[`${picked.size} of ${entries.length} picked`, total ? `about ${formatBytes(total)}${looking ? " so far" : ""}` : null, tab === "audio" ? `each as ${musicFormat} (best sound).` : `each video in ${maxLabel}.`]
            .filter(Boolean)
            .join(" · ")}
        </span>
      </div>
      <div className={s.section}>
        <FormRow label="Save to">
          <Field className={s.grow} value={folder} onChange={(_, d) => setDirectory(d.value)} />
          <Button
            icon={<I.Folder size={14} />}
            onClick={async () => {
              const d = await pickFolder(folder || settings.downloadDir);
              if (d) setDirectory(d);
            }}
          >
            Browse
          </Button>
        </FormRow>
        {offerTranscript && (
          <Checkbox
            label="Also download the transcript"
            checked={transcript}
            onChange={(_, d) => {
              setTranscript(!!d.checked);
              api.setSettings({ ...settings, videoTranscript: !!d.checked }).catch(() => {});
            }}
          />
        )}
      </div>
      <StartFooter
        id={pending.id}
        url={pending.url}
        queues={queues}
        busy={busy}
        ready={!!picked.size}
        startLabel={`Download ${picked.size} ${tab === "audio" ? (picked.size === 1 ? "song" : "songs") : picked.size === 1 ? "video" : "videos"}`}
        onCancel={() => applyPreSpeed(pending.id, []).then(onDone)}
        onLater={(q) => start(true, q)}
        onStart={() => start(false)}
      />
    </WindowBody>
  );
}
