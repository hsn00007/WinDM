// SVG grabber (owner, v1.3): the extension collects every SVG on a page
// (inline icons, .svg images, icon sprites, CSS backgrounds) and WinDM shows
// them here: a gallery to search, pick and save, and an editor for colors,
// size, stroke and padding, with SVG / PNG / WebP export and copy as code,
// data URI or React. Saved in Downloads\SVG Grabber\<site>\.
// Built only from Fluent UI React v9 components.
import { IS_LINUX } from "./platform";
import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { Body1, Body1Strong, Caption1, Divider, Field, makeStyles, mergeClasses, SpinButton, ToggleButton, tokens } from "@fluentui/react-components";
import { DialogRoot, DialogShell } from "./ui/Dialog";
import { Checkbox } from "./ui/Toggles";
import { writeText } from "./clipboard";
import { notify } from "./ui/Toast";
import { api, formatBytes, hostOf, rememberPage } from "./api";
import { useExistsMany } from "./exists";
import { c, frost } from "./theme";
import { I } from "./icons";
import { Button as V2Button } from "./ui/Button";
import { ColorField, Field as V2Field, LabelledField } from "./ui/Field";
import { Menu, MenuDivider, MenuGroupHeader, MenuItem, MenuItemRadio, MenuSurface, MenuTrigger } from "./ui/Menu";
import { Switcher } from "./ui/Switcher";
import { Grow } from "./ui/Card";
import { FOOTER_BAND } from "./ui/Window";
import { applyEdit, colorsOf, currentColorOf, dataUri, rasterize, reactComponent, sizeOf, SvgEdit, svgSrc, toHex } from "./svgtools";

export interface SvgGrab {
  page: string;
  title: string;
  items: { name: string; svg: string; source: string }[];
  at: number;
}

type Bg = "dark" | "light" | "checker";

const useStyles = makeStyles({
  bar: { display: "flex", gap: "8px", alignItems: "center", flexWrap: "wrap", margin: "4px 0 12px" },
  filter: { width: "260px" },
  grow: { flex: 1 },
  secondary: { color: "var(--windm-text-secondary)" },
  grid: { display: "grid", gridTemplateColumns: "repeat(auto-fill, minmax(140px, 1fr))", gap: "8px" },
  card: {
    position: "relative",
    display: "flex",
    flexDirection: "column",
    borderRadius: tokens.borderRadiusLarge,
    border: "1px solid var(--windm-card-stroke)",
    backgroundColor: "var(--windm-card)",
    overflow: "hidden",
    cursor: "pointer",
    transitionProperty: "transform, box-shadow",
    transitionDuration: tokens.durationFast,
    transitionTimingFunction: tokens.curveEasyEase,
    ":hover": { transform: "translateY(-2px)", boxShadow: tokens.shadow8 },
  },
  picked: { outline: `2px solid ${tokens.colorBrandStroke1}`, outlineOffset: "-1px" },
  check: { position: "absolute", top: "2px", left: "2px", zIndex: 1 },
  thumb: { height: "104px", display: "flex", alignItems: "center", justifyContent: "center", padding: "14px", boxSizing: "border-box" },
  thumbImg: { maxWidth: "100%", maxHeight: "100%", width: "64px", height: "64px", objectFit: "contain" },
  meta: { padding: "6px 10px 8px", display: "flex", flexDirection: "column", minWidth: 0, borderTop: "1px solid var(--windm-divider)" },
  ellipsis: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  empty: { padding: "40px", textAlign: "center", color: "var(--windm-text-secondary)" },
  // editor
  surface: { maxWidth: "min(980px, 94vw)", width: "100%" },
  editor: { display: "grid", gridTemplateColumns: "minmax(0, 1fr) 320px", gap: "20px" },
  stage: { height: "420px", borderRadius: tokens.borderRadiusLarge, border: "1px solid var(--windm-card-stroke)", display: "flex", alignItems: "center", justifyContent: "center", overflow: "hidden" },
  stageImg: { maxWidth: "86%", maxHeight: "86%", width: "min(320px, 80%)", objectFit: "contain" },
  side: { display: "flex", flexDirection: "column", gap: "12px", maxHeight: "470px", overflowY: "auto", paddingRight: "4px" },
  swatches: { display: "flex", flexWrap: "wrap", gap: "6px" },
  swatch: { width: "28px", height: "28px", minWidth: "28px", padding: 0, borderRadius: "8px", border: "1px solid rgba(255, 255, 255, 0.12)" },
  row: { display: "flex", gap: "8px", alignItems: "end" },
  spin: { width: "100%" },
  pickerBox: { display: "flex", flexDirection: "column", gap: "8px", width: "220px" },
});

