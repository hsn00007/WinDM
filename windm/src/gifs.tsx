// GIFs & stickers (owner, v1.3; part of the Site grabber since v1.4): everything saved with the
// extension's "Save" button or right-click menu, from <Download folder>\WinDM\GIFs\<site>\, playing
// in a gallery. Copy (as a file), Download (copies to a picked folder) and select several (v1.4).
// Built only from Fluent UI React v9 components.
import { useEffect, useRef, useState } from "react";
import { Caption1, makeStyles, mergeClasses, shorthands, tokens } from "@fluentui/react-components";
import { Spinner } from "./ui/Spinner";
import { I } from "./icons";
import { c } from "./theme";
import { IS_LINUX } from "./platform";
import { Button as V2Button } from "./ui/Button";
import { Field } from "./ui/Field";
import { Grow } from "./ui/Card";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { api, formatBytes, SavedGif, Task, windmPath } from "./api";
import { notify } from "./ui/Toast";
import { PreviewDialog } from "./grabber";
import { Checkbox } from "./ui/Toggles";
import { CutText } from "./ui/Table";

// Figma 175019-7448 (GIFs & stickers); values in docs/plans/phase-6.md.
const useStyles = makeStyles({
  page: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0 },
  secondary: { color: c.text3 },
  toolbar: { display: "flex", alignItems: "center", gap: "10px", padding: "10px 16px 6px", flexShrink: 0, flexWrap: "wrap" },
  filter: { width: "220px" },
  scroll: { flex: 1, minHeight: 0, overflowY: "auto", overflowX: "hidden" },
  // At least as tall as the page, so the empty space under the last card also takes the box and the clearing click
  // (5.09: only the space beside the cards did).
  grid: { position: "relative", display: "flex", flexWrap: "wrap", alignContent: "flex-start", gap: "12px", padding: "6px 16px 16px", userSelect: "none", boxSizing: "border-box", minHeight: "100%" },
  card: {
    position: "relative",
    width: "150px",
    boxSizing: "border-box",
    display: "flex",
    flexDirection: "column",
    borderRadius: "10px",
    border: "2px solid transparent",
    backgroundColor: c.field,
    overflow: "hidden",
    cursor: "pointer",
    ":hover": { backgroundColor: c.hover },
    ":focus-visible": { outline: `2px solid ${tokens.colorStrokeFocus2}` },
  },
  // Picked tiles: white 9 % like picked table rows (owner, v1.8 test #77), and since 5.21 (owner, 2026-12-27 evening:
  // too hard to see) an accent border, as the SVG page's picked tiles, plus the saved site cards' tick in the corner.
  cardOn: { backgroundColor: c.selected, ...shorthands.borderColor(tokens.colorBrandStroke1), ":hover": { backgroundColor: c.selected } },
  tick: { position: "absolute", top: "6px", left: "6px", zIndex: 1, display: "flex", padding: "3px", borderRadius: "6px", backgroundColor: c.frost, pointerEvents: "none" },
  // Drag-select box (like File Explorer).
  band: { position: "absolute", backgroundColor: `color-mix(in srgb, ${c.text} 8%, transparent)`, border: `1px solid color-mix(in srgb, ${c.text} 30%, transparent)`, pointerEvents: "none", zIndex: 1 }, // see-through, like ui/Table.tsx
  media: { position: "relative", height: "110px", display: "flex", alignItems: "center", justifyContent: "center", backgroundColor: c.field, overflow: "hidden" },
  img: { width: "100%", height: "100%", objectFit: "cover", display: "block" },
  meta: { padding: "6px 6px 8px 10px", display: "flex", alignItems: "center", gap: "4px" },
  text: { flex: 1, minWidth: 0, display: "flex", flexDirection: "column", gap: "1px", fontSize: "12px", lineHeight: "16px" },
  name: { color: c.text, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  info: { color: c.text3, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  tileBtn: { backgroundColor: c.button },
  empty: { padding: "48px 24px", textAlign: "center", color: c.text2, display: "flex", flexDirection: "column", gap: "6px", alignItems: "center" },
  emptyTitle: { fontSize: "14px", lineHeight: "20px", fontWeight: tokens.fontWeightSemibold, color: c.text },
  more: { margin: "0 16px 16px" },
});

/** Loads the file when the card scrolls into view (GIFs can be big). */
function Media({ gif, children }: { gif: SavedGif; children?: React.ReactNode }) {
  const s = useStyles();
  const ref = useRef<HTMLDivElement>(null);
  const [src, setSrc] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  // Linux extras (owner, 2026-12-27): no MP4 previews on Linux (needs an H.264 decoder installed); WebM plays.
  const noPreview = IS_LINUX && /\.(mp4|m4v)$/i.test(gif.name);
  useEffect(() => {
    const el = ref.current;
    if (!el || noPreview) return;
    const io = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) {
        io.disconnect();
        api.readMedia(gif.path).then(setSrc).catch(() => setFailed(true));
      }
    });
    io.observe(el);
    return () => io.disconnect();
  }, [gif.path]);
  const video = /\.(mp4|webm)$/i.test(gif.name);
  // A damaged file that was read but can't be drawn says so too, not the browser's broken-picture icon (S-38).
  const broken = () => setFailed(true);
  return (
    <div ref={ref} className={s.media}>
      {noPreview ? (
        <Caption1 className={s.secondary}>No preview for this file</Caption1>
      ) : failed ? (
        <Caption1 className={s.secondary}>Can't show this file</Caption1>
      ) : !src ? (
        <Spinner size="tiny" />
      ) : video ? (
        <video className={s.img} src={src} autoPlay loop muted playsInline onError={broken} />
      ) : (
        <img className={s.img} src={src} alt={gif.name} onError={broken} />
      )}
      {children}
    </div>
  );
}

