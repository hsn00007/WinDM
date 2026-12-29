// Site grabber (v1.5, approved mockups 4 and 8–9):
// - "Grab a new page": one link field + Grab; the page's picture (click → big scrollable preview); Save as PNG / PDF /
//   HTML and Grab SVGs; filter + format chips; the file table; Save to + Download (grabber.tsx).
// - Sidebar = saved sites: one per website with how many things were saved from it. Clicking one shows everything
//   saved from it, grouped as Pages, SVGs, Images, Videos and files. Files stay in their separate folders
//   (owner: WinDM\Link Grabber, WinDM\SVG Grabber, WinDM\GIFs) and are only shown together here.
// - "SVGs": the SVG page of a grab, with Back (the grab page keeps everything).
// - GIFs & stickers at the bottom of the sidebar (gifs.tsx).
// Fluent UI React v9 components; small icons Hugeicons.
import { lazy, Suspense, useEffect, useMemo, useRef, useState } from "react";
import { Body1, Button, Caption1, Input, makeStyles, mergeClasses, Text, tokens, Tooltip } from "@fluentui/react-components";
import { Spinner } from "./ui/Spinner";
import { api, AppState, formatBytes, HIDDEN_SITE_FILES, rememberedPage, SavedSite, SiteFile } from "./api";
import { GrabberPage, HandedLinks, PreviewDialog, PreviewItem, previewKind } from "./grabber";
import type { SvgGrab } from "./svggrabber";
// The SVG editor (with SVGO, the biggest library) loads only when it's opened (phase 8: smaller start).
const Editor = lazy(() => import("./svggrabber").then((m) => ({ default: m.Editor })));
const SvgGrabberPage = lazy(() => import("./svggrabber").then((m) => ({ default: m.SvgGrabberPage })));
import { GifsPage } from "./gifs";
import { GrabProgress } from "./grabprogress";
import { NameIcon } from "./fileicon";
import { ExplorerMenu } from "./menu";
import { MenuItem } from "./ui/Menu";
import { Checkbox } from "./ui/Toggles";
import { copiedFiles } from "./clipboard";
import { I } from "./icons";
import { Chips, usePageStyles } from "./page";
import { SideGroup, SideItem, SideNav } from "./sidebar";
import { c } from "./theme";
import { Button as V2Button } from "./ui/Button";
import { Field } from "./ui/Field";
import { Switcher } from "./ui/Switcher";
import { Grow } from "./ui/Card";
import { notify } from "./ui/Toast";
import { CutText } from "./ui/Table";