const bgStyle = (bg: Bg): React.CSSProperties =>
  bg === "light"
    ? { backgroundColor: "#ffffff" }
    : bg === "dark"
      ? { backgroundColor: "#1c1c1c" }
      : { backgroundColor: "#ffffff", backgroundImage: "conic-gradient(#e6e6e6 25%, #ffffff 0 50%, #e6e6e6 0 75%, #ffffff 0)", backgroundSize: "16px 16px" };

function BgSwitch({ bg, setBg }: { bg: Bg; setBg: (b: Bg) => void }) {
  return (
    <>
      {(["dark", "light", "checker"] as Bg[]).map((b) => (
        <ToggleButton key={b} checked={bg === b} appearance={bg === b ? "primary" : "secondary"} onClick={() => setBg(b)}>
          {b === "dark" ? "Dark" : b === "light" ? "Light" : "Checkered"}
        </ToggleButton>
      ))}
    </>
  );
}

const fileName = (name: string) => (name.toLowerCase().endsWith(".svg") ? name : `${name || "icon"}.svg`);

const CHECKER_DARK: React.CSSProperties = { backgroundColor: "#2B2B2B", backgroundImage: "conic-gradient(#3A3A3A 25%, #2B2B2B 0 50%, #3A3A3A 0 75%, #2B2B2B 0)", backgroundSize: "40px 40px" };
const EDITOR_BG: Record<Bg, React.CSSProperties> = { checker: CHECKER_DARK, light: { backgroundColor: "#FFFFFF" }, dark: { backgroundColor: "#1A1A1A" } };