export function GifsPage({ tasks, downloadDir }: { tasks: Task[]; downloadDir: string }) {
  const s = useStyles();
  const [query, setQuery] = useState("");
  const [gifs, setGifs] = useState<SavedGif[] | null>(null);
  const [limit, setLimit] = useState(60);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [preview, setPreview] = useState<number | null>(null);
  const anchor = useRef<string | null>(null);
  const gridRef = useRef<HTMLDivElement>(null);
  const [band, setBand] = useState<{ x: number; y: number; w: number; h: number } | null>(null);
  // Copy = as a file (like Ctrl+C in File Explorer), so it pastes animated into chats (owner).
  const copy = (paths: string[]) =>
    api
      .copyFiles(paths)
      .then(() => notify.success("Copied", paths.length === 1 ? "Paste it into a chat." : `${paths.length} GIFs. Paste them into a chat.`))
      .catch((e) => notify.error("Couldn't copy", String(e)));
  // Download = save copies to a folder you pick.
  const saveCopies = async (paths: string[]) => {
    const dir = await openDialog({ directory: true, multiple: false });
    if (typeof dir !== "string") return;
    api
      .copyFilesTo(paths, dir)
      .then((n) => notify.success(`${n} ${n === 1 ? "GIF" : "GIFs"} saved`, dir, { label: "Open folder", onClick: () => void api.openFolder(dir).catch(() => {}) }))
      .catch((e) => notify.error("Couldn't save", String(e)));
  };
  const load = () => api.listGifs().then(setGifs).catch(() => setGifs([]));
  // reload when a GIF download finishes
  const doneCount = tasks.filter((t) => t.status === "completed").length;
  useEffect(() => {
    load();
  }, [doneCount]);

  const q = query.trim().toLowerCase();
  const shown = (gifs ?? []).filter((g) => !q || g.name.toLowerCase().includes(q));
  const root = windmPath(downloadDir, "Site grabber", "GIFs & stickers"); // owner's folders, 2026-11-28
  const visible = shown.slice(0, limit);
  const allPicked = visible.length > 0 && visible.every((g) => picked.has(g.path));

  // Owner (v1.8 test #77): a click opens the preview; Ctrl+click picks one more, Shift+click a range, dragging over
  // empty space picks with a box (Ctrl keeps what was picked).
  const clickTile = (g: SavedGif, e: React.MouseEvent) => {
    const paths = visible.map((x) => x.path);
    if (e.shiftKey && anchor.current && paths.includes(anchor.current)) {
      const [a, b] = [paths.indexOf(anchor.current), paths.indexOf(g.path)].sort((x, y) => x - y);
      const next = new Set(e.ctrlKey ? picked : []);
      paths.slice(a, b + 1).forEach((x) => next.add(x));
      setPicked(next);
    } else if (e.ctrlKey || e.metaKey) {
      const next = new Set(picked);
      if (!next.delete(g.path)) next.add(g.path);
      anchor.current = g.path;
      setPicked(next);
    } else {
      anchor.current = g.path;
      setPreview(visible.indexOf(g));
    }
  };
  const startBand = (e: React.MouseEvent) => {
    const grid = gridRef.current;
    if (e.button !== 0 || !grid || (e.target as HTMLElement).closest("[data-gif]")) return;
    e.preventDefault();
    const box = grid.getBoundingClientRect();
    const x0 = e.clientX - box.left;
    const y0 = e.clientY - box.top;
    const keep = e.ctrlKey || e.metaKey ? new Set(picked) : new Set<string>();
    const tiles = [...grid.querySelectorAll<HTMLElement>("[data-gif]")].map((el) => ({ path: el.dataset.gif!, r: el.getBoundingClientRect() }));
    const move = (ev: MouseEvent) => {
      const b = grid.getBoundingClientRect();
      const x1 = ev.clientX - b.left;
      const y1 = ev.clientY - b.top;
      const r = { x: Math.min(x0, x1), y: Math.min(y0, y1), w: Math.abs(x1 - x0), h: Math.abs(y1 - y0) };
      setBand(r);
      const next = new Set(keep);
      for (const t of tiles) {
        const tx = t.r.left - box.left;
        const ty = t.r.top - box.top;
        if (tx < r.x + r.w && tx + t.r.width > r.x && ty < r.y + r.h && ty + t.r.height > r.y) next.add(t.path);
      }
      setPicked(next);
    };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      setBand((b) => {
        if (!b || (b.w < 3 && b.h < 3)) setPicked(keep); // a plain click on empty space clears the picks
        return null;
      });
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };
  return (
    <div className={s.page}>
      <div className={s.toolbar}>
        <Field className={s.filter} contentBefore={<I.Filter size={14} />} value={query} placeholder="Filter by name" aria-label="Filter by name" onChange={(_, d) => setQuery(d.value)} />
        <Grow />
        <V2Button look="icon" label="Open folder" icon={<I.Folder size={16} />} onClick={() => api.openFolder(root)} />
        <V2Button icon={<I.Copy size={14} />} disabled={picked.size === 0} onClick={() => copy([...picked])}>
          Copy
        </V2Button>
        <V2Button look="primary" icon={<I.Download size={14} />} disabled={picked.size === 0} onClick={() => saveCopies([...picked])}>
          Download
        </V2Button>
        <V2Button disabled={visible.length === 0} onClick={() => setPicked(allPicked ? new Set() : new Set(visible.map((g) => g.path)))}>
          {allPicked ? "Deselect all" : "Select all"}
        </V2Button>
      </div>
      <div className={s.scroll}>
        {gifs === null ? (
          <Spinner label="Loading…" style={{ marginTop: 24 }} />
        ) : gifs.length > 0 && shown.length === 0 ? (
          // 5.15: a filter that leaves nothing said "No GIFs or stickers saved yet" (the grab page's words, as 1.08).
          <div className={s.empty}>
            <span className={s.emptyTitle}>No files match the filter.</span>
          </div>
        ) : shown.length === 0 ? (
          <div className={s.empty}>
            <span className={s.emptyTitle}>No GIFs or stickers saved yet</span>
            <span>Point at a GIF or sticker on any site and click "Save", or right-click it and pick "Save GIF/sticker with WinDM".</span>
          </div>
        ) : (
          <>
            <div className={s.grid} ref={gridRef} onMouseDown={startBand}>
              {band && <div className={s.band} style={{ left: band.x, top: band.y, width: band.w, height: band.h }} />}
              {visible.map((g, i) => (
                <div
                  key={g.path}
                  data-gif={g.path}
                  role="button"
                  tabIndex={0}
                  aria-pressed={picked.has(g.path)}
                  aria-label={g.name}
                  className={mergeClasses(s.card, picked.has(g.path) && s.cardOn)}
                  onClick={(e) => clickTile(g, e)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") setPreview(i);
                    if (e.key === " ") {
                      e.preventDefault();
                      const next = new Set(picked);
                      if (!next.delete(g.path)) next.add(g.path);
                      setPicked(next);
                    }
                  }}
                  title={g.name}
                >
                  {picked.has(g.path) && (
                    <span className={s.tick} aria-hidden>
                      <Checkbox checked tabIndex={-1} aria-label={`Picked ${g.name}`} />
                    </span>
                  )}
                  <Media gif={g} />
                  <div className={s.meta}>
                    <div className={s.text}>
                      <CutText full={g.name} className={s.name} />
                      <span className={s.info}>
                        {(g.name.split(".").pop() ?? "").toUpperCase()} · {formatBytes(g.size)}
                      </span>
                    </div>
                    <span onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
                      <V2Button look="icon" className={s.tileBtn} label="Copy (paste into a chat)" icon={<I.Copy size={14} />} onClick={() => copy([g.path])} />
                    </span>
                  </div>
                </div>
              ))}
            </div>
            {shown.length > limit && (
              <V2Button className={s.more} onClick={() => setLimit(limit + 60)}>
                Show more
              </V2Button>
            )}
          </>
        )}
      </div>
      {preview !== null && visible[preview] && (
        <PreviewDialog
          items={visible.map((g) => ({ name: g.name, ext: (g.name.split(".").pop() ?? "").toLowerCase(), category: "images", size: g.size, path: g.path }))}
          index={preview}
          setIndex={setPreview}
          actions={(item) => (
            <>
              <V2Button icon={<I.Folder size={14} />} onClick={() => item.path && api.openFolder(item.path)}>
                Show in folder
              </V2Button>
              <V2Button look="primary" icon={<I.Copy size={14} />} onClick={() => item.path && copy([item.path])}>
                Copy
              </V2Button>
            </>
          )}
          onClose={() => setPreview(null)}
        />
      )}
    </div>
  );
}
