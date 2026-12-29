// Page grabber: list the files a web page links to — optionally also the pages
// it links to on the same site — filter them by format, preview them, and
// download the picked ones. Also shows the links the browser extension hands
// over ("Download all links" / "Download selected links").
// Owner (v1.2): search box and one button per format in a single row, Type
// column says the format ("PNG image", "PDF document"), bigger thumbnails,
// click a thumbnail to preview, no "At least" size box, no Download later.
// Built only from Fluent UI React v9 components.
import { sameNameRepeats } from "./samename";
import { IS_LINUX } from "./platform";
import { notify, useLinkNoteToast, type LinkNote } from "./ui/Toast";
import { batchDone, openBatch, rememberOnSuccess } from "./grabbatch";
import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { listen } from "@tauri-apps/api/event";
import { Body1, Button, Caption1, Input, makeStyles, mergeClasses, Table, TableBody, TableCell, TableCellLayout, TableHeader, TableHeaderCell, TableRow, TableSelectionCell, Text, tokens, Tooltip } from "@fluentui/react-components";
import { Spinner } from "./ui/Spinner";
import { DialogRoot, DialogShell } from "./ui/Dialog";
import { DialogTitle as AnimateDialogTitle } from "@/components/animate-ui/ui/dialog";
import { Checkbox } from "./ui/Toggles";
import { writeText } from "./clipboard";
import { api, AppState, formatBytes, GrabbedLink, hostOf, LINK_WORDS, normalizeUrl, pageFolder, pasteOneLink, rememberPage, windmPath } from "./api";
import { useExistsMany } from "./exists";
import { NameIcon } from "./fileicon";
import { pickFolder } from "./pages";
import { I } from "./icons";
import { Chips, useFolded, usePageStyles } from "./page";
import { motion } from "motion/react";
import { c, frost, frosted, PANEL_RADIUS, RADIUS } from "./theme";
import { Button as V2Button } from "./ui/Button";
import { Field } from "./ui/Field";
import { Switcher } from "./ui/Switcher";
import { Table as V2Table, type Column } from "./ui/Table";
import { Grow } from "./ui/Card";
import { FOOTER_BAND } from "./ui/Window";
import { Menu, MenuGroupHeader, MenuItemRadio, MenuList, MenuPopover, MenuSurface, MenuTrigger } from "./ui/Menu";
import type { SvgGrab } from "./svggrabber";

const THUMB = { w: 32, h: 22 }; // Figma 175036-9440

const useStyles = makeStyles({
  search: {
    display: "flex",
    alignItems: "center",
    gap: "12px",
    padding: "12px 16px",
    backgroundColor: "var(--windm-card)",
    border: "1px solid var(--windm-card-stroke)",
    borderRadius: tokens.borderRadiusLarge,
  },
  url: { flex: 1, minWidth: "200px" },
  depth: { minWidth: "250px" },
  filters: { display: "flex", gap: "6px", alignItems: "center", flexWrap: "wrap", margin: "12px 0 8px" },
  filterText: { width: "280px", marginRight: "6px" },
  card: {
    backgroundColor: "var(--windm-card)",
    border: "1px solid var(--windm-card-stroke)",
    borderRadius: tokens.borderRadiusLarge,
    overflow: "auto",
    maxHeight: "calc(100vh - 380px)",
    minHeight: "120px",
  },
  secondary: { color: "var(--windm-text-secondary)" },
  footer: { display: "flex", gap: "12px", alignItems: "end", flexWrap: "wrap", marginTop: "12px" },
  folder: { display: "flex", gap: "8px" },
  grow: { flex: 1, minWidth: "240px" },
  fill: { flex: 1, minWidth: 0 },
  empty: { padding: "24px", textAlign: "center", color: "var(--windm-text-secondary)" },
  thumbBtn: {
    padding: 0, margin: 0, font: "inherit", color: "inherit", appearance: "none",
    boxSizing: "border-box",
    width: `${THUMB.w}px`,
    height: `${THUMB.h}px`,
    flexShrink: 0,
    display: "flex",
    alignItems: "center",
    justifyContent: "center",
    borderRadius: "4px",
    border: "none",
    backgroundColor: c.field,
    overflow: "hidden",
    cursor: "zoom-in",
    transitionProperty: "transform, box-shadow",
    transitionDuration: tokens.durationFast,
    transitionTimingFunction: tokens.curveEasyEase,
    ":hover": { transform: "scale(1.08)", boxShadow: tokens.shadow8 },
    ":focus-visible": { outline: `2px solid ${tokens.colorStrokeFocus2}` },
  },
  noPreview: { cursor: "default", ":hover": { transform: "none", boxShadow: "none" } },
  thumb: { width: "100%", height: "100%", objectFit: "cover", display: "block" },
  svgThumb: { width: "100%", height: "100%", objectFit: "contain", display: "block", padding: "2px", boxSizing: "border-box" },
  previewSurface: { maxWidth: "min(1100px, 92vw)", width: "100%" },
  previewBox: {
    display: "flex",
    alignItems: "center",
    justifyContent: "center",
    // 5.22: one fixed height (pictures centred in it), so Previous / Next stay in place from picture to picture.
    height: "68vh",
    minHeight: "300px",
    borderRadius: tokens.borderRadiusLarge,
    backgroundColor: "var(--windm-card-secondary)",
    border: "1px solid var(--windm-card-stroke)",
    overflow: "hidden",
  },
  previewMedia: { maxWidth: "100%", maxHeight: "68vh", display: "block", objectFit: "contain" },
  // SVGs have no fixed size: show them large.
  previewSvg: { width: "min(520px, 90%)", height: "min(52vh, 520px)", display: "block", objectFit: "contain" },
  previewFrame: { width: "100%", height: "68vh", border: "none", backgroundColor: "#fff" },
  previewTitle: { display: "flex", alignItems: "center", gap: "8px", minWidth: 0 },
  ellipsis: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
});