const useEditorStyles = makeStyles({
  surface: { ...frost, width: "860px", maxWidth: "calc(100vw - 48px)", padding: 0, borderRadius: "12px", overflow: "hidden", display: "flex", flexDirection: "column", boxShadow: "0 14px 28px rgba(0, 0, 0, 0.4)" },
  head: { display: "flex", alignItems: "center", gap: "8px", padding: "10px 10px 10px 20px", borderBottom: `1px solid ${c.divider}` },
  title: { fontSize: "15px", lineHeight: "20px", fontWeight: tokens.fontWeightSemibold, color: c.text, whiteSpace: "nowrap", overflow: "hidden", textOverflow: "ellipsis", minWidth: 0 },
  sub: { fontSize: "12px", lineHeight: "16px", color: c.text3, whiteSpace: "nowrap" },
  // Figma 92:20760 (owner, round 4: compact, like Figma's properties panel, as tall as the preview): 860 wide,
  // body 12 20 20, columns 20 apart, stage 380 × 380.
  body: { display: "flex", gap: "20px", padding: "12px 20px 20px", alignItems: "flex-start", maxHeight: "calc(100vh - 160px)", overflowY: "auto" },
  left: { width: "380px", flexShrink: 0, display: "flex", flexDirection: "column", gap: "10px" },
  stage: { height: "380px", borderRadius: "8px", overflow: "hidden", display: "flex", alignItems: "center", justifyContent: "center" },
  stageImg: { width: "120px", height: "120px", objectFit: "contain" },
  options: { display: "flex", alignItems: "center", gap: "8px" },
  right: { flex: 1, minWidth: 0, display: "flex", flexDirection: "column" },
  // A panel section: 12 px above and below, 8 px inside, a line between sections.
  panel: { display: "flex", flexDirection: "column", gap: "8px", padding: "12px 0", ":not(:first-child)": { borderTop: `1px solid ${c.divider}` } },
  panelHead: { display: "flex", alignItems: "center", gap: "4px", minHeight: "16px" },
  panelRow: { display: "flex", alignItems: "center", gap: "8px" },
  half: { flex: 1, minWidth: 0 },
  // Colors: two per row; past three rows the list scrolls so the panel keeps the preview's height (owner).
  // minmax(0, 1fr): a plain 1fr never gets narrower than a field's own width (its hex box), so the second color went
  // past the edge in a narrow window or with wider fonts (5.04).
  colorGrid: { display: "grid", gridTemplateColumns: "repeat(2, minmax(0, 1fr))", gap: "8px", maxHeight: `${3 * 28 + 2 * 8}px`, overflowY: "auto" },
  colorField: { width: "100%" },
  lockOn: { backgroundColor: c.selected },
  section: { display: "flex", flexDirection: "column", gap: "8px", alignItems: "flex-start" },
  sectionTitle: { fontSize: "12px", lineHeight: "16px", fontWeight: tokens.fontWeightSemibold, color: c.text2 },
  swatches: { display: "flex", flexWrap: "wrap", gap: "6px", alignItems: "center" },
  pair: { display: "flex", gap: "12px" },
  spinField: { display: "flex", flexDirection: "column", gap: "4px" },
  spinLabel: { fontSize: "12px", lineHeight: "16px", color: c.text3 },
  spin: { width: "110px" },
  switch: { "& .fui-Switch__label": { fontSize: "13px", lineHeight: "18px", color: c.text2, paddingInlineStart: "10px" }, "& .fui-Switch__indicator": { margin: 0 } },
  buttons: { display: "flex", gap: "6px", flexWrap: "wrap", alignItems: "center" },
  scale: { width: "130px", minWidth: "130px" },
  // The grey footer band every dialog has (Figma "Footer": 14 20, 8 between buttons).
  foot: FOOTER_BAND,
});

