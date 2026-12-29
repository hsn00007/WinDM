// Spotify windows (phase 4, Figma "Spotify track · audio only" 175043-10489 and "Spotify playlist · pick songs"
// 175043-10614): Spotify's audio is locked, so WinDM finds each song on YouTube Music (same length) and downloads that
// audio as MP3 / M4A / Opus, then writes Spotify's title, artist, album, track number and cover into the file.
// A playlist or album lists its songs (at most 100: Spotify shows WinDM no more without a login), matched three at a
// time in the background (ticked songs first); songs without a match are unticked and skipped.
import { useEffect, useMemo, useRef, useState } from "react";
import { makeStyles, mergeClasses } from "@fluentui/react-components";
import { Spinner } from "./ui/Spinner";
import { Checkbox } from "./ui/Toggles";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, formatBytes, formatDuration, mp3Size, normalizeUrl, Queue, Settings, Song, SongMatch, SpotifyInfo, Task, pathSep } from "./api";
import { I } from "./icons";
import { NameIcon } from "./fileicon";
import { pickFolder } from "./pages";
import { totalLength, usePlaylistStyles } from "./playlist";
import { Button } from "./ui/Button";
import { Field } from "./ui/Field";
import { Grow } from "./ui/Card";
import { Switcher } from "./ui/Switcher";
import { FormRow, WindowBody } from "./ui/Window";
import { applyPreSpeed, StartFooter } from "./startfooter";
import { useExistsCheck, useExistsMany } from "./exists";
import { c } from "./theme";

export interface PendingSpotify {
  id: string;
  url: string;
  folder: string;
}

type Format = "mp3" | "m4a" | "opus";
const FORMATS: { value: Format; label: string }[] = [
  { value: "mp3", label: "MP3" },
  { value: "m4a", label: "M4A" },
  { value: "opus", label: "Opus" },
];

const useStyles = makeStyles({
  match: { display: "flex", flexDirection: "column", gap: "6px", padding: "10px 12px", borderRadius: "8px", backgroundColor: c.infoPanel, fontSize: "12px" },
  matchRow: { display: "flex", alignItems: "center", gap: "8px", minWidth: 0 },
  matchLabel: { width: "84px", flexShrink: 0, color: c.text3 },
  matchValue: { flex: 1, minWidth: 0, color: c.text },
});

