// The v2 sidebar (Figma "Sidebar", WinDM components: (design reference)):
// no card; from the top: logo + "WinDM" + sidebar button (no back / forward, owner V2_UI_CHANGES §6); search; the three
// sections with colored tiles; the section's lists (30 px rows, accent bar on the picked list); Error log (count),
// Scheduler and Settings at the bottom. Fluent Nav / NavItem (restyled in controls.ts), SearchBox; Hugeicons.
import { createContext, useContext, useEffect, useId, useState } from "react";
import { AnimatePresence, LayoutGroup, motion } from "motion/react";
import { Button, Image, makeStyles, mergeClasses, Nav, NavItem, Text, tokens, Tooltip } from "@fluentui/react-components";
// The owner's glossy section icons (docs/plans/section-icons/final), loaded as files so their gradient ids never clash.
import downloaderIcon from "./ui/icons/sections/downloader.svg";
import torrentsIcon from "./ui/icons/sections/torrents.svg";
import siteIcon from "./ui/icons/sections/site-grabber.svg";
import { I } from "./icons";
import { setSound, soundOn } from "./sound";
import { c } from "./theme";
import { SearchBox, type SearchGroup } from "./search";

export type Section = "downloader" | "torrents" | "site";

// Section icons: full-color glossy icons at 20 px, no tile (owner's pick, 2026-11-29).
export const sections: { id: Section; label: string; icon: string }[] = [
  { id: "downloader", label: "Downloader", icon: downloaderIcon },
  { id: "torrents", label: "Torrents", icon: torrentsIcon },
  { id: "site", label: "Site grabber", icon: siteIcon },
];

const useStyles = makeStyles({
  root: { display: "flex", flexDirection: "column", gap: "8px", minHeight: 0, height: "100%", boxSizing: "border-box", padding: "8px 8px 8px" }, // top 8: the logo row lines up with the page title row (owner, #113)
  top: { display: "flex", alignItems: "center", gap: "2px", height: "36px", flexShrink: 0 },
  brand: { display: "flex", alignItems: "center", gap: "4px", paddingLeft: "6px", flex: 1, minWidth: 0, alignSelf: "stretch" },
  appName: { fontSize: "13px", lineHeight: "18px", fontWeight: tokens.fontWeightSemibold },
  sectionIcon: { width: "20px", height: "20px", display: "block", flexShrink: 0, pointerEvents: "none", userSelect: "none" },
  // sections: no accent bar (Figma), semibold when picked
  section: {},
  // sliding highlight behind the picked item: white 5 %, 8 px corners; lists also carry the 3 × 14 accent bar
  picked: { position: "absolute", inset: 0, zIndex: -1, borderRadius: "8px", backgroundColor: c.hover, pointerEvents: "none" },
  pickedBar: { "::before": { content: '""', position: "absolute", left: 0, top: "8px", width: "3px", height: "14px", borderRadius: "2px", backgroundColor: tokens.colorBrandBackground } },
  search: { width: "100%", flexShrink: 0 },
  // Motion test build: lists in a group like animate-ui.com's sidebar (apps/v2/components/layout/animated-nav.tsx):
  // a 1 px line, a grey bar that follows the pointer, a white bar on the picked item, the label nudged 3 px and white.
  treeLine: { position: "absolute", top: "-1px", bottom: "-1px", left: "9px", width: "1px", backgroundColor: c.divider, pointerEvents: "none" },
  treeBar: { position: "absolute", top: "50%", left: "8px", height: "56%", width: "3px", translate: "0 -50%", borderRadius: "9999px", pointerEvents: "none" },
  treeActive: { zIndex: 2, backgroundColor: c.text },
  treeHover: { zIndex: 1, backgroundColor: c.text3 },
  treeLabel: { color: c.navText, transitionProperty: "color", transitionDuration: tokens.durationNormal },
  treeLabelOn: { color: c.text },
  // T-4: a page under its saved site, set in one step.
  treeSub: { paddingLeft: "14px", boxSizing: "border-box" },
  lists: { flex: 1, minHeight: 0, overflowY: "auto", overflowX: "hidden", display: "flex", flexDirection: "column", marginRight: "-4px", paddingRight: "4px" },
  groupHead: {
    justifyContent: "flex-start",
    gap: "4px",
    minWidth: 0,
    height: "auto",
    minHeight: 0,
    padding: "6px 10px 4px", // owner (FEEDBACK #48): less space above "Downloads" / "Queues" / "Status"
    color: c.text3,
    fontSize: "12px",
    lineHeight: "16px",
    fontWeight: tokens.fontWeightRegular,
    flexShrink: 0,
    ":hover": { color: c.text },
    ":hover:active": { color: c.text },
  },
  chevron: { display: "flex", transitionProperty: "transform", transitionDuration: tokens.durationFast, transitionTimingFunction: tokens.curveEasyEase },
  chevronClosed: { transform: "rotate(-90deg)" },
  item: { display: "flex", alignItems: "center", gap: "8px", minWidth: 0, width: "100%" },
  itemText: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  count: { color: c.text3, fontSize: "12px", lineHeight: "16px", fontWeight: tokens.fontWeightRegular },
  divider: { height: "1px", backgroundColor: c.divider, margin: "6px", flexShrink: 0 },
  // Settings (owner, 2026-11-29): the line runs the full width of the page items, not short with side gaps.
  dividerFull: { marginLeft: 0, marginRight: 0 },
});