/** `page` (T-4): the page's address or page folder name the SVG belongs to: it's saved in that page's folder. */
export function Editor({ item, site, page, onClose, onSaved }: { item: SvgGrab["items"][number]; site: string; page?: string; onClose: () => void; onSaved: (msg: string, folder: string) => void }) {
  const original = useMemo(() => sizeOf(item.svg), [item.svg]);
  const colors = useMemo(() => colorsOf(item.svg), [item.svg]);
  const [edit, setEdit] = useState<SvgEdit>({ colors: {} });
  const [keep, setKeep] = useState(true);
  const [bg, setBg] = useState<Bg>("checker");
  const [scale, setScale] = useState(2);
  const width = edit.width ?? original.width;
  const height = edit.height ?? original.height;
  const out = useMemo(() => applyEdit(item.svg, edit), [item.svg, edit]);
  const set = (p: Partial<SvgEdit>) => setEdit((e) => ({ ...e, ...p }));
  const base = fileName(item.name).replace(/\.svg$/i, "");

  const exists = useExistsMany();
  const save = async (files: { name: string; data: string; base64: boolean }[]) => {
    try {
      // A name already in the folder: File already exists first (owner, 2026-11-28 late).
      const found = await api.existingNames("SVG Grabber", site, files.map((f) => f.name), page);
      const choice = await exists.decide(found, files.length);
      if (choice === null) return;
      // 5.17: all skipped: nothing was saved (the main window says so), so no "saved" either.
      if (choice === "skip" && found.length >= files.length) return;
      // 5.06: the name the file got ("svg-1 (2).svg" when the others are kept), not the one asked for.
      const { folder, names } = await api.saveFiles("SVG Grabber", site, files, choice, page);
      onSaved(names.length === 1 ? `${names[0]} saved` : `${names.length} files saved`, folder);
    } catch (e) {
      notify.error("Couldn't save", String(e));
    }
  };
  const copy = (text: string) => writeText(text).catch((e) => notify.error("Couldn't copy", String(e))); // says "Copied" itself

  const e = useEditorStyles();
  // Figma 175024-7929: SVG editor dialog (values in docs/plans/phase-6.md).
  return (
    <DialogRoot open onOpenChange={(o) => !o && onClose()}>
      <DialogShell className={mergeClasses(e.surface, "sm:max-w-none")} showCloseButton={false}>
        {exists.dialog}
        <div className={e.head}>
          <span className={e.title}>{fileName(item.name)}</span>
          <span className={e.sub}>
            {item.source} · {formatBytes(new Blob([item.svg]).size)} · {site}
          </span>
          <Grow />
          <V2Button look="icon" label="Close" icon={<I.Close size={16} />} onClick={onClose} />
        </div>
        <div className={e.body}>
          <div className={e.left}>
            <div className={e.stage} style={EDITOR_BG[bg]}>
              <img className={e.stageImg} src={svgSrc(out)} alt={item.name} />
            </div>
            <div className={e.options}>
              <Switcher<Bg> label="Background" value={bg} onChange={setBg} items={[{ value: "checker", label: "Checker" }, { value: "light", label: "Light" }, { value: "dark", label: "Dark" }]} />
              <Grow />
              <span className={e.sub}>
                {width} × {height} px
              </span>
            </div>
          </div>
          <div className={e.right}>
            <div className={e.panel}>
              <div className={e.panelHead}>
                <span className={e.sectionTitle} style={{ flex: 1 }}>
                  Colors · {colors.length}
                </span>
                <V2Button look="icon" label="Back to original" disabled={Object.keys(edit.colors).length === 0} icon={<I.Refresh size={16} />} onClick={() => set({ colors: {} })} />
              </div>
              {colors.length === 0 ? (
                <span className={e.sub}>No colors to change.</span>
              ) : (
                <div className={e.colorGrid}>
                  {colors.map((col) => (
                    <ColorField
                      key={col}
                      className={e.colorField}
                      label={col === "currentColor" ? "currentColor (text color)" : col}
                      value={(edit.colors[col] ?? toHex(col, currentColorOf(item.svg))).toUpperCase()}
                      onChange={(hex) => set({ colors: { ...edit.colors, [col]: hex.toLowerCase() } })}
                    />
                  ))}
                </div>
              )}
            </div>
            <div className={e.panel}>
              <div className={e.panelHead}>
                <span className={e.sectionTitle}>Size</span>
              </div>
              <div className={e.panelRow}>
                <LabelledField
                  className={e.half}
                  label="W"
                  value={width}
                  min={1}
                  max={4096}
                  onChange={(w) => w && set(keep ? { width: w, height: Math.max(1, Math.round((w * original.height) / original.width)) } : { width: w })}
                />
                <LabelledField
                  className={e.half}
                  label="H"
                  value={height}
                  min={1}
                  max={4096}
                  onChange={(h) => h && set(keep ? { height: h, width: Math.max(1, Math.round((h * original.width) / original.height)) } : { height: h })}
                />
                {/* Owner (round 4): a lock-aspect-ratio icon button instead of the switch. */}
                <V2Button look="icon" className={mergeClasses(keep && e.lockOn)} label={keep ? "Aspect ratio locked" : "Lock aspect ratio"} aria-pressed={keep} icon={<I.Link size={16} />} onClick={() => setKeep(!keep)} />
              </div>
            </div>
            <div className={e.panel}>
              <div className={e.panelHead}>
                <span className={e.sectionTitle}>Stroke and padding</span>
              </div>
              <div className={e.panelRow}>
                <LabelledField className={e.half} label="Stroke" placeholder="As it is" value={edit.strokeWidth ?? null} min={0} max={64} step={0.5} onChange={(v) => set({ strokeWidth: v })} />
                <LabelledField className={e.half} label="Padding" unit="px" value={edit.padding ?? 0} min={0} max={512} onChange={(v) => set({ padding: v ?? 0 })} />
              </div>
              <Checkbox label="Optimize (smaller file, same look)" checked={!!edit.optimize} onChange={(_, d) => set({ optimize: !!d.checked })} />
            </div>
          </div>
        </div>
        {/* Owner (round 4, Figma 92:20760 + menus 100:21690): Reset · … · Copy as ▾ · Save as picture ▾ · Save SVG. */}
        <div className={e.foot}>
          <V2Button look="subtle" onClick={() => setEdit({ colors: {} })}>
            Reset
          </V2Button>
          <Grow />
          <Menu>
            <MenuTrigger>
              <V2Button icon={<I.Copy size={14} />}>
                Copy as
                <I.ChevronDown size={12} />
              </V2Button>
            </MenuTrigger>
            <MenuSurface>
              <MenuItem onClick={() => copy(out)}>SVG code</MenuItem>
              <MenuItem onClick={() => copy(dataUri(out))}>Data URI</MenuItem>
              <MenuItem onClick={() => copy(reactComponent(out, base))}>React component</MenuItem>
            </MenuSurface>
          </Menu>
          <Menu checkedValues={{ scale: [String(scale)] }} onCheckedValueChange={(_, d) => d.checkedItems[0] && setScale(Number(d.checkedItems[0]))}>
            <MenuTrigger>
              <V2Button icon={<I.Image size={14} />}>
                Save as picture
                <I.ChevronDown size={12} />
              </V2Button>
            </MenuTrigger>
            <MenuSurface>
              <MenuGroupHeader>Size</MenuGroupHeader>
              {[1, 2, 4, 8].map((n) => (
                <MenuItemRadio key={n} name="scale" value={String(n)}>
                  {`${n}x (${width * n} × ${height * n})`}
                </MenuItemRadio>
              ))}
              <MenuDivider />
              {/* Linux extras (owner, 2026-12-27): no Save as WebP on Linux (WebKitGTK has no WebP encoder, fix 28). */}
              {(IS_LINUX ? (["image/png"] as const) : (["image/png", "image/webp"] as const)).map((type) => (
                <MenuItem
                  key={type}
                  onClick={async () => {
                    try {
                      const data = await rasterize(out, width * scale, height * scale, type);
                      await save([{ name: `${base}@${scale}x.${type === "image/png" ? "png" : "webp"}`, data, base64: true }]);
                    } catch (err) {
                      notify.error("Couldn't make the picture", String(err));
                    }
                  }}
                >
                  {type === "image/png" ? "Save as PNG" : "Save as WebP"}
                </MenuItem>
              ))}
            </MenuSurface>
          </Menu>
          <V2Button look="primary" icon={<I.Download size={14} />} onClick={() => save([{ name: `${base}.svg`, data: out, base64: false }])}>
            Save SVG
          </V2Button>
        </div>
      </DialogShell>
    </DialogRoot>
  );
}