// Figma 175019-7175 (saved site); values in docs/plans/phase-6.md.
const useStyles = makeStyles({
  head: { display: "flex", gap: "16px", alignItems: "center", padding: "14px 16px 10px", flexShrink: 0, minWidth: 0 },
  mini: { width: "176px", height: "99px", borderRadius: "8px", overflow: "hidden", backgroundColor: c.field, flexShrink: 0, display: "flex", alignItems: "center", justifyContent: "center", color: c.text3 },
  miniImg: { width: "100%", height: "100%", objectFit: "cover", objectPosition: "top" },
  info: { flex: 1, display: "flex", flexDirection: "column", gap: "4px", minWidth: 0 },
  siteName: { fontSize: "18px", lineHeight: "24px", fontWeight: tokens.fontWeightSemibold, color: c.text, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  siteLine: { fontSize: "12px", lineHeight: "16px", color: c.text3, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  actions: { display: "flex", gap: "6px", flexWrap: "wrap", paddingTop: "6px" },
  // 5.22: one line at every width (picking swaps "Select all" for the pick buttons; when the bar wrapped, every card
  // moved down a row): the format chips scroll sideways instead.
  bar: { display: "flex", alignItems: "center", gap: "10px", padding: "4px 16px 6px", flexShrink: 0, flexWrap: "nowrap", minWidth: 0 },
  formats: { flex: "0 1 auto", minWidth: 0, overflowX: "auto", overflowY: "hidden", scrollbarWidth: "none" },
  filter: { width: "220px" },
  scroll: { flex: 1, minHeight: 0, overflowY: "auto", overflowX: "hidden", display: "flex", flexDirection: "column", gap: "16px", padding: "6px 16px 16px" },
  group: { display: "flex", flexDirection: "column", gap: "8px" },
  sectionHead: { display: "flex", alignItems: "center", gap: "6px" },
  sectionTitle: { fontSize: "13px", lineHeight: "18px", fontWeight: tokens.fontWeightSemibold, color: c.text },
  sectionCount: { fontSize: "12px", lineHeight: "16px", color: c.text3 },
  // T-2 (owner, 2026-12-29): a new column as soon as one more 160 px card fits; the cards only share what's left over
  // (less than one card), so no empty band on the right and no huge cards on a wide window.
  grid: { display: "grid", gridTemplateColumns: "repeat(auto-fill, minmax(160px, 1fr))", gap: "10px" },
  card: {
    minWidth: 0,
    padding: 0,
    textAlign: "left",
    font: "inherit",
    color: "inherit",
    borderRadius: "8px",
    backgroundColor: c.field,
    border: "none",
    overflow: "hidden",
    cursor: "default",
    display: "flex",
    flexDirection: "column",
    ":hover": { backgroundColor: c.hover },
    ":hover .card-tick": { opacity: 1 },
    ":focus-visible": { outline: `2px solid ${tokens.colorStrokeFocus2}` },
    position: "relative",
  },
  // Picked cards look like picked table rows (white 9 %), like the GIFs page (v1.8 test #77).
  cardOn: { backgroundColor: c.selected, ":hover": { backgroundColor: c.selected } },
  tick: { position: "absolute", top: "6px", left: "6px", zIndex: 1, opacity: 0, transitionProperty: "opacity", transitionDuration: tokens.durationFaster, display: "flex", padding: "3px", borderRadius: "6px", backgroundColor: c.frost },
  tickOn: { opacity: 1 },
  pickBar: { display: "flex", alignItems: "center", gap: "8px", fontSize: "13px", color: c.text2, whiteSpace: "nowrap", flexShrink: 0 },
  art: { height: "96px", display: "flex", alignItems: "center", justifyContent: "center", overflow: "hidden", color: c.text, backgroundColor: c.field },
  artImg: { width: "100%", height: "100%", objectFit: "cover", display: "block" },
  // 5.20: a page picture shows its top, like the site's picture (miniImg): the middle of a tall page, or the empty
  // space under a short one, showed instead.
  artPage: { objectPosition: "top" },
  artSvg: { maxWidth: "60%", maxHeight: "60%", objectFit: "contain", display: "block" },
  meta: { padding: "8px 10px 10px", display: "flex", flexDirection: "column", gap: "2px", minWidth: 0 },
  metaName: { fontSize: "13px", lineHeight: "18px", color: c.text, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  metaInfo: { fontSize: "12px", lineHeight: "16px", color: c.text3, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  none: { padding: "48px 0", textAlign: "center", color: c.text2 },
  backBar: { display: "flex", alignItems: "center", gap: "8px", flexShrink: 0 },
  hidden: { display: "none" },
  // Edge to edge in the card: the Figma frames carry their own 16 px insets (175036-9440).
  page: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, position: "relative", margin: "-8px -12px 0" },
});

// ------------------------------------------------------------------ sidebar

/** Sidebar (Figma 175019-6428): group "Grabber" with Grab a new page and GIFs & stickers (owner: at the top),
 * then group "Saved sites". */
export function SiteGrabberLists({ value, query, onSelect }: { value: string; query: string; onSelect: (v: string) => void }) {
  const sites = useSavedSites();
  const [gifs, setGifs] = useState(0);
  useEffect(() => {
    const load = () => api.listGifs().then((l) => setGifs(l?.length ?? 0)).catch(() => {});
    load();
    const timer = setInterval(load, 10_000);
    return () => clearInterval(timer);
  }, []);
  const q = query.trim().toLowerCase();
  const shown = sites.filter((x) => !q || x.site.toLowerCase().includes(q));
  return (
    <SideNav label="Site grabber" value={value} onSelect={onSelect}>
      <SideGroup id="grabber" label="Grabber">
        <SideItem value="links" icon={<I.Add />} label="Grab a new page" />
        <SideItem value="gifs" icon={<I.Gif />} label="GIFs & stickers" count={gifs || undefined} />
      </SideGroup>
      <SideGroup id="saved-sites" label="Saved sites">
        {shown.flatMap((x) => [
          <SideItem key={x.site} value={x.site} icon={<I.Site />} label={x.site} count={x.count || undefined} />,
          // T-4 (owner, 2026-12-29): each grabbed page is its own item under its site, shown while the site is open.
          ...(value === x.site || value.startsWith(`${x.site}/`) ? (x.pages ?? []) : []).map((pg) => (
            <SideItem key={`${x.site}/${pg.page}`} value={`${x.site}/${pg.page}`} icon={<I.Browser />} label={pg.page} count={pg.count || undefined} sub />
          )),
        ])}
        {shown.length === 0 && <Caption1 style={{ padding: "4px 10px", color: c.text3 }}>{q ? "No site matches" : "Nothing saved yet"}</Caption1>}
      </SideGroup>
    </SideNav>
  );
}

// Saved sites, shared by the sidebar and the pages; refreshed when something is saved.
let sitesCache: SavedSite[] = [];
const listeners = new Set<(s: SavedSite[]) => void>();
export function refreshSavedSites() {
  api
    .savedSites()
    .then((list) => {
      sitesCache = list;
      listeners.forEach((f) => f(list));
    })
    .catch(() => {});
}
function useSavedSites() {
  const [sites, setSites] = useState<SavedSite[]>(sitesCache);
  useEffect(() => {
    listeners.add(setSites);
    refreshSavedSites();
    const timer = setInterval(refreshSavedSites, 10_000);
    return () => {
      listeners.delete(setSites);
      clearInterval(timer);
    };
  }, []);
  return sites;
}

// ------------------------------------------------------------------ cards

type Group = "pages" | "svgs" | "images" | "files";
const IMAGE = ["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "ico"];
const ext = (name: string) => (name.includes(".") ? name.split(".").pop()!.toLowerCase() : "");
function groupOf(f: SiteFile, site: string): Group {
  const e = ext(f.name);
  if ((e === "pdf" || e === "html" || e === "htm" || (e === "png" && f.kind === "Link Grabber")) && f.name.toLowerCase().startsWith(site.toLowerCase())) return "pages";
  if (e === "svg") return "svgs";
  if (IMAGE.includes(e)) return "images";
  return "files";
}

/** The picture of a saved file, loaded when the card scrolls into view. */
function Art({ file, page }: { file: SiteFile; page?: boolean }) {
  const s = useStyles();
  const ref = useRef<HTMLDivElement>(null);
  const [src, setSrc] = useState<string | null>(null);
  const e = ext(file.name);
  // Empty files (a download that failed) get no preview, only their icon (owner, v1.8 test #76).
  const [broken, setBroken] = useState(false);
  const showable = (IMAGE.includes(e) || e === "svg") && file.size > 0 && file.size < 8 * 1024 * 1024;
  useEffect(() => {
    if (!showable || !ref.current) return;
    const io = new IntersectionObserver((entries) => {
      if (entries.some((x) => x.isIntersecting)) {
        io.disconnect();
        api.readMedia(file.path).then(setSrc).catch(() => {});
      }
    });
    io.observe(ref.current);
    return () => io.disconnect();
  }, [file.path, showable]);
  return (
    <div ref={ref} className={s.art}>
      {src && !broken ? (
        <img className={e === "svg" ? s.artSvg : mergeClasses(s.artImg, page && s.artPage)} src={src} alt="" onError={() => setBroken(true)} />
      ) : e === "pdf" ? (
        <I.Pdf size={28} />
      ) : e === "html" || e === "htm" || e === "mhtml" ? (
        <I.Html size={28} />
      ) : e === "svg" ? (
        <I.Code size={28} />
      ) : (
        <NameIcon name={file.name} category="other" size={28} />
      )}
    </div>
  );
}

/** `onPick`: Ctrl / Shift + click, or the tick in the corner, picks the card (owner, v1.9.2 #100); a plain click
 * previews. */
function Card({ art, name, info, onOpen, onPreview, onMenu, picked, onPick }: { art: React.ReactNode; name: string; info: string; onOpen: () => void; onPreview?: () => void; onMenu?: (x: number, y: number) => void; picked?: boolean; onPick?: (e: { ctrlKey: boolean; shiftKey: boolean }) => void }) {
  const s = useStyles();
  // 5.01: the preview waits a moment, so a double-click opens the file (the first click's preview took the second
  // click and closed again, or stayed open).
  const later = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(later.current), []);
  return (
    <button
      type="button"
      className={mergeClasses(s.card, picked && s.cardOn)}
      style={onPreview ? { cursor: "zoom-in" } : undefined}
      onClick={(e) => {
        if (onPick && (e.ctrlKey || e.metaKey || e.shiftKey)) return onPick({ ctrlKey: true, shiftKey: e.shiftKey });
        window.clearTimeout(later.current);
        if (onPreview && e.detail < 2) later.current = window.setTimeout(onPreview, 300);
      }}
      onDoubleClick={() => {
        window.clearTimeout(later.current);
        onOpen();
      }}
      onKeyDown={(e) => e.key === "Enter" && onOpen()}
      onContextMenu={(e) => {
        if (!onMenu) return;
        e.preventDefault();
        onMenu(e.clientX, e.clientY);
      }}
      title={name}
    >
      {onPick && (
        <span className={mergeClasses("card-tick", s.tick, picked && s.tickOn)} onClick={(e) => e.stopPropagation()}>
          <Checkbox checked={!!picked} aria-label={`Pick ${name}`} onChange={() => onPick({ ctrlKey: true, shiftKey: false })} />
        </span>
      )}
      {art}
      <div className={s.meta}>
        <CutText full={name} className={s.metaName} />
        <span className={s.metaInfo}>{info}</span>
      </div>
    </button>
  );
}

// ------------------------------------------------------------------ a saved site

/** The owner's order for file types on a saved site (v1.9.2 #100); other types after these. JPEG counts as JPG. */
const TYPE_ORDER = ["svg", "png", "pdf", "html", "mp4", "jpg"];
const typeOf = (f: SiteFile) => {
  const e = ext(f.name) || "file";
  return e === "jpeg" ? "jpg" : e === "htm" ? "html" : e;
};
const typeRank = (t: string) => (TYPE_ORDER.includes(t) ? TYPE_ORDER.indexOf(t) : TYPE_ORDER.length);
const HIDDEN_FILES = HIDDEN_SITE_FILES;
// Fix 8: a file is taken off with its saved time and comes back when it is saved again (newer), like a site
// ("Remove from list"). Older entries are just the path.
export type HiddenFile = string | { path: string; at: number };
const hiddenPath = (h: HiddenFile) => (typeof h === "string" ? h : h.path);
/** The twin of site.rs `hidden_count` (test/twins.json runs the same cases on both). */
export const isHidden = (list: HiddenFile[], f: Pick<SiteFile, "path" | "at">) => list.some((h) => (typeof h === "string" ? h === f.path : h.path === f.path && f.at <= h.at));
const readHidden = (): HiddenFile[] => {
  try {
    return JSON.parse(localStorage.getItem(HIDDEN_FILES) ?? "[]");
  } catch {
    return [];
  }
};
const writeHidden = (paths: HiddenFile[]) => {
  try {
    localStorage.setItem(HIDDEN_FILES, JSON.stringify(paths.slice(-5000)));
  } catch {
    /* only this session */
  }
};

/** `page` (T-4): one grabbed page of the site (its folder's name): only its files. Without it: everything saved from the
 *  site, its pages and the files saved before pages had folders. */
function SavedSiteView({ site, page, onGrab, onSvgs, onRemoved }: { site: string; page?: string; onGrab: (url: string) => void; onSvgs: (g: SvgGrab) => void; onRemoved: () => void }) {
  const s = useStyles();
  const p = usePageStyles();
  const [files, setFiles] = useState<SiteFile[] | null>(null);
  // Owner (v1.9.2 #100): pick files and take them off this list; the files stay on the PC (like "Remove from list"
  // for a site). Kept in this PC's WinDM data (localStorage).
  const [hiddenFiles, setHiddenFiles] = useState<HiddenFile[]>(readHidden);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const anchor = useRef<string | null>(null);
  // Owner (v1.8 test #76): a file-type filter like the grab page instead of Pages / SVGs / Images / Videos.
  const [format, setFormat] = useState("all");
  const [preview, setPreview] = useState<number | null>(null);
  const [editing, setEditing] = useState<{ name: string; svg: string; source: string; page?: string } | null>(null);
  const [text, setText] = useState("");
  const [menu, setMenu] = useState<{ file: SiteFile; x: number; y: number } | null>(null);
  const [shot, setShot] = useState<string | null>(null);
  const load = () => {
    api
      .siteFiles(site)
      .then((all) => setFiles(page ? all.filter((f) => f.page === page) : all))
      .catch(() => setFiles([]));
  };
  useEffect(() => {
    setFiles(null);
    setPicked(new Set());
    setFormat("all");
    setPreview(null);
    setShot(null);
    load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [site, page]);
  // 5.07: only this page's "Filter by name"; the side bar's box searches sites (its own list), not this site's files.
  const q = text.trim().toLowerCase();
  // Only files that were saved (owner, v1.9.2 #100: a page's SVG grabs that were never saved don't show; saved SVGs
  // show one by one under SVG).
  const named = useMemo(() => [...(files ?? [])].filter((f) => !isHidden(hiddenFiles, f) && (!q || f.name.toLowerCase().includes(q))).sort((a, b) => b.at - a.at), [files, q, hiddenFiles]);
  // One filter per file type found, in the owner's order (SVG, PNG, PDF, HTML, MP4, JPG), then the rest by count.
  const present = useMemo(() => {
    const count = new Map<string, number>();
    for (const f of named) count.set(typeOf(f), (count.get(typeOf(f)) ?? 0) + 1);
    return [...count.entries()].sort((a, b) => typeRank(a[0]) - typeRank(b[0]) || b[1] - a[1]);
  }, [named]);
  // "All": grouped by type in that order; a type filter: that type only. The preview steps through them in this order.
  const shown = format === "all" ? present.flatMap(([t]) => named.filter((f) => typeOf(f) === t)) : named.filter((f) => typeOf(f) === format);
  const pickFile = (f: SiteFile, e: { shiftKey: boolean }) => {
    const paths = shown.map((x) => x.path);
    const next = new Set(picked);
    if (e.shiftKey && anchor.current && paths.includes(anchor.current)) {
      const [a, b] = [paths.indexOf(anchor.current), paths.indexOf(f.path)].sort((x, y) => x - y);
      paths.slice(a, b + 1).forEach((x) => next.add(x));
    } else if (!next.delete(f.path)) next.add(f.path);
    anchor.current = f.path;
    setPicked(next);
  };
  const removePicked = () => {
    const next = [...hiddenFiles.filter((h) => !picked.has(hiddenPath(h))), ...(files ?? []).filter((f) => picked.has(f.path)).map((f) => ({ path: f.path, at: f.at }))];
    setHiddenFiles(next);
    writeHidden(next);
    setPicked(new Set());
    refreshSavedSites(); // 5.14: the side bar's count follows
  };
  const items: PreviewItem[] = shown.map((f) => ({ name: f.name, ext: ext(f.name), category: "other", size: f.size, path: f.path }));
  const canPreview = (i: number) => !!previewKind(items[i]) && shown[i].size > 0;
  // T-4: an edited SVG is saved next to it, in its page's folder.
  const editSvg = (path: string, name: string) =>
    api
      .readMedia(path)
      .then((d) => setEditing({ name, svg: new TextDecoder().decode(Uint8Array.from(atob(d.split(",")[1] ?? ""), (ch) => ch.charCodeAt(0))), source: "file", page: (files ?? []).find((f) => f.path === path)?.page ?? page }))
      .catch(() => {});
  // The site's picture: its newest saved page picture.
  const pagePng = (files ?? []).filter((f) => groupOf(f, site) === "pages" && ext(f.name) === "png").sort((a, b) => b.at - a.at)[0];
  useEffect(() => {
    if (pagePng && pagePng.size < 20 * 1024 * 1024) api.readMedia(pagePng.path).then(setShot).catch(() => {});
  }, [pagePng?.path]);
  // 1.08: what is saved, not what the search or the filter leaves (that said "Nothing saved" while a file was there).
  const total = (files ?? []).filter((f) => !isHidden(hiddenFiles, f)).length;
  const newest = Math.max(0, ...(files ?? []).map((f) => f.at));
  const lastPage = (page && rememberedPage(`${site}/${page}`)) || rememberedPage(site);
  const fileCard = (f: SiteFile, i: number) => (
    <Card
      key={f.path}
      picked={picked.has(f.path)}
      onPick={(e) => pickFile(f, e)}
      art={<Art file={f} page={groupOf(f, site) === "pages"} />}
      name={f.name}
      info={`${(ext(f.name) || "file").toUpperCase()} · ${formatBytes(f.size)}`}
      onOpen={() => api.openPath(f.path)}
      onPreview={canPreview(i) ? () => setPreview(i) : undefined}
      onMenu={(x, y) => setMenu({ file: f, x, y })}
    />
  );
  const folderOf = async () => {
    const kind = (files ?? [])[0]?.kind ?? "Link Grabber";
    api.openFolder(await api.grabFolder(kind, site, page));
  };
  // A page: Remove from list takes its files off the list (they stay on the PC), like picking them all. A site: the
  // whole site, as before.
  const removeFromList = () => {
    if (!page)
      return void api.hideSite(site).then(() => {
        refreshSavedSites();
        onRemoved();
      });
    const all = files ?? [];
    const next = [...hiddenFiles.filter((h) => !all.some((f) => f.path === hiddenPath(h))), ...all.map((f) => ({ path: f.path, at: f.at }))];
    setHiddenFiles(next);
    writeHidden(next);
    refreshSavedSites();
    onRemoved();
  };

  return (
    <>
      <div className={s.head}>
        <div className={s.mini}>{shot ? <img className={s.miniImg} src={shot} alt="" onError={() => setShot(null)} /> : <I.Site size={28} />}</div>
        <div className={s.info}>
          <span className={s.siteName}>{page ?? site}</span>
          <span className={s.siteLine}>
            {page && `${site} · `}
            {files === null ? "Loading…" : `${total} ${total === 1 ? "thing" : "things"} saved${newest ? ` · last saved ${new Date(newest).toLocaleString(undefined, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit", hour12: true })}` : ""}`}
          </span>
          <div className={s.actions}>
            <V2Button look="primary" icon={<I.Globe size={14} />} onClick={() => onGrab(lastPage ?? `https://${site}/`)}>
              Grab again
            </V2Button>
            <V2Button icon={<I.Folder size={14} />} onClick={folderOf}>
              Open folder
            </V2Button>
            <V2Button icon={<I.Delete size={14} />} onClick={removeFromList}>
              Remove from list
            </V2Button>
          </div>
        </div>
      </div>
      <div className={s.bar}>
        <Field className={s.filter} contentBefore={<I.Filter size={14} />} value={text} placeholder="Filter by name" aria-label="Filter by name" onChange={(_, d) => setText(d.value)} />
        <div className={s.formats}>
          <Switcher label="Formats" value={format} onChange={setFormat} items={[{ value: "all", label: `All (${named.length})` }, ...present.map(([e, n]) => ({ value: e, label: `${e.toUpperCase()} (${n})` }))]} />
        </div>
        <Grow />
        {picked.size > 0 ? (
          <span className={s.pickBar}>
            {picked.size} picked
            <V2Button icon={<I.Delete size={14} />} onClick={removePicked}>
              Remove from list
            </V2Button>
            <V2Button look="subtle" onClick={() => setPicked(new Set())}>
              Select none
            </V2Button>
          </span>
        ) : (
          shown.length > 0 && (
            <V2Button look="subtle" onClick={() => setPicked(new Set(shown.map((f) => f.path)))}>
              Select all
            </V2Button>
          )
        )}
        <V2Button look="icon" label="Refresh" icon={<I.Refresh size={16} />} onClick={load} />
      </div>
      <div className={s.scroll}>
        {files === null ? (
          <Spinner size="small" />
        ) : total === 0 ? (
          <div className={s.none}>{page ? "Nothing saved from this page." : "Nothing saved from this site."}</div>
        ) : named.length === 0 ? (
          <div className={s.none}>No files match the filter.</div>
        ) : (
          <>
            {(format === "all" ? present.map(([t]) => t) : [format]).map((t) => {
              const group = shown.filter((f) => typeOf(f) === t);
              if (!group.length) return null;
              return (
                <section key={t} className={s.group} aria-label={t.toUpperCase()}>
                  {format === "all" && (
                    <div className={s.sectionHead}>
                      <span className={s.sectionTitle}>{t.toUpperCase()}</span>
                      <span className={s.sectionCount}>{group.length}</span>
                    </div>
                  )}
                  <div className={s.grid}>{group.map((f) => fileCard(f, shown.indexOf(f)))}</div>
                </section>
              );
            })}
            {shown.length === 0 && <div className={s.none}>Nothing matches the filter.</div>}
          </>
        )}
      </div>
      {preview !== null && items[preview] && (
        <PreviewDialog
          items={items}
          index={preview}
          setIndex={setPreview}
          canPreview={canPreview}
          actions={(item) => (
            <>
              {item.ext === "svg" && (
                <Button icon={<I.Paint />} onClick={() => { if (item.path) editSvg(item.path, item.name); setPreview(null); }}>
                  Edit SVG
                </Button>
              )}
              <Button icon={<I.Folder />} onClick={() => item.path && api.openFolder(item.path)}>
                Show in folder
              </Button>
              <Button appearance="primary" icon={<I.Open />} onClick={() => item.path && api.openPath(item.path)}>
                Open
              </Button>
            </>
          )}
          onClose={() => setPreview(null)}
        />
      )}
      {editing && (
        <Suspense fallback={null}>
          {/* 5.06: saved says so in a toast with Open folder, as on the SVG page (owner, 2026-12-20: no bars), and the
              new file shows at once (it showed only after Refresh). */}
          <Editor
            item={editing}
            site={site}
            page={editing.page}
            onClose={() => setEditing(null)}
            onSaved={(msg, folder) => {
              notify.success(msg, folder, { label: "Open folder", onClick: () => void api.openFolder(folder).catch(() => {}) });
              load();
              refreshSavedSites();
            }}
          />
        </Suspense>
      )}
      {menu && (
        <ExplorerMenu x={menu.x} y={menu.y} onClose={() => setMenu(null)}>
          <MenuItem icon={<I.Open />} secondaryContent="Enter" onClick={() => { api.openPath(menu.file.path); setMenu(null); }}>
            Open
          </MenuItem>
          <MenuItem icon={<I.Folder />} onClick={() => { api.openFolder(menu.file.path); setMenu(null); }}>
            Show in folder
          </MenuItem>
          <MenuItem icon={<I.Copy />} onClick={() => { api.copyFiles([menu.file.path]).then(() => copiedFiles(1)).catch(() => {}); setMenu(null); }}>
            Copy
          </MenuItem>
        </ExplorerMenu>
      )}
    </>
  );
}

// ------------------------------------------------------------------ the section

export function SiteGrabber({
  view,
  titleSlot,
  state,
  handed,
  svgGrab,
  onStarted,
  auto,
  paste,
  onOpenSite,
  onOpenDownloader,
  onOpenTorrent,
  onSvgs,
  onBack,
  onClearSvgs,
  onCover,
  fresh,
}: {
  /** T-6: a new number = open an empty Grab a new page. */
  fresh?: number;
  /** The page link field, folded into an icon in a narrow window, is open and covers the title bar (#105). */
  onCover?: (on: boolean) => void;
  view: string;
  /** Where the page link field goes (the title bar); null while another view is shown. */
  titleSlot: HTMLElement | null;
  state: AppState;
  handed: HandedLinks | null;
  auto?: { url: string; nonce: number } | null;
  /** Ctrl+V on this page: the link goes into the page link field (not grabbed yet). */
  paste?: { url: string; nonce: number; more?: boolean } | null;
  /** The owner's link rule: a file / video link or a torrent typed here opens on its own page. */
  onOpenDownloader: (url: string, route: "file" | "video") => void;
  onOpenTorrent: (url: string) => void;
  svgGrab: SvgGrab | null;
  onStarted: (id: string) => void;
  onOpenSite: (site: string) => void;
  onSvgs: (grab: SvgGrab) => void;
  onBack: () => void;
  /** SVGs page "Clear": drop this SVG grab (Figma 175036-9904). */
  onClearSvgs: () => void;
}) {
  const s = useStyles();
  const p = usePageStyles();
  const [grabAgain, setGrabAgain] = useState<{ url: string; nonce: number } | null>(null);
  // The grab page stays mounted while the SVG page or a saved site is open, so Back finds everything as it was.
  const grabPage = (
    <div className={mergeClasses(s.page, view !== "links" && s.hidden)}>
      {view === "links" && <GrabProgress tasks={state.tasks} />}
      <GrabberPage titleSlot={view === "links" ? titleSlot : null} state={state} handed={handed} auto={grabAgain && (!auto || grabAgain.nonce > auto.nonce) ? grabAgain : auto} onStarted={onStarted} onSvgs={onSvgs} onSaved={refreshSavedSites} onCover={onCover} paste={paste} onOpenDownloader={onOpenDownloader} onOpenTorrent={onOpenTorrent} fresh={fresh} />
    </div>
  );
  let other: React.ReactNode = null;
  if (view === "svgs")
    other = (
      <div className={s.page}>
        <Suspense fallback={null}>
          <SvgGrabberPage grab={svgGrab} titleSlot={titleSlot} onBack={onBack} onClear={onClearSvgs} />
        </Suspense>
      </div>
    );
  else if (view === "gifs")
    other = (
      <div className={s.page}>
        <GifsPage tasks={state.tasks} downloadDir={state.settings.downloadDir} />
      </div>
    );
  else if (view !== "links")
    other = (
      <div className={s.page}>
        <GrabProgress tasks={state.tasks} />
        <SavedSiteView
          // T-4: "site/page" is one page of the site.
          site={view.split("/")[0]}
          page={view.includes("/") ? view.slice(view.indexOf("/") + 1) : undefined}
          onGrab={(url) => {
            setGrabAgain({ url, nonce: Date.now() });
            onOpenSite("links");
          }}
          onSvgs={onSvgs}
          onRemoved={() => onOpenSite(view.includes("/") ? view.split("/")[0] : "links")}
        />
      </div>
    );
  return (
    <>
      {grabPage}
      {other}
    </>
  );
}