/** Shows / hides the sidebar (in the sidebar, or the title bar when it's hidden). */
export function SidebarButton({ open, onClick }: { open: boolean; onClick: () => void }) {
  return (
    <Tooltip content={open ? "Hide sidebar" : "Show sidebar"} relationship="label" withArrow>
      <Button appearance="subtle" icon={<I.Sidebar />} onClick={onClick} aria-pressed={open} />
    </Tooltip>
  );
}

/** Sounds on / off (Cuelume), right after the sidebar button (owner, motion test build). */
export function SoundButton() {
  const [on, setOn] = useState(soundOn);
  useEffect(() => {
    const sync = () => setOn(soundOn());
    window.addEventListener("storage", sync);
    window.addEventListener("windm-sound", sync);
    return () => {
      window.removeEventListener("storage", sync);
      window.removeEventListener("windm-sound", sync);
    };
  }, []);
  return (
    <Tooltip content={on ? "Mute sounds" : "Turn sounds on"} relationship="label" withArrow>
      <Button
        appearance="subtle"
        icon={on ? <I.Sound /> : <I.Muted />}
        aria-pressed={!on}
        aria-label={on ? "Mute sounds" : "Turn sounds on"}
        // Off: the toggle sounds as it's pressed, then it's quiet. On: sound.ts plays the toggle once it can be heard.
        data-cuelume-toggle=""
        onClick={() => {
          setSound(!on);
          setOn(!on);
        }}
      />
    </Tooltip>
  );
}

export function Brand() {
  const s = useStyles();
  return (
    <div className={s.brand} data-tauri-drag-region>
      <Image src="/logo.png" width={16} height={16} alt="" />
      <Text className={s.appName} data-tauri-drag-region>
        WinDM
      </Text>
    </div>
  );
}

/** The three sections, each with its glossy icon. */
function SectionList({ section, onPick }: { section: Section | null; onPick: (s: Section) => void }) {
  const s = useStyles();
  return (
    <SideNav label="Sections" bar={false} value={section ?? ""} onSelect={(v) => onPick(v as Section)}>
      {sections.map((x) => (
        <NavItem
          key={x.id}
          value={x.id}
          className={s.section}
          icon={
            <img className={s.sectionIcon} src={x.icon} width={20} height={20} alt="" draggable={false} />
          }
        >
          <Picked value={x.id} />
          {x.label}
        </NavItem>
      ))}
    </SideNav>
  );
}