/** "PNG image", "PDF document", "MP4 video"… */
const nouns: Record<string, string> = {
  video: "video",
  music: "audio",
  documents: "document",
  compressed: "archive",
  programs: "program",
  images: "image",
  other: "file",
};
const formatName = (l: GrabbedLink) => `${(l.ext || "file").toUpperCase()} ${nouns[l.category] ?? "file"}`;

/** What the WebView can show before downloading. */
export function previewKind(l: { ext: string }): "image" | "video" | "audio" | "pdf" | null {
  const e = l.ext;
  if (["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "avif", "ico"].includes(e)) return "image";
  // Linux extras (owner, 2026-12-27): no MP4 previews on Linux (WebKitGTK needs an H.264 decoder installed); WebM plays.
  if (IS_LINUX && (e === "mp4" || e === "m4v")) return null;
  if (["mp4", "webm", "m4v", "mov", "ogv"].includes(e)) return "video";
  if (["mp3", "m4a", "aac", "ogg", "opus", "wav", "flac"].includes(e)) return "audio";
  if (e === "pdf") return "pdf";
  return null;
}

/** The thumbnail: the picture itself (SVG too), a video frame, or the Windows file-type icon. */
function Thumb({ link, onOpen }: { link: GrabbedLink; onOpen: () => void }) {
  const s = useStyles();
  const [failed, setFailed] = useState(false);
  const kind = previewKind(link);
  let inner;
  if (kind === "image" && !failed) inner = <img className={link.ext === "svg" ? s.svgThumb : s.thumb} src={link.url} alt="" loading="lazy" onError={() => setFailed(true)} />;
  else if (kind === "video" && !failed) inner = <video className={s.thumb} src={`${link.url}#t=1`} preload="metadata" muted playsInline onError={() => setFailed(true)} />;
  else inner = <NameIcon name={link.name} category={link.category} size={14} />;
  return (
    <Tooltip content={kind ? "Preview" : "No preview for this type"} relationship="label" withArrow>
      <button
        type="button"
        className={kind ? s.thumbBtn : `${s.thumbBtn} ${s.noPreview}`}
        // The table picks a row on mouse-down; the preview button must not (launch review B2, #132).
        onMouseDown={(e) => e.stopPropagation()}
        onClick={(e) => {
          e.stopPropagation();
          if (kind) onOpen();
        }}
      >
        {inner}
      </button>
    </Tooltip>
  );
}

/** One thing the preview shows: a link on the web (`url`) or a file WinDM saved (`path`, read through read_media). */
export interface PreviewItem {
  name: string;
  ext: string;
  category: string;
  size: number | null;
  url?: string;
  path?: string;
  /** Where it's from, after the size: the link's site, or nothing for a saved file. */
  where?: string;
}

/** The address the WebView shows: the link itself, or a saved file as a data: URL. */
function usePreviewSrc(item: PreviewItem) {
  const [src, setSrc] = useState<string | null>(item.url ?? null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    setFailed(false);
    if (item.url) return setSrc(item.url);
    setSrc(null);
    let alive = true;
    if (item.path) api.readMedia(item.path).then((v) => alive && setSrc(v)).catch(() => alive && setFailed(true));
    return () => {
      alive = false;
    };
  }, [item.url, item.path]);
  return { src, failed, setFailed };
}

/** Big preview with previous / next (arrow keys too); `actions` are the buttons on the right (Download…). Used by
 * the grab page and, for saved files, the saved site page (owner, v1.8 test #76). */
/** 5.22: the files Previous / Next step through (those with a preview, and the one open). */
export function previewOrder(items: { ext: string }[], index: number, canPreview?: (i: number) => boolean) {
  return items.flatMap((it, i) => ((!!previewKind(it) && (canPreview?.(i) ?? true)) || i === index ? [i] : []));
}

export function PreviewDialog({ items, index, setIndex, actions, onClose, canPreview }: { items: PreviewItem[]; index: number; setIndex: (i: number) => void; actions: (item: PreviewItem) => React.ReactNode; onClose: () => void; canPreview?: (i: number) => boolean }) {
  const s = useStyles();
  const l = items[index];
  const kind = previewKind(l);
  const { src, failed, setFailed } = usePreviewSrc(l);
  // 5.22 (phase B): Previous / Next step only through files that have a preview, and the count is of those too: the
  // saved site said "1 of 10" while none of the other 9 could be shown, so Next did nothing. A button with nothing
  // left that way is turned off.
  const order = previewOrder(items, index, canPreview);
  const at = order.indexOf(index);
  const go = (d: number) => {
    const i = order[at + d];
    if (i !== undefined) setIndex(i);
  };
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === "ArrowLeft") go(-1);
      if (e.key === "ArrowRight") go(1);
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  });
  const key = l.url ?? l.path;
  return (
    // Animate UI's dialog (ui/Dialog DialogShell), owner v1.9.2 phase 3.
    <DialogRoot open onOpenChange={(o) => !o && onClose()}>
      <DialogShell className={mergeClasses(s.previewSurface, "sm:max-w-none")}>
        <div className="flex min-w-0 flex-col gap-3">
          <AnimateDialogTitle className="pr-8">
            <span className={s.previewTitle}>
              <NameIcon name={l.name} category={l.category} size={20} />
              <span className={s.ellipsis}>{l.name}</span>
            </span>
          </AnimateDialogTitle>
          <div>
            <Caption1 block className={s.secondary} style={{ marginBottom: 8 }}>
              {[formatName(l as GrabbedLink), l.size ? formatBytes(l.size) : "size unknown", l.where, `${at + 1} of ${order.length}`].filter(Boolean).join(" · ")}
            </Caption1>
            <div className={s.previewBox}>
              {failed || !kind ? (
                <span className={s.secondary}>No preview for this file</span>
              ) : !src ? (
                <Spinner size="small" />
              ) : (
                <>
                  {kind === "image" && <img key={key} className={l.ext === "svg" ? s.previewSvg : s.previewMedia} src={src} alt={l.name} onError={() => setFailed(true)} />}
                  {kind === "video" && <video key={key} className={s.previewMedia} src={src} controls autoPlay onError={() => setFailed(true)} />}
                  {kind === "audio" && <audio key={key} src={src} controls autoPlay style={{ width: "80%" }} />}
                  {kind === "pdf" && <iframe key={key} className={s.previewFrame} src={src} title={l.name} />}
                </>
              )}
            </div>
          </div>
          <div className="flex items-center gap-2">
            <Button icon={<I.Back />} disabled={at <= 0} onClick={() => go(-1)}>
              Previous
            </Button>
            <Button icon={<I.Forward />} iconPosition="after" disabled={at >= order.length - 1} onClick={() => go(1)}>
              Next
            </Button>
            <span style={{ flex: 1 }} />
            {actions(l)}
          </div>
        </div>
      </DialogShell>
    </DialogRoot>
  );
}