// Figma 175036-9904: SVGs gallery; Back (to the site) and Clear in the title bar (owner, V2_UI_CHANGES §7).
const useGalleryStyles = makeStyles({
  page: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0 },
  back: { display: "flex", alignItems: "center", gap: "10px", minWidth: 0 },
  title: { fontSize: "15px", lineHeight: "20px", fontWeight: tokens.fontWeightSemibold, color: c.text, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", minWidth: 0 },
  drag: { flex: 1, alignSelf: "stretch", minWidth: "8px" },
  toolbar: { display: "flex", alignItems: "center", gap: "10px", padding: "10px 16px 6px", flexShrink: 0, flexWrap: "wrap" },
  filter: { width: "220px" },
  scroll: { flex: 1, minHeight: 0, overflowY: "auto", overflowX: "hidden" },
  grid: { display: "flex", flexWrap: "wrap", gap: "12px", padding: "6px 16px 16px" },
  tile: {
    position: "relative",
    width: "136px",
    display: "flex",
    flexDirection: "column",
    borderRadius: "10px",
    backgroundColor: c.field,
    overflow: "hidden",
    cursor: "pointer",
    boxSizing: "border-box",
    border: "2px solid transparent",
    ":hover": { backgroundColor: c.hover },
    ":focus-visible": { outline: `2px solid ${tokens.colorStrokeFocus2}` },
  },
  tileOn: { backgroundColor: c.selected, border: `2px solid ${tokens.colorBrandBackground}`, ":hover": { backgroundColor: c.selected } },
  preview: { height: "96px", display: "flex", alignItems: "center", justifyContent: "center", flexShrink: 0 },
  previewImg: { width: "40px", height: "40px", objectFit: "contain" },
  pick: { position: "absolute", top: "8px", left: "8px", zIndex: 1, "& .fui-Checkbox__indicator": { margin: 0, backgroundColor: "rgba(0, 0, 0, 0.3)" } },
  label: { display: "flex", alignItems: "center", gap: "4px", padding: "6px 6px 8px 10px", minWidth: 0 },
  text: { flex: 1, display: "flex", flexDirection: "column", gap: "1px", minWidth: 0, fontSize: "12px", lineHeight: "16px" },
  name: { color: c.text, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  info: { color: c.text3, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  empty: { flex: 1, display: "flex", flexDirection: "column", alignItems: "center", justifyContent: "center", gap: "8px", padding: "48px 24px", textAlign: "center" },
  emptyTitle: { fontSize: "14px", lineHeight: "20px", fontWeight: tokens.fontWeightSemibold, color: c.text },
  emptyText: { fontSize: "13px", lineHeight: "18px", color: c.text2, maxWidth: "420px" },
  folderBtn: { backgroundColor: c.button },
});

const PREVIEW_BG: Record<Bg, React.CSSProperties> = {
  dark: { backgroundColor: "#1A1A1A" },
  light: { backgroundColor: "#FFFFFF" },
  checker: { backgroundColor: "#FFFFFF", backgroundImage: "conic-gradient(#E6E6E6 25%, #FFFFFF 0 50%, #E6E6E6 0 75%, #FFFFFF 0)", backgroundSize: "16px 16px" },
};

export function SvgGrabberPage({ grab, titleSlot, onBack, onClear }: { grab: SvgGrab | null; titleSlot?: HTMLElement | null; onBack?: () => void; onClear?: () => void }) {
  const s = useStyles();
  const g = useGalleryStyles();
  const [text, setText] = useState("");
  // S-40 (owner, 2026-12-27 evening): the page opens on the checker (black icons and icons without a color of their
  // own were nearly invisible on Dark); only the tiles' background, the files stay as they are.
  const [bg, setBg] = useState<Bg>("checker");
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [open, setOpen] = useState<number | null>(null);
  // Saved: a toast with Open folder (owner, 2026-12-20: no bar at the top).
  const setSaved = (v: { msg: string; folder: string } | null) =>
    v && notify.success(v.msg, v.folder, { label: "Open folder", onClick: () => void api.openFolder(v.folder).catch(() => {}) });
  const exists = useExistsMany();
  useEffect(() => {
    setPicked(new Set());
  }, [grab?.at]);

  const site = (grab && hostOf(grab.page)?.replace(/^www\./, "")) || "page";
  const head = titleSlot
    ? createPortal(
        <>
          <span className={g.back}>
            {onBack && <V2Button look="icon" label={grab ? `Back to ${site}` : "Back"} icon={<I.Back size={16} />} onClick={onBack} />}
            <span className={g.title}>{grab ? `SVGs · ${site}` : "SVGs"}</span>
          </span>
          <span className={g.drag} data-tauri-drag-region />
          {grab && onClear && (
            <V2Button icon={<I.Close size={14} />} onClick={onClear}>
              Clear
            </V2Button>
          )}
        </>,
        titleSlot,
      )
    : null;

  if (!grab || grab.items.length === 0)
    return (
      <div className={g.page}>
        {head}
        <div className={g.empty}>
          <span className={g.emptyTitle}>No SVGs yet</span>
          <span className={g.emptyText}>Grab a page and click "Grab SVGs", or in Edge or Chrome open the WinDM extension on any page and click "Grab SVGs".</span>
        </div>
      </div>
    );

  const q = text.trim().toLowerCase();
  const shown = grab.items.map((it, i) => ({ it, i })).filter(({ it }) => !q || it.name.toLowerCase().includes(q));
  const saveFiles = async (indexes: number[]) => {
    const files = indexes.map((i) => ({ name: fileName(grab.items[i].name), data: grab.items[i].svg, base64: false }));
    // Names already in the folder: one question for all (owner, 2026-11-28 late).
    // T-4: into the grabbed page's own folder.
    const found = await api.existingNames("SVG Grabber", site, files.map((f) => f.name), grab.page);
    const choice = await exists.decide(found, files.length);
    if (choice === null) return;
    const { folder } = await api.saveFiles("SVG Grabber", site, files, choice, grab.page);
    rememberPage(grab.page);
    const n = choice === "skip" ? files.length - found.length : files.length;
    if (n > 0) setSaved({ msg: `${n} ${n === 1 ? "SVG" : "SVGs"} saved`, folder });
  };
  // 5.05: Select all / none work on the SVGs shown (as the file list's Pick all does); picks hidden by the filter stay.
  const all = shown.length > 0 && shown.every(({ i }) => picked.has(i));
  const toggle = (i: number) => {
    const n = new Set(picked);
    if (n.has(i)) n.delete(i);
    else n.add(i);
    setPicked(n);
  };

  return (
    <div className={g.page}>
      {head}
      {exists.dialog}
      <div className={g.toolbar}>
        <V2Field className={g.filter} contentBefore={<I.Filter size={14} />} value={text} placeholder="Filter by name" aria-label="Filter by name" onChange={(_, d) => setText(d.value)} />
        <Switcher<Bg> label="Background" value={bg} onChange={setBg} items={[{ value: "checker", label: "Checker" }, { value: "light", label: "Light" }, { value: "dark", label: "Dark" }]} />
        <Grow />
        <V2Button look="icon" className={g.folderBtn} label="Open folder" icon={<I.Folder size={14} />} onClick={async () => api.openFolder(await api.grabFolder("SVG Grabber", site, grab.page))} />
        <V2Button onClick={() => {
            const n = new Set(picked);
            shown.forEach(({ i }) => (all ? n.delete(i) : n.add(i)));
            setPicked(n);
          }}>{all ? "Select none" : "Select all"}</V2Button>
        <V2Button look="primary" icon={<I.Download size={14} />} disabled={picked.size === 0} onClick={() => saveFiles([...picked])}>
          Save {picked.size || ""}
        </V2Button>
      </div>
      <div className={g.scroll}>
        <div className={g.grid}>
          {shown.map(({ it, i }) => (
            <div key={i} className={mergeClasses(g.tile, picked.has(i) && g.tileOn)} role="button" tabIndex={0} aria-label={`Edit ${it.name}`} onClick={() => setOpen(i)} onKeyDown={(e) => e.key === "Enter" && setOpen(i)}>
              <Checkbox className={g.pick} checked={picked.has(i)} aria-label={`Pick ${it.name}`} onClick={(e) => e.stopPropagation()} onChange={() => toggle(i)} />
              <div className={g.preview} style={PREVIEW_BG[bg]}>
                <img className={g.previewImg} src={svgSrc(it.svg)} alt="" loading="lazy" />
              </div>
              <div className={g.label}>
                <span className={g.text}>
                  <span className={g.name}>{it.name}</span>
                  <span className={g.info}>
                    {it.source} · {formatBytes(new Blob([it.svg]).size)}
                  </span>
                </span>
                <span onClick={(e) => e.stopPropagation()}>
                  <V2Button look="icon" className={g.folderBtn} label="Copy SVG" icon={<I.Copy size={14} />} onClick={() => writeText(it.svg).catch(() => {})} />
                </span>
              </div>
            </div>
          ))}
        </div>
        {shown.length === 0 && <div className={s.empty}>No SVGs match the filter.</div>}
      </div>
      {open !== null && grab.items[open] && <Editor item={grab.items[open]} site={site} page={grab.page} onClose={() => setOpen(null)} onSaved={(msg, folder) => {
            rememberPage(grab.page);
            setSaved({ msg, folder });
          }} />}
    </div>
  );
}