// Reference springs (animated-nav.tsx): the bars, and the label nudge.
const barTransition = { type: "spring", stiffness: 500, damping: 35 } as const;
const labelTransition = { type: "spring", stiffness: 200, damping: 20 } as const;

/** True inside a SideGroup: its items get the tree look. */
const TreeCtx = createContext(false);
/** Which tree item the pointer is on, for the whole sidebar (one grey bar slides between lists). */
const HoverCtx = createContext<{ hovered: string | null; setHovered: (id: string | null) => void }>({ hovered: null, setHovered: () => {} });

/** Shares the hover bar across the sidebar's lists (put once around them). */
export function SideHover({ children }: { children: React.ReactNode }) {
  const [hovered, setHovered] = useState<string | null>(null);
  return (
    <LayoutGroup id={useId()}>
      <HoverCtx.Provider value={{ hovered, setHovered }}>{children}</HoverCtx.Provider>
    </LayoutGroup>
  );
}

/** A list of sidebar items (Fluent Nav): one is picked at a time. */
// The picked item's highlight (and its accent bar) slides from item to item within one list (Motion, owner §10).
const PickedCtx = createContext<{ value: string; id: string; bar: boolean }>({ value: "", id: "", bar: true });

/** The sliding highlight inside the picked NavItem. */
function Picked({ value }: { value: string }) {
  const s = useStyles();
  const p = useContext(PickedCtx);
  if (p.value !== value) return null;
  return <motion.span layoutId={p.id} className={mergeClasses(s.picked, p.bar && s.pickedBar)} transition={{ type: "spring", bounce: 0.12, duration: 0.32 }} />;
}

export function SideNav({ value, onSelect, label, children, bar = true }: { value: string; onSelect: (v: string) => void; label: string; children: React.ReactNode; bar?: boolean }) {
  const id = useId();
  return (
    <Nav aria-label={label} selectedValue={value} onNavItemSelect={(_, d) => onSelect(String(d.value))} style={{ display: "flex", flexDirection: "column", gap: "2px" }}>
      <PickedCtx.Provider value={{ value, id, bar }}>{children}</PickedCtx.Provider>
    </Nav>
  );
}

/** `sub`: an item under the one above it (T-4: a saved site's pages), set in one step. */
export function SideItem({ value, icon, label, count, sub }: { value: string; icon?: JSX.Element; label: string; count?: number | string; sub?: boolean }) {
  const s = useStyles();
  const tree = useContext(TreeCtx);
  const picked = useContext(PickedCtx);
  const hover = useContext(HoverCtx);
  if (tree) {
    const id = `${picked.id}:${value}`;
    const active = picked.value === value;
    const hovered = hover.hovered === id;
    return (
      <NavItem
        value={value}
        data-tree=""
        onPointerEnter={(e) => e.pointerType === "mouse" && hover.setHovered(id)}
        onPointerLeave={() => hover.setHovered(null)}
      >
        <span className={s.treeLine} />
        <AnimatePresence initial={false}>
          {active && <motion.span layoutId={`${picked.id}-active`} className={mergeClasses(s.treeBar, s.treeActive)} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={barTransition} />}
        </AnimatePresence>
        <AnimatePresence initial={false}>
          {hovered && <motion.span layoutId="tree-hover" className={mergeClasses(s.treeBar, s.treeHover)} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={barTransition} />}
        </AnimatePresence>
        <motion.span className={mergeClasses(s.item, s.treeLabel, sub && s.treeSub, (active || hovered) && s.treeLabelOn)} animate={{ x: active || hovered ? 3 : 0 }} transition={labelTransition}>
          {icon && <span style={{ display: "flex", flexShrink: 0 }}>{icon}</span>}
          <span className={s.itemText}>{label}</span>
          {count !== undefined && <span className={s.count}>{count}</span>}
        </motion.span>
      </NavItem>
    );
  }
  return (
    <NavItem value={value} icon={icon}>
      <Picked value={value} />
      <span className={s.item}>
        <span className={s.itemText}>{label}</span>
        {count !== undefined && <span className={s.count}>{count}</span>}
      </span>
    </NavItem>
  );
}