const clean = (s: string) => s.replace(/[<>:"/\\|?*]/g, " ").trim().slice(0, 120);

/** `onDone(task)`: the one song that was started now (its download window opens, like every other download:
 * FEEDBACK #98); nothing for a list, "Download later" or Cancel. */
export function SpotifyWindow({ pending, settings, queues, onDone }: { pending: PendingSpotify; settings: Settings; queues?: Queue[]; onDone: (started?: Task | null) => void }) {
  const s = usePlaylistStyles();
  const m = useStyles();
  const [info, setInfo] = useState<SpotifyInfo | null>(null);
  const [error, setError] = useState("");
  const [format, setFormat] = useState<Format>(settings.musicFormat ?? "mp3"); // Settings › Music format (owner: MP3 by default)
  const [filter, setFilter] = useState("");
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [matches, setMatches] = useState<Record<string, SongMatch | null>>({});
  const [directory, setDirectory] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [changing, setChanging] = useState(false);
  const [otherLink, setOtherLink] = useState("");
  const [otherError, setOtherError] = useState("");

  useEffect(() => {
    api
      .spotifyRead(pending.url)
      .then((i) => {
        setInfo(i);
        setPicked(new Set(i.songs.map((_, n) => n)));
        if (i.kind !== "track") getCurrentWindow().setTitle("Download playlist · WinDM").catch(() => {});
      })
      .catch((e) => setError(String(e)));
  }, [pending.url]);

  // Find each song on YouTube Music (lookups are kept and reused by the download). Three at a time, ticked songs
  // first (Edge add-on test 2026-11-29: 2 ticked songs of 50 waited ~15 min for all 50, one after another).
  const pickedNow = useRef(picked);
  pickedNow.current = picked;
  useEffect(() => {
    if (!info) return;
    let alive = true;
    const left = info.songs.map((_, n) => n);
    const next = () => {
      const i = left.findIndex((n) => pickedNow.current.has(n));
      return left.splice(i >= 0 ? i : 0, 1)[0];
    };
    const worker = async () => {
      while (alive && left.length) {
        const song = info.songs[next()];
        const found = await api.spotifyFind(song.artists, song.title, song.duration).catch(() => null);
        if (!alive) return;
        setMatches((x) => ({ ...x, [song.id]: found }));
        // No song of the same length: unticked and skipped (Figma "Not found on YouTube Music").
        if (!found?.same && info.kind !== "track") setPicked((p) => new Set([...p].filter((n) => info.songs[n].id !== song.id)));
      }
    };
    for (let k = 0; k < 3; k++) worker();
    return () => {
      alive = false;
    };
  }, [info]);

  const single = info?.kind === "track";
  const songs = info?.songs ?? [];
  // Settings › Playlist folder: an album or playlist gets a folder of its own (on by default).
  const folder = directory ?? (single || settings.playlistFolder === false ? pending.folder : `${pending.folder}${pathSep(pending.folder)}${clean(info?.name ?? "Playlist") || "Playlist"}`);
  const found = (song: Song) => matches[song.id];
  const usable = (song: Song) => (single ? !!found(song) : !!found(song)?.same);
  // MP3 is made from the best stream, so its size comes from the length; M4A / Opus keep the stream's size.
  const sizeOf = (song: Song) => (format === "mp3" ? (found(song) ? mp3Size(found(song)?.duration ?? song.duration) : null) : found(song)?.size ?? null);
  const total = useMemo(() => [...picked].reduce((sum, n) => sum + (songs[n] ? sizeOf(songs[n]) ?? 0 : 0), 0), [picked, matches, info, format]);
  const notFound = songs.filter((song) => matches[song.id] !== undefined && !usable(song)).length;
  const looking = songs.some((song) => matches[song.id] === undefined);
  // Download waits only for the ticked songs (owner, 2026-11-29: "I can't wait 5 to 15 min for just 2 songs").
  const pickedLooking = [...picked].some((n) => songs[n] && matches[songs[n].id] === undefined);

  const exists = useExistsCheck(settings);
  const many = useExistsMany(settings);
  const start = async (later: boolean, queue?: string) => {
    if (!info) return;
    setBusy(true);
    try {
      // One song (Download audio): File already exists is asked first, like a video (owner, 2026-11-28).
      let named: { name?: string; overwrite?: boolean } = {};
      if (single && songs[0] && found(songs[0])) {
        const song = songs[0];
        const tags = { id: song.id, title: song.title, artists: song.artists };
        const target = await api.videoTarget(found(song)!.url, "audio", folder, { format, song: tags }).catch(() => null);
        const choice = await exists.decide(target?.existing);
        if (choice === null) return setBusy(false);
        if (choice === "skip") return cancel();
        if (target) named = { name: choice === "overwrite" ? target.base : target.existing ? target.renamed : target.base, overwrite: choice === "overwrite" };
      }
      // Several songs (an album or playlist): one question for all the names already in the folder (owner,
      // 2026-11-28 late), like a YouTube playlist.
      const order = [...picked].sort((a, b) => a - b).filter((n) => found(songs[n]));
      const targets = single
        ? []
        : await Promise.all(
            order.map((n) => {
              const song = songs[n];
              return api.videoTarget(found(song)!.url, "audio", folder, { format, number: n + 1, song: { id: song.id, title: song.title, artists: song.artists } }).catch(() => null);
            }),
          );
      const manyChoice = single ? "rename" : await many.decide(targets.flatMap((t) => (t?.existing ? [t.existing] : [])), order.length);
      if (manyChoice === null) return setBusy(false);
      const started: Task[] = [];
      for (const [k, n] of order.entries()) {
        const song = songs[n];
        const match = found(song);
        if (!match) continue;
        const target = targets[k];
        if (target?.existing && manyChoice === "skip") continue;
        if (target?.existing) named = { name: manyChoice === "overwrite" ? target.base : target.renamed, overwrite: manyChoice === "overwrite" };
        else if (!single) named = {};
        const task = await api.addMedia({
          kind: "video",
          url: match.url,
          quality: "audio",
          title: `${song.artists} - ${song.title}`,
          source: "open.spotify.com",
          directory: folder,
          start: !later,
          queue: later ? queue : undefined,
          extras: {
            format,
            number: single ? undefined : n + 1,
            song: { id: song.id, title: song.title, artists: song.artists, album: info.album ?? undefined, track: single ? info.trackNumber ?? undefined : info.kind === "album" ? n + 1 : undefined, cover: info.cover ?? undefined },
            ...named,
          },
        });
        started.push(task);
      }
      await applyPreSpeed(pending.id, started.map((t) => t.id));
      onDone(!later && started.length === 1 ? started[0] : null);
    } catch {
      setBusy(false);
    }
  };

  const cancel = () => applyPreSpeed(pending.id, []).then(() => onDone());

  // "Change": another YouTube link for the song.
  const useOther = async () => {
    const song = songs[0];
    if (!song || !otherLink.trim()) return;
    const url = normalizeUrl(otherLink.trim());
    // Fix 3.14: a link WinDM can't read says why (it said nothing), as Change address in the download window does.
    const v = await api.analyzeVideo(url).catch((e) => {
      setOtherError(String(e));
      return null;
    });
    if (!v) return;
    setOtherError("");
    setMatches((x) => ({ ...x, [song.id]: { url, title: v.title, duration: v.duration, same: v.duration != null && Math.abs(v.duration - song.duration) <= 3, size: v.audios[0]?.size ?? null } }));
    setChanging(false);
  };

  // 3.14: back out of Change without a new link (the match found before stays).
  const stopChanging = () => {
    setChanging(false);
    setOtherError("");
  };

  const length = songs.reduce((sum, x) => sum + x.duration, 0);
  const header = (
    <div className={s.head}>
      {info?.cover ? <img className={s.thumb} src={info.cover} alt="" /> : <NameIcon name="a.mp3" category="music" size={32} />}
      <div className={s.headText}>
        <span className={s.name} title={info?.name}>
          {info?.name ?? (error ? "Couldn't read this Spotify link" : "Reading Spotify…")}
        </span>
        <span className={s.line} style={{ color: c.text2 }}>
          {!info
            ? error || pending.url
            : single
              ? [info.subtitle, info.album, formatDuration(songs[0]?.duration ?? null)].filter(Boolean).join(" · ")
              : [info.kind === "album" ? "Album" : "Playlist", `${songs.length} songs`, length ? totalLength(length) : null].join(" · ")}
        </span>
        <span className={s.line} style={{ color: c.text3 }}>
          from open.spotify.com · audio found on YouTube Music
        </span>
      </div>
    </div>
  );
  const fields = (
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
    </div>
  );
  const switcher = <Switcher label="Audio format" items={FORMATS} value={format} onChange={setFormat} />;
  const fmt = FORMATS.find((f) => f.value === format)!.label;

  if (exists.view) return exists.view;
  if (many.view) return many.view;
  if (single || !info) {
    const song = songs[0];
    const match = song ? found(song) : undefined;
    return (
      <WindowBody role="dialog" aria-label="Download audio">
        {header}
        <div className={s.section} style={{ alignItems: "flex-start" }}>
          {switcher}
          <div className={m.match} style={{ alignSelf: "stretch" }}>
            <div className={m.matchRow}>
              <span className={m.matchLabel}>Audio file</span>
              <span className={m.matchValue}>{[fmt, "best available", songs[0] && sizeOf(songs[0]) ? formatBytes(sizeOf(songs[0])) : null].filter(Boolean).join(" · ")}</span>
            </div>
            <div className={m.matchRow}>
              <span className={m.matchLabel}>Found on</span>
              {changing ? (
                <>
                  <Field
                    className={m.matchValue}
                    placeholder="Paste a YouTube link"
                    value={otherLink}
                    onChange={(_, d) => setOtherLink(d.value)}
                    autoFocus
                    onKeyDown={(e) => {
                      // 3.14 (owner, 2026-12-27): Esc goes back like Cancel, it doesn't close the window.
                      if (e.key === "Escape") {
                        e.preventDefault();
                        stopChanging();
                      }
                    }}
                  />
                  <Button look="subtle" onClick={stopChanging}>
                    Cancel
                  </Button>
                  <Button onClick={useOther}>Use</Button>
                </>
              ) : (
                <>
                  <span className={m.matchValue}>
                    {!song || match === undefined ? (
                      <Spinner size="extra-tiny" label="Looking on YouTube Music…" labelPosition="after" style={{ justifyContent: "flex-start" }} />
                    ) : match ? (
                      `YouTube Music · "${match.title}" · ${formatDuration(match.duration)} (${match.same ? "same length" : "length differs"})`
                    ) : (
                      "Not found on YouTube Music"
                    )}
                  </span>
                  <Button disabled={!song} onClick={() => setChanging(true)}>
                    Change
                  </Button>
                </>
              )}
            </div>
            {changing && otherError && (
              <div className={m.matchRow}>
                <span className={m.matchLabel} />
                <span className={m.matchValue} style={{ color: c.critical }}>
                  {otherError}
                </span>
              </div>
            )}
            <div className={m.matchRow}>
              <span className={m.matchLabel}>Adds</span>
              <span className={m.matchValue}>Cover, title, artist, album and track number</span>
            </div>
          </div>
        </div>
        {fields}
        <StartFooter id={pending.id} url={pending.url} queues={queues} busy={busy} ready={!!match} onCancel={cancel} onLater={(q) => start(true, q)} onStart={() => start(false)} />
      </WindowBody>
    );
  }

  const shown = songs.map((song, n) => ({ song, n })).filter(({ song }) => !filter || `${song.title} ${song.artists}`.toLowerCase().includes(filter.toLowerCase()));
  const pickable = shown.filter(({ song }) => usable(song) || matches[song.id] === undefined);
  const allOn = pickable.length > 0 && pickable.every(({ n }) => picked.has(n));
  const someOn = pickable.some(({ n }) => picked.has(n));
  return (
    <WindowBody role="dialog" aria-label="Download playlist" data-width={640}>
      {header}
      <div className={s.section}>
        <div className={s.toolbar}>
          {switcher}
          <Grow />
          <Field search style={{ width: 150 }} placeholder="Search" aria-label="Search the list" value={filter} onChange={(_, d) => setFilter(d.value)} />
        </div>
        <div className={s.box}>
          <div className={mergeClasses(s.row, s.headRow)}>
            <Checkbox
              className={s.check}
              indicator={{ className: s.checkIndicator }}
              checked={allOn ? true : someOn ? "mixed" : false}
              aria-label="Select all"
              onChange={() =>
                setPicked((p) => {
                  const next = new Set(p);
                  for (const { n } of pickable) allOn ? next.delete(n) : next.add(n);
                  return next;
                })
              }
            />
            <span className={s.grow}>Select all</span>
            <span>Length</span>
            <span className={s.size} style={{ color: c.text3 }}>
              Size
            </span>
          </div>
          {shown.map(({ song, n }) => {
            const match = matches[song.id];
            const missing = match !== undefined && !usable(song);
            return (
              <div key={song.id + n} className={s.row}>
                <Checkbox
                  className={s.check}
                  indicator={{ className: s.checkIndicator }}
                  checked={picked.has(n)}
                  disabled={missing}
                  aria-label={song.title}
                  onChange={(_, d) =>
                    setPicked((p) => {
                      const next = new Set(p);
                      d.checked ? next.add(n) : next.delete(n);
                      return next;
                    })
                  }
                />
                <span className={s.num}>{n + 1}</span>
                <span className={s.title}>
                  <span className={s.ell} style={{ color: missing ? c.text2 : c.text }} title={song.title}>
                    {missing ? "Not found on YouTube Music" : song.title}
                  </span>
                  <span className={mergeClasses(s.sub, s.ell)}>{missing ? `${song.title} · skipped` : `${song.artists} · ${formatDuration(song.duration)}`}</span>
                </span>
                <span className={s.len}>{missing ? "—" : formatDuration(song.duration)}</span>
                <span className={s.size}>{missing ? "—" : sizeOf(song) ? formatBytes(sizeOf(song)) : ""}</span>
              </div>
            );
          })}
        </div>
        <span className={s.summary}>
          {[
            `${picked.size} of ${songs.length} picked`,
            total ? `about ${formatBytes(total)}${looking ? " so far" : ""}` : null,
            notFound ? `${notFound} ${notFound === 1 ? "song" : "songs"} not found.` : null,
          ]
            .filter(Boolean)
            .join(" · ")}
          {" Saved in a folder named after the playlist, numbered in playlist order."}
          {info.limited ? " Spotify shows WinDM only the first 100 songs of this playlist." : ""}
        </span>
      </div>
      {fields}
      <StartFooter
        id={pending.id}
        url={pending.url}
        queues={queues}
        busy={busy}
        ready={!!picked.size && !pickedLooking}
        startLabel={`Download ${picked.size} ${picked.size === 1 ? "song" : "songs"}`}
        onCancel={cancel}
        onLater={(q) => start(true, q)}
        onStart={() => start(false)}
      />
    </WindowBody>
  );
}