const depths = ["This page only", "This page + pages it links to", "Two levels deep"];

export interface HandedLinks {
  page: string;
  links: { url: string; name: string }[];
}

// Figma 175019-6428 (empty) / 175036-9440 (results with Clear page); values in docs/plans/phase-6.md.
const useGrabStyles = makeStyles({
  // The title bar controls (FEEDBACK #105: a box of their own, so they can fold and open as one).
  controls: { flex: 1, minWidth: 0, display: "flex", alignItems: "center", gap: "10px", alignSelf: "stretch" },
  // Phase B (owner, 2026-12-28): the field fills the bar with a page too, as on the Downloader, so no empty gap is
  // left between "…" and the speed pill.
  link: { flex: 1, minWidth: "120px" },
  // The buttons keep their width in a narrow window; only the link field gets narrower (5.23: Clear page was cut and
  // How deep squeezed to 16 px while the field still had room to give).
  grab: { minWidth: "80px", flexShrink: 0 },
  keep: { flexShrink: 0 },
  drag: { flex: 1, alignSelf: "stretch", minWidth: "8px" },
  depthMenu: { width: "250px" },
  menuHead: { fontSize: "12px", lineHeight: "16px", color: c.text3, padding: "6px 10px 4px", height: "auto", fontWeight: tokens.fontWeightRegular },
  // empty state
  empty: { flex: 1, display: "flex", flexDirection: "column", alignItems: "center", justifyContent: "center", gap: "10px", textAlign: "center", padding: "24px" },
  emptyTile: { width: "48px", height: "48px", borderRadius: "12px", backgroundColor: "#127A73", color: "#FFFFFF", display: "flex", alignItems: "center", justifyContent: "center" },
  emptyTitle: { fontSize: "15px", lineHeight: "20px", fontWeight: tokens.fontWeightSemibold, color: c.text },
  emptyText: { fontSize: "13px", lineHeight: "18px", color: c.text2, maxWidth: "440px" },
  emptyNote: { fontSize: "12px", lineHeight: "16px", color: c.text3 },
  // site header
  site: { display: "flex", alignItems: "center", gap: "16px", padding: "14px 16px 10px", flexShrink: 0, minWidth: 0 },
  shot: { position: "relative", width: "176px", height: "99px", flexShrink: 0, borderRadius: "8px", overflow: "hidden", backgroundColor: c.field, display: "flex", alignItems: "center", justifyContent: "center", color: c.text3 },
  shotImg: { width: "100%", height: "100%", objectFit: "cover", objectPosition: "top", display: "block" },
  full: {
    position: "absolute",
    right: "6px",
    bottom: "6px",
    width: "28px",
    height: "28px",
    padding: 0,
    border: "none",
    borderRadius: "8px",
    backgroundColor: "rgba(0, 0, 0, 0.55)",
    color: "#FFFFFF",
    display: "flex",
    alignItems: "center",
    justifyContent: "center",
    cursor: "pointer",
    ":hover": { backgroundColor: "rgba(0, 0, 0, 0.7)" },
    ":focus-visible": { outline: `2px solid ${tokens.colorStrokeFocus2}` },
  },
  siteInfo: { flex: 1, display: "flex", flexDirection: "column", gap: "4px", minWidth: 0 },
  siteName: { fontSize: "18px", lineHeight: "24px", fontWeight: tokens.fontWeightSemibold, color: c.text, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  siteLine: { fontSize: "12px", lineHeight: "16px", color: c.text3, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", minWidth: 0 },
  siteActions: { display: "flex", gap: "6px", flexWrap: "wrap", paddingTop: "6px" },
  // filter bar + table
  filterBar: { display: "flex", alignItems: "center", gap: "10px", padding: "4px 16px 6px", flexShrink: 0, flexWrap: "wrap" },
  filter: { width: "220px" },
  tableArea: { flex: 1, minHeight: 0, display: "flex", flexDirection: "column", padding: "0 8px" },
  check: { "& .fui-Checkbox__indicator": { margin: 0 } },
  passive: { pointerEvents: "none" },
  nameCell: { display: "flex", alignItems: "center", gap: "10px", minWidth: 0 },
  ell: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", minWidth: 0 },
  none: { padding: "48px 0", textAlign: "center", color: c.text2 },
  grabbing: { display: "flex", flexDirection: "column", alignItems: "center", gap: "12px", marginTop: "24px" },
  // footer
  footer: { display: "flex", alignItems: "center", gap: "8px", padding: "10px 16px", backgroundColor: c.infoPanel, borderTop: `1px solid ${c.divider}`, flexShrink: 0, flexWrap: "wrap" },
  count: { fontSize: "13px", lineHeight: "18px", color: c.text2 },
  saveTo: { width: "340px", maxWidth: "100%", minWidth: "160px", flexShrink: 1 },
  // the page picture, full view over the page (Figma 175023-6836)
  viewerFoot: FOOTER_BAND,
  viewer: { ...frost, width: "1100px", maxWidth: "calc(100vw - 48px)", padding: 0, borderRadius: "12px", overflow: "hidden", display: "flex", flexDirection: "column", boxShadow: "0 14px 28px rgba(0, 0, 0, 0.4)" },
  overlayHead: { display: "flex", alignItems: "center", gap: "8px", padding: "10px 10px 10px 16px", borderBottom: `1px solid ${c.divider}`, flexShrink: 0 },
  overlayTitle: { fontSize: "15px", lineHeight: "20px", fontWeight: tokens.fontWeightSemibold, color: c.text, whiteSpace: "nowrap" },
  overlayBody: { height: "560px", maxHeight: "calc(100vh - 140px)", overflowY: "auto", overflowX: "hidden", padding: "16px 20px" },
  overlayImg: { display: "block", width: "100%" },
});

/** The grabbed page's picture: made with Edge without a window (nothing is saved). */
function usePageShot(page: string | null) {
  const [shot, setShot] = useState<{ page: string; src?: string; error?: string } | null>(null);
  useEffect(() => {
    if (!page) return setShot(null);
    let live = true;
    setShot({ page });
    api
      .pageShot(page)
      .then((src) => live && setShot({ page, src }))
      .catch((e) => live && setShot({ page, error: String(e) }));
    return () => {
      live = false;
    };
  }, [page]);
  return shot;
}

export function GrabberPage({
  titleSlot,
  state,
  handed,
  onStarted,
  auto,
  onSvgs,
  onSaved,
  onCover,
  paste,
  onOpenDownloader,
  onOpenTorrent,
  fresh,
}: {
  /** T-6: changes when the sidebar's Site grabber or Grab a new page is clicked: the page starts empty. */
  fresh?: number;
  onOpenDownloader?: (url: string, route: "file" | "video") => void;
  onOpenTorrent?: (url: string) => void;
  onCover?: (on: boolean) => void;
  /** Ctrl+V on this page (1.03): the link goes into the page link field, like the Downloader's. */
  paste?: { url: string; nonce: number; more?: boolean } | null;
  titleSlot: HTMLElement | null;
  state: AppState;
  handed: HandedLinks | null;
  onStarted: (id: string) => void;
  auto?: { url: string; nonce: number } | null;
  onSvgs: (grab: SvgGrab) => void;
  onSaved: () => void;
}) {
  const s = useStyles();
  const g = useGrabStyles();
  const p = usePageStyles();
  const [url, setUrl] = useState("");
  const [page, setPage] = useState<string | null>(null);
  const [grabbedAt, setGrabbedAt] = useState(0);
  const [depth, setDepth] = useState(0);
  const [busy, setBusy] = useState<string | null>(null);
  // The owner's link rule (2026-12-27): a link that isn't a web page (a file, a video, a torrent) or isn't a link is
  // said in a pop-up at the bottom (useLinkNoteToast), with a button to its page; S-3's "one link at a time" too. Never
  // in the Error log.
  const [note, setNote] = useState<LinkNote>(null);
  // Errors are toasts like everything else (owner, 2026-12-20: no bar at the top); the full text is one click away.
  const failed = (title: string, e: unknown) => notify.error(title, String(e), { label: "Copy details", onClick: () => void writeText(String(e)).catch(() => {}) });
  const [links, setLinks] = useState<GrabbedLink[]>([]);
  const [pages, setPages] = useState(0);
  // 5.08: "Pages checked: N, files found: M" while a grab that follows links runs; how it ended (Stop, the limit).
  const [progress, setProgress] = useState<{ pages: number; files: number } | null>(null);
  const [ended, setEnded] = useState<string | null>(null);
  useEffect(() => {
    const un = listen<{ pages: number; files: number }>("grab-progress", (e) => setProgress(e.payload));
    return () => void un.then((f) => f());
  }, []);
  const [format, setFormat] = useState("all");
  const [text, setText] = useState("");
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [directory, setDirectory] = useState("");
  const [preview, setPreview] = useState<number | null>(null);
  const [bigPage, setBigPage] = useState(false);
  const shot = usePageShot(page);
  // Fix 11: only the newest grab's answer counts (a slower, older one arriving later is dropped).
  const grabRun = useRef(0);
  // Fix 10: a new page starts with an empty list, so the last page's files are never shown or saved under its name.
  // 5.03: a folder picked or typed in Save to is for that site only: another site starts with its own folder again.
  const startGrab = (next: string) => {
    if ((hostOf(next) ?? "") !== (hostOf(page ?? "") ?? "")) setDirectory("");
    setLinks([]);
    setPicked(new Set());
    setPages(0);
    setProgress(null);
    setEnded(null);
    return ++grabRun.current;
  };

  const show = (found: GrabbedLink[]) => {
    setLinks(found);
    // Everything except images starts ticked.
    setPicked(new Set(found.filter((l) => l.category !== "images").map((l) => l.url)));
    setFormat("all");
    setGrabbedAt(Date.now());
  };

  // Links from the browser extension ("Download all links").
  useEffect(() => {
    if (!handed) return;
    setUrl(handed.page);
    setPage(handed.page);
    setBusy("grab");
    const run = startGrab(handed.page);
    api
      .describeLinks(handed.links.map((l) => l.url))
      .then((found) => run === grabRun.current && show(found))
      .catch((e) => run === grabRun.current && failed("Couldn't read these links", e))
      .finally(() => run === grabRun.current && setBusy(null));
  }, [handed]);

  // A website link pasted or copied anywhere in WinDM: grab it right away.
  useEffect(() => {
    if (!auto) return;
    setUrl(auto.url);
    setNote(null);
    // Already known to be a page (the Downloader's box, the browser's Grab page, Grab again): no second question.
    find(auto.url, false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [auto?.nonce]);

  const find = async (address = url, check = true) => {
    const target = normalizeUrl(address.trim());
    if (!target) return;
    setUrl(target);
    setNote(null);
    if (check) {
      const r = await api.linkRoute(target);
      if (!r.link) return setNote({ text: LINK_WORDS.notALink });
      const route = r.route;
      if (route === "torrent" && onOpenTorrent)
        return setNote({ text: LINK_WORDS.torrentNotAPage, label: "Open in Torrents", run: () => (setUrl(""), setNote(null), onOpenTorrent(target)) });
      if ((route === "file" || route === "video") && onOpenDownloader)
        return setNote({ text: LINK_WORDS.notAPage, label: "Open in Downloader", run: () => (setUrl(""), setNote(null), onOpenDownloader(target, route)) });
    }
    // 1.07: a link that isn't a web address (grabber.rs says so) never becomes the page: no "0 files found" page and
    // no page picture (its failure was a second Error log entry) behind the message.
    let web = true;
    try {
      new URL(target);
    } catch {
      web = false;
    }
    setPage(web ? target : null);
    setBusy("grab");
    const run = startGrab(target);
    try {
      const r = await api.grabPage(target, depth);
      if (run !== grabRun.current) return;
      setPages(r.pages);
      // 5.08: say where it stopped (WinDM reads at most 100 pages or 2000 files).
      setEnded(r.stopped ? "stopped" : r.capped ? (r.pages >= 100 ? "stopped at 100 pages" : "stopped at 2000 files") : null);
      show(r.links);
    } catch (e) {
      if (run !== grabRun.current) return;
      failed("Couldn't open this page", e);
      setLinks([]);
      // 5.11: a page that couldn't be read shows only the error, never "0 files found" and Save buttons behind it:
      // no answer, a broken own proxy (Part B), and (owner, 2026-12-27 evening) a 404 / 403 answer too.
      setPage(null);
    } finally {
      if (run === grabRun.current) setBusy(null);
    }
  };

  const savePage = async (fmt: "html" | "pdf" | "png") => {
    if (!page) return;
    setBusy(fmt);
    try {
      const path = await api.savePage(page, fmt);
      // Owner (#129, Q12): a toast "Saved · Open folder" (T-4: files go to WinDM\Site grabber\<site>\<page>).
      notify.success("Saved", path.split(/[\\/]/).pop(), { label: "Open folder", onClick: () => void api.openFolder(path).catch(() => {}) });
      rememberPage(page);
      onSaved();
    } catch (e) {
      failed(`Couldn't save the page as ${fmt.toUpperCase()}`, e);
    } finally {
      setBusy(null);
    }
  };
  const grabSvgs = async () => {
    if (!page) return;
    setBusy("svgs");
    try {
      const grab = (await api.grabSvgs(page)) as SvgGrab;
      // 5.02 (phase B): only finding SVGs saves nothing, so it isn't the saved site's Grab again page.
      onSaved();
      onSvgs(grab);
    } catch (e) {
      failed("Couldn't find SVGs on this page", e);
    } finally {
      setBusy(null);
    }
  };

  // One chip per format found, most common first.
  const present = useMemo(() => {
    const count = new Map<string, number>();
    for (const l of links) count.set(l.ext || "file", (count.get(l.ext || "file") ?? 0) + 1);
    return [...count.entries()].sort((a, b) => b[1] - a[1]);
  }, [links]);
  const shown = useMemo(() => {
    const q = text.trim().toLowerCase();
    return links.filter((l) => (format === "all" || (l.ext || "file") === format) && (!q || l.name.toLowerCase().includes(q) || l.url.toLowerCase().includes(q)));
  }, [links, format, text]);
  const chosen = shown.filter((l) => picked.has(l.url));
  // A filter only narrows the view: Download takes everything picked, on every filter (owner, v1.8 test #73).
  const pickedAll = links.filter((l) => picked.has(l.url));
  const allChecked = shown.length > 0 && chosen.length === shown.length ? true : chosen.length > 0 ? "mixed" : false;
  const site = hostOf(page ?? "") ?? "";

  const toggle = (u: string) => {
    const next = new Set(picked);
    if (next.has(u)) next.delete(u);
    else next.add(u);
    setPicked(next);
  };

  const exists = useExistsMany(state.settings);
  const download = async (list: GrabbedLink[]) => {
    let first: string | null = null;
    // 5.13: a Save to folder WinDM can't save in started every download, and each one failed; say why first instead.
    const problem = directory ? await api.saveToProblem(directory).catch((e) => String(e)) : null;
    if (problem) return failed("Couldn't download to this folder", problem);
    // Owner: link grabber files go to Downloads\WinDM\Link Grabber\<site> unless another folder is picked.
    // T-4: the grabbed page's own folder (Site grabber\<site>\<page>), so another page of the site never clashes.
    const dir = directory || (await api.grabFolder("Link Grabber", site || hostOf(list[0]?.url ?? "") || "other", page ?? undefined));
    // Names already in the folder: one question for all (owner, 2026-11-28 late; Settings › When a file already exists).
    const found = await Promise.all(list.map((l) => api.fileExists(l.url, undefined, dir).catch(() => null)));
    // Fix 5: links with the same name are all kept (photo.png, photo (1).png). The second one stands for "photo (1).png",
    // the name the first Download gave it, so Overwrite on a repeat replaces that file instead of adding photo (3).png.
    const names: (string | undefined)[] = [];
    for (const [k, n] of sameNameRepeats(found)) {
      found[k] = await api.fileExists(list[k].url, undefined, dir, undefined, n).catch(() => null);
      names[k] = found[k]?.name;
    }
    const choice = await exists.decide(found.flatMap((f) => (f ? [f] : [])), list.length);
    if (choice === null) return;
    let added = 0;
    // Item 1: several files = one batch with one "Download complete" pop-up and one sound (grabbatch.ts); one file
    // keeps its own.
    const batch = list.length > 1 ? openBatch(dir) : null;
    let ended: { count: number; dir: string } | null = null;
    let ok = false;
    try {
      for (const [k, l] of list.entries()) {
        const f = found[k];
        if (f && choice === "skip") continue;
        const overwrite = !!f && choice === "overwrite";
        // T-3: marked as the Site grabber's, so it never shows on the Downloader page.
        const t = await api.addTask({ url: l.url, directory: dir, start: true, overwrite, fileName: overwrite ? names[k] : undefined, grabber: true });
        first ??= t.id;
        batch?.add(t.id);
        rememberOnSuccess(t.id, page); // 5.02: Grab again's page only once this file downloaded fine
        added++;
      }
      ok = true;
    } finally {
      ended = batch?.seal() ?? null;
      if (!ok && ended && added > 0) batchDone(ended);
    }
    // Phase B: "N files downloading" first, so a batch that already ended shows "Download complete" on top of it.
    if (added > 0) notify.success(`${added} ${added === 1 ? "file" : "files"} downloading`, added === 1 ? "See it in the Site grabber." : "See them in the Site grabber.", { label: "Open folder", onClick: () => void api.openFolder(dir).catch(() => {}) });
    if (ended && added > 0) batchDone(ended);
    if (added === 0) return;
    onSaved();
    if (first && list.length === 1) onStarted(first);
  };

  const columns: Column<GrabbedLink>[] = [
    {
      id: "pick",
      title: (
        <Checkbox
          className={g.check}
          checked={allChecked}
          aria-label="Pick all"
          onChange={() => {
            const next = new Set(picked);
            shown.forEach((l) => (allChecked === true ? next.delete(l.url) : next.add(l.url)));
            setPicked(next);
          }}
        />
      ),
      width: 36,
      // The row click picks it (Table pick mode); the box only shows it.
      cell: (l) => <Checkbox className={mergeClasses(g.check, g.passive)} checked={picked.has(l.url)} aria-label={l.name} tabIndex={-1} />,
    },
    {
      id: "name",
      title: "Name",
      cell: (l) => (
        <span className={g.nameCell}>
          <Thumb link={l} onOpen={() => setPreview(shown.indexOf(l))} />
          <span className={g.ell}>{l.name}</span>
        </span>
      ),
    },
    { id: "size", title: "Size", width: 90, dim: true, cell: (l) => (l.size ? formatBytes(l.size) : "Unknown") },
    { id: "type", title: "Type", width: 120, dim: true, cell: (l) => <span className={g.ell}>{formatName(l)}</span> },
    { id: "site", title: "Site", width: 150, dim: true, cell: (l) => <span className={g.ell}>{hostOf(l.url)}</span> },
  ];

  const saveBtn = (fmt: "png" | "pdf" | "html", label: string, icon: JSX.Element) => (
    <V2Button icon={busy === fmt ? <Spinner size="extra-tiny" /> : icon} disabled={!!busy} onClick={() => savePage(fmt)}>
      {label}
    </V2Button>
  );

  // Figma 175036-9440: link field, Grab, Clear page (only with results), How deep — in the title bar.
  const clear = () => {
    // 5.10: a grab still running is dropped (its answer is ignored, like an older grab's in fix 11) and Grab works
    // again at once instead of turning until it ends. Saves and Grab SVGs keep running as before.
    grabRun.current++;
    if (busy === "grab") void api.stopGrab().catch(() => {}); // 5.08: no need to keep reading its pages
    setBusy((b) => (b === "grab" ? null : b));
    setUrl("");
    setPage(null);
    setLinks([]);
    setPicked(new Set());
    setText("");
    setBigPage(false);
    setDirectory(""); // 5.03
  };
  // T-6 (owner, 2026-12-29): Site grabber and Grab a new page always open an empty Grab a new page (the last grab
  // stayed). Its downloads keep going; their progress line stays.
  useEffect(() => {
    if (fresh) {
      clear();
      setNote(null);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fresh]);
  // Narrow window (owner, FEEDBACK #105): like the Downloader's link field, the page link field and Grab fold into a
  // globe icon; the icon opens them across the title bar; Enter, Esc or clicking away folds them again.
  const [open, setOpen] = useState(false);
  const folded = useFolded(titleSlot, page ? 400 : 280, open);
  // After a refused link the box stays open with the focus in it (owner, 2026-12-28: Ctrl+A then picked the table).
  useLinkNoteToast(note, setNote, () => {
    setOpen(true);
    setTimeout(() => document.querySelector<HTMLInputElement>('input[placeholder="Paste a page link"]')?.focus(), 0);
  });
  useEffect(() => {
    if (!folded) setOpen(false);
  }, [folded]);
  useEffect(() => {
    onCover?.(folded && open && !!titleSlot);
    return () => onCover?.(false);
  }, [folded, open, titleSlot, onCover]);
  useEffect(() => {
    if (!paste) return;
    setUrl(paste.url);
    setNote(paste.more ? { text: LINK_WORDS.oneLink } : null);
    if (folded) setOpen(true);
    setTimeout(() => (document.querySelector('input[placeholder="Paste a page link"]') as HTMLInputElement | null)?.focus(), 50);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [paste?.nonce]);
  const controls = folded && !open ? (
    <>
      <V2Button look="icon" label="Paste a page link" icon={<I.Globe size={14} />} onClick={() => setOpen(true)} />
      <div className={g.drag} data-tauri-drag-region />
    </>
  ) : (
    <motion.div
      className={g.controls}
      onBlur={(e) => {
        if (open && !e.currentTarget.contains(e.relatedTarget as Node | null) && !(e.relatedTarget as HTMLElement | null)?.closest("[role=menu]")) setOpen(false);
      }}
      initial={folded ? { clipPath: "inset(0 100% 0 0 round 8px)", opacity: 0.4 } : false}
      animate={folded ? { clipPath: "inset(0 0% 0 0 round 8px)", opacity: 1 } : undefined}
      transition={{ type: "spring", stiffness: 520, damping: 44 }}
    >
      <Field
        autoFocus={open}
        className={g.link}
        value={url}
        placeholder="Paste a page link"
        contentBefore={<I.Globe size={14} />}
        onPaste={(e) => pasteOneLink(e, setUrl) && setNote({ text: LINK_WORDS.oneLink })}
        onChange={(_, d) => {
          setUrl(d.value);
          setNote(null);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" && url.trim()) {
            e.preventDefault();
            find();
            setOpen(false);
          } else if (e.key === "Escape" && open) {
            e.preventDefault();
            setOpen(false);
          }
        }}
      />
      <V2Button look="primary" className={g.grab} icon={busy === "grab" ? <Spinner size="extra-tiny" /> : <I.Globe size={14} />} disabled={!url.trim() || busy === "grab"} onClick={() => find()}>
        Grab
      </V2Button>
      {page && (
        <V2Button className={g.keep} icon={<I.Close size={14} />} onClick={clear}>
          Clear page
        </V2Button>
      )}
      <Menu checkedValues={{ depth: [String(depth)] }} onCheckedValueChange={(_, d) => setDepth(Number(d.checkedItems[0] ?? 0))}>
        <MenuTrigger disableButtonEnhancement>
          <V2Button look="icon" className={g.keep} label={`How deep: ${depths[depth]}`} icon={<I.More size={16} />} />
        </MenuTrigger>
        <MenuSurface className={g.depthMenu}>
          <MenuList>
            <MenuGroupHeader className={g.menuHead}>Find files on</MenuGroupHeader>
            {depths.map((label, i) => (
              <MenuItemRadio key={i} name="depth" value={String(i)}>
                {label}
              </MenuItemRadio>
            ))}
          </MenuList>
        </MenuSurface>
      </Menu>
    </motion.div>
  );

  return (
    <>
      {exists.dialog}
      {titleSlot && createPortal(controls, titleSlot)}


      {!page ? (
        <div className={g.empty}>
          <span className={g.emptyTile}>
            <I.Globe size={28} />
          </span>
          <span className={g.emptyTitle}>Grab files from a page</span>
          <span className={g.emptyText}>Paste a page link and press Grab to list its files, save the page as a picture, PDF or HTML, or grab its SVGs.</span>
          <span className={g.emptyNote}>Pages that need a login aren't supported.</span>
        </div>
      ) : (
        <>
          <div className={g.site}>
            <div className={g.shot}>
              {shot?.src ? <img className={g.shotImg} src={shot.src} alt="" /> : shot?.error ? <I.Site size={28} /> : <Spinner size="tiny" />}
              {shot?.src && (
                <button type="button" className={g.full} aria-label="Open the page picture" title="Open the page picture" onClick={() => setBigPage(true)}>
                  <I.Maximize size={14} />
                </button>
              )}
            </div>
            <div className={g.siteInfo}>
              <span className={g.siteName}>{site.replace(/^www\./, "")}</span>
              <span className={g.siteLine}>
                {[page, busy === "grab" ? (progress && depth > 0 ? `Pages checked: ${progress.pages}, files found: ${progress.files}` : "finding files…") : `${links.length} ${links.length === 1 ? "file" : "files"} found${pages > 1 ? ` on ${pages} pages` : ""}`, busy !== "grab" && ended].filter(Boolean).join(" · ")}
              </span>
              <div className={g.siteActions}>
                {saveBtn("png", "Save as PNG", <I.Image size={14} />)}
                {saveBtn("pdf", "Save as PDF", <I.Pdf size={14} />)}
                {saveBtn("html", "Save as HTML", <I.Html size={14} />)}
                <V2Button look="primary" icon={busy === "svgs" ? <Spinner size="extra-tiny" /> : <I.Code size={14} />} disabled={!!busy} onClick={grabSvgs}>
                  Grab SVGs
                </V2Button>
              </div>
            </div>
          </div>

          <div className={g.filterBar}>
            <Field className={g.filter} contentBefore={<I.Filter size={14} />} value={text} placeholder="Filter by name" aria-label="Filter by name" onChange={(_, d) => setText(d.value)} />
            {links.length > 0 && (
              <Switcher label="Formats" value={format} onChange={setFormat} items={[{ value: "all", label: `All (${links.length})` }, ...present.map(([ext, n]) => ({ value: ext, label: `${ext.toUpperCase()} (${n})` }))]} />
            )}
          </div>

          <div className={g.tableArea}>
            {links.length === 0 ? (
              busy === "grab" ? (
                <div className={g.grabbing}>
                  <Spinner size="small" />
                  {/* 5.08: a grab that follows links can read up to 100 pages: Stop keeps the files found so far. */}
                  {depth > 0 && <V2Button onClick={() => void api.stopGrab().catch(() => {})}>Stop</V2Button>}
                </div>
              ) : (
                <div className={g.none}>This page doesn't link to any files.</div>
              )
            ) : (
              <V2Table
                label="Files found"
                columns={columns}
                rows={shown}
                rowId={(l) => l.url}
                selected={picked}
                onSelect={(sel) => setPicked(sel)}
                pick
                rowHeight={34}
                empty={<div className={g.none}>No files match the filter.</div>}
              />
            )}
          </div>

          {links.length > 0 && (
            <div className={g.footer} data-page-footer>
              <span className={g.count}>
                {links.length} files · {pickedAll.length} picked
              </span>
              <Grow />
              <Field
                className={g.saveTo}
                contentBefore={<I.Folder size={14} />}
                value={directory}
                // The real folder (owner, 2026-11-29: it said "Downloads\…" when the download folder was elsewhere).
                placeholder={windmPath(state.settings.downloadDir, "Site grabber", site.replace(/^www\./, "") || "site", pageFolder(page ?? ""))}
                aria-label="Save to"
                onChange={(_, d) => setDirectory(d.value)}
              />
              <V2Button
                onClick={async () => {
                  const d = await pickFolder(directory || state.settings.downloadDir);
                  if (d) setDirectory(d);
                }}
              >
                Browse
              </V2Button>
              <V2Button look="primary" icon={<I.Download size={14} />} disabled={pickedAll.length === 0} onClick={() => download(pickedAll)}>
                Download {pickedAll.length || ""}
              </V2Button>
            </div>
          )}
        </>
      )}

      {bigPage && shot?.src && (
        // Figma 175023-7143: page picture viewer, a centered dialog.
        <DialogRoot open onOpenChange={(o) => !o && setBigPage(false)}>
          <DialogShell className={mergeClasses(g.viewer, "sm:max-w-none")} aria-label="Page picture" showCloseButton={false}>
            <div className={g.overlayHead}>
              <span className={g.overlayTitle}>Page picture · {site.replace(/^www\./, "")}</span>
              <span className={g.siteLine}>Scroll to see the whole page</span>
              <Grow />
              <V2Button look="icon" label="Close" icon={<I.Close size={16} />} onClick={() => setBigPage(false)} />
            </div>
            <div className={g.overlayBody}>
              <img className={g.overlayImg} src={shot.src} alt={`Picture of ${site}`} />
            </div>
            {/* Owner's decision 7 (2026-11-28, Figma 92:20704): the saves in the grey footer band like every dialog,
                Close on the left; Save as HTML too (v1.8 test #72). */}
            <div className={g.viewerFoot}>
              <V2Button look="subtle" onClick={() => setBigPage(false)}>
                Close
              </V2Button>
              <Grow />
              <V2Button icon={<I.Html size={14} />} disabled={!!busy} onClick={() => savePage("html")}>
                Save as HTML
              </V2Button>
              <V2Button icon={<I.Pdf size={14} />} disabled={!!busy} onClick={() => savePage("pdf")}>
                Save as PDF
              </V2Button>
              <V2Button look="primary" icon={<I.Image size={14} />} disabled={!!busy} onClick={() => savePage("png")}>
                Save as PNG
              </V2Button>
            </div>
          </DialogShell>
        </DialogRoot>
      )}
      {preview !== null && shown[preview] && (
        <PreviewDialog
          items={shown.map((l) => ({ ...l, where: hostOf(l.url) }))}
          index={preview}
          setIndex={setPreview}
          actions={(item) => (
            <Button appearance="primary" icon={<I.Download />} onClick={() => download(shown.filter((l) => l.url === item.url))}>
              Download
            </Button>
          )}
          onClose={() => setPreview(null)}
        />
      )}
    </>
  );
}