/** A group of sidebar items with a heading that folds it open and closed (remembered). No box around it. */
export function SideGroup({ id, label, children }: { id: string; label: string; children: React.ReactNode }) {
  const s = useStyles();
  const key = `windm-group-${id}`;
  const [open, setOpen] = useState(() => {
    try {
      return localStorage.getItem(key) !== "closed";
    } catch {
      return true;
    }
  });
  const toggle = () => {
    setOpen(!open);
    try {
      localStorage.setItem(key, open ? "closed" : "open");
    } catch {
      /* only a convenience */
    }
  };
  return (
    <>
      <Button appearance="transparent" className={s.groupHead} aria-expanded={open} onClick={toggle} iconPosition="after" icon={<span className={mergeClasses(s.chevron, !open && s.chevronClosed)}><I.ChevronDown /></span>}>
        {label}
      </Button>
      {open && <TreeCtx.Provider value={true}>{children}</TreeCtx.Provider>}
    </>
  );
}

/** Items drawn like the sidebar's lists (animate-ui.com sidebar look: line, sliding bars) without a heading: the
 * Settings and Scheduler pop-ups' own lists (owner, v1.9.2 phase 3, FEEDBACK #92). */
export function SideTree({ children }: { children: React.ReactNode }) {
  return (
    <SideHover>
      <TreeCtx.Provider value={true}>{children}</TreeCtx.Provider>
    </SideHover>
  );
}

export function SideDivider({ full }: { full?: boolean }) {
  const s = useStyles();
  return <div className={mergeClasses(s.divider, full && s.dividerFull)} role="separator" />;
}

export function Sidebar({
  top,
  section,
  onSection,
  query,
  onQuery,
  searchPlaceholder,
  searchHere,
  searchGroups,
  onSearchPick,
  children,
  bottom,
  onSettings,
  onScheduler,
  onErrors,
  errorCount,
  errorsOpen,
}: {
  top: React.ReactNode;
  section: Section;
  onSection: (s: Section) => void;
  query: string;
  onQuery: (q: string) => void;
  searchPlaceholder: string;
  /** Matches on this page (count in the box), every page's matches (drop-down) and what a pick does (search.tsx). */
  searchHere: number | null;
  searchGroups: SearchGroup[];
  onSearchPick: (group: string, key: string) => void;
  children: React.ReactNode;
  bottom?: React.ReactNode;
  onSettings: () => void;
  onScheduler: () => void;
  onErrors: () => void;
  errorCount: number;
  errorsOpen: boolean;
}) {
  const s = useStyles();
  return (
    <nav className={s.root} aria-label="Sidebar">
      <div className={s.top} data-tauri-drag-region>
        {top}
      </div>
      <SearchBox className={s.search} placeholder={searchPlaceholder} value={query} onChange={onQuery} here={searchHere} groups={searchGroups} onPick={onSearchPick} />
      <SectionList section={errorsOpen ? null : section} onPick={onSection} />
      <div className={s.lists}>
        <SideHover>{children}</SideHover>
      </div>
      {bottom}
      <SideNav
        label="More"
        value={errorsOpen ? "errors" : ""}
        onSelect={(v) => (v === "errors" ? onErrors() : v === "scheduler" ? onScheduler() : onSettings())}
      >
        <SideItem value="errors" icon={<I.Failed />} label="Error log" count={errorCount || undefined} />
        <SideItem value="scheduler" icon={<I.Scheduler />} label="Scheduler" />
        <SideItem value="settings" icon={<I.Settings />} label="Settings" />
      </SideNav>
    </nav>
  );
}
