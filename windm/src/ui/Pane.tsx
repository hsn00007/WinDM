// v2 pop-up pane (Figma "§2 Settings" and "§5 Scheduler" frames): a frost pop-up with a header (title + close, a line
// under it), a 240 px list on the left (line on its right) and pages of rows on the right. Rows: title (13 px) and
// one grey line (12 px) on the left, the control on the right, a line between rows. Used by Settings and Scheduler.
import { makeStyles, mergeClasses, tokens } from "@fluentui/react-components";
import { AnimatePresence, motion } from "motion/react";
import { forwardRef, useEffect, useState } from "react";
import { useNarrower } from "../page";
import { ScrollFade } from "@animate-ui/react/primitives/effects/scroll-fade";
import type { ReactNode } from "react";
import { c, frost, size } from "../theme";
import { I } from "../icons";
import { Button } from "./Button";

const useStyles = makeStyles({
  pop: {
    ...frost,
    width: "940px",
    maxWidth: "100%",
    height: "620px",
    maxHeight: "100%",
    display: "grid",
    gridTemplateRows: "48px 1fr",
    borderRadius: size.panelRadius,
    overflow: "hidden",
    boxShadow: tokens.shadow64,
  },
  top: { display: "flex", alignItems: "center", gap: "4px", padding: "0 10px 0 16px", borderBottom: `1px solid ${c.divider}` },
  topNarrow: { paddingLeft: "8px" },
  title: { flex: 1, fontSize: "14px", lineHeight: "20px", fontWeight: tokens.fontWeightSemibold },
  body: { display: "grid", gridTemplateColumns: "240px minmax(0, 1fr)", minHeight: 0, position: "relative" },
  bodyNarrow: { gridTemplateColumns: "minmax(0, 1fr)" },
  // Narrow window (owner, FEEDBACK #107): one page at a time; the ☰ button opens the page list over the page, frosted
  // like the pop-up itself, the way the main sidebar opens in a narrow window. Picking a page or clicking the page closes it.
  navOver: {
    ...frost,
    position: "absolute",
    zIndex: 2,
    top: 0,
    left: 0,
    bottom: 0,
    width: "240px",
    maxWidth: "85%",
    boxSizing: "border-box",
    borderTopWidth: 0,
    borderBottomWidth: 0,
    borderLeftWidth: 0,
    borderRightColor: c.divider,
    boxShadow: tokens.shadow28,
  },
  nav: { padding: "8px", borderRight: `1px solid ${c.divider}`, display: "flex", flexDirection: "column", gap: "2px", minHeight: 0, overflowY: "auto" },
  content: { padding: "14px 16px 20px", overflowY: "auto", minWidth: 0 },
  pageTitle: { display: "block", fontSize: "20px", lineHeight: "28px", fontWeight: tokens.fontWeightSemibold, marginBottom: "6px" },
  pageTitleBack: { display: "flex", alignItems: "center", gap: "4px", marginLeft: "-6px" },
  // The words keep at least 220 px; when the controls don't fit beside them they go under them, at the right (owner,
  // 2026-11-29: "Use the slower limits on a schedule" was squeezed onto 4 lines).
  row: { display: "flex", flexWrap: "wrap", alignItems: "center", columnGap: "16px", rowGap: "6px", minHeight: "50px", padding: "6px 0", borderBottom: `1px solid ${c.divider}`, boxSizing: "border-box" },
  rowClick: { cursor: "default" },
  // Preview icon (final Settings design, frame 02 / 02b): a 28 px tile in the card's own fill; half strength when off.
  rowIcon: { width: "28px", height: "28px", borderRadius: "6px", display: "flex", alignItems: "center", justifyContent: "center", flexShrink: 0, backgroundColor: c.hover, color: c.text, transitionProperty: "opacity", transitionDuration: "150ms" },
  rowIconDim: { opacity: 0.45 },
  rowText: { flex: "1 1 220px", minWidth: 0, display: "flex", flexDirection: "column" },
  rowTitle: { fontSize: "13px", lineHeight: "18px", color: c.text },
  rowDesc: { fontSize: "12px", lineHeight: "16px", color: c.text3 },
  controls: { display: "flex", alignItems: "center", gap: "8px", flexShrink: 0, flexWrap: "wrap", justifyContent: "flex-end", marginLeft: "auto", fontSize: "12px", color: c.text2 },
  sub: { display: "block", fontSize: "12px", lineHeight: "16px", fontWeight: tokens.fontWeightSemibold, color: c.text2, padding: "16px 0 2px" },
  // Settings look (owner's Figma "Settings · General and Appearance", 2026-11-27): 900 × 640, a 32 px title bar with
  // the WinDM icon, a 220 px page list, pages of cards.
  popSettings: { width: "900px", height: "640px", gridTemplateRows: "32px 1fr", borderRadius: "12px" },
  topSettings: { gap: "8px", padding: "0 0 0 12px" },
  titleSettings: { fontSize: "12px", lineHeight: "16px", fontWeight: tokens.fontWeightRegular },
  closeSettings: { width: "46px", height: "32px", display: "flex", alignItems: "center", justifyContent: "center", border: "none", background: "transparent", color: c.text, cursor: "default", ":hover": { backgroundColor: c.hover } },
  bodySettings: { gridTemplateColumns: "220px minmax(0, 1fr)" },
  navSettings: { padding: "12px 8px" },
  contentSettings: { padding: "20px 24px 24px", display: "flex", flexDirection: "column", gap: "12px" },
  // Scheduler in the same look (owner's Figma "Scheduler (#169)", 45-14694): a 250 px queue list, page padding 16 / 20.
  bodyScheduler: { gridTemplateColumns: "250px minmax(0, 1fr)" },
  contentScheduler: { padding: "16px 20px 20px" },
  // A card of rows (Figma "Card"): white 5 %, 8 px corners, 16 px sides; rows 12 px top and bottom, a line between them.
  group: {
    backgroundColor: c.card,
    border: `1px solid ${c.strokeCard}`,
    borderRadius: "8px",
    padding: "0 16px",
    flexShrink: 0,
    "& > .windm-row": { minHeight: 0, padding: "12px 0" },
    "& > .windm-row:last-child": { borderBottomStyle: "none" },
    "& .windm-row-desc": { color: c.text2 },
  },
  scrollGroup: { flex: "1 1 0", minHeight: "160px", overflowY: "auto", position: "relative" },
  subSettings: { fontSize: "13px", lineHeight: "18px", color: c.text, padding: "4px 0 0" },
  noteSettings: { padding: 0 },
  note: { display: "block", fontSize: "12px", lineHeight: "16px", color: c.text3, padding: "12px 0" },
});

/** Below this window width the pop-up shows one page with a ☰ page list (FEEDBACK #107). */
const NARROW = 640;

/** `listName`: what the left list holds, for the ☰ button's name ("pages", "queues"). */
export function Pane({ title, onClose, nav, listName = "pages", look, children }: { title: string; onClose: () => void; nav: ReactNode; listName?: string; look?: "settings" | "scheduler"; children: ReactNode }) {
  const settingsLook = look === "settings" || look === "scheduler";
  const schedulerLook = look === "scheduler";
  const s = useStyles();
  const narrow = useNarrower(NARROW);
  const [navOpen, setNavOpen] = useState(false);
  useEffect(() => {
    if (!narrow) setNavOpen(false);
  }, [narrow]);
  return (
    <motion.div
      className={mergeClasses(s.pop, settingsLook && s.popSettings)}
      role="dialog"
      aria-modal="true"
      aria-label={title}
      tabIndex={-1}
      onKeyDown={(e) => {
        // 6.05 / 7.07: an open pop-up inside (drop-down, time picker, question) already closed itself on this Esc
        // (Radix marks the key handled, preventDefault): only it closes, not the whole pane.
        if (e.key !== "Escape" || e.defaultPrevented) return;
        if (navOpen) {
          e.stopPropagation();
          setNavOpen(false);
        } else {
          // Leave the field being typed in first, as a click on X does, so its save on leaving runs (7.06: a typed queue
          // name was lost; this close came before App.tsx's own Esc, which leaves the field too late).
          (document.activeElement as HTMLElement | null)?.blur?.();
          onClose();
        }
      }}
      initial={{ opacity: 0, scale: 0.98 }}
      animate={{ opacity: 1, scale: 1 }}
      transition={{ duration: 0.18, ease: "easeOut" }}
    >
      <div className={mergeClasses(s.top, settingsLook && s.topSettings, narrow && s.topNarrow)}>
        {narrow && <Button look="icon" label={`${navOpen ? "Hide" : "Show"} ${listName}`} icon={<I.Menu size={16} />} aria-expanded={navOpen} onClick={() => setNavOpen((o) => !o)} />}
        {settingsLook && !narrow && <img src="/logo.png" width={16} height={16} alt="" />}
        <span className={mergeClasses(s.title, settingsLook && s.titleSettings)}>{title}</span>
        {settingsLook ? (
          <button type="button" aria-label="Close" className={s.closeSettings} onClick={onClose}>
            <I.Close size={14} />
          </button>
        ) : (
          <Button look="icon" label="Close" icon={<I.Close size={16} />} onClick={onClose} />
        )}
      </div>
      <div className={mergeClasses(s.body, settingsLook && s.bodySettings, schedulerLook && s.bodyScheduler, narrow && s.bodyNarrow)}>
        {/* Long lists and pages fade out at the edge they scroll past: Animate UI's scroll fade
            (https://animate-ui.com/docs/primitives/animate-ui/scroll-fade), its demo's values (owner, v1.9.2 phase 3). */}
        {!narrow && (
          <ScrollFade className={mergeClasses(s.nav, settingsLook && s.navSettings)} size={40} shrink={0.03} blur={0}>
            {nav}
          </ScrollFade>
        )}
        <ScrollFade className={mergeClasses(s.content, settingsLook && s.contentSettings, schedulerLook && s.contentScheduler)} size={40} shrink={0.03} blur={0} onMouseDown={() => navOpen && setNavOpen(false)}>
          {children}
        </ScrollFade>
        <AnimatePresence>
          {narrow && navOpen && (
            <motion.div
              className={mergeClasses(s.nav, s.navOver)}
              // A picked page (or queue) closes the list; the empty space and the group headers don't.
              onClick={(e) => (e.target as HTMLElement).closest("[role=treeitem], [role=option], button, a") && setNavOpen(false)}
              initial={{ x: -24, opacity: 0 }}
              animate={{ x: 0, opacity: 1 }}
              exit={{ x: -24, opacity: 0, transition: { duration: 0.12 } }}
              transition={{ type: "spring", stiffness: 520, damping: 44 }}
            >
              {nav}
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    </motion.div>
  );
}

/** A page's title; `back` makes it a sub-page title with ‹ in front (Figma "Settings · Font" / "Video tools"). */
export function PageTitle({ children, back, action }: { children: ReactNode; back?: () => void; action?: ReactNode }) {
  const s = useStyles();
  if (!back) return <span className={s.pageTitle}>{children}</span>;
  return (
    <span className={mergeClasses(s.pageTitle, s.pageTitleBack)}>
      <Button look="icon" label="Back" icon={<I.Back size={18} />} onClick={back} />
      {children}
      {action && <span style={{ marginLeft: "auto" }}>{action}</span>}
    </span>
  );
}
export const Sub = ({ children, card }: { children: ReactNode; card?: boolean }) => {
  const s = useStyles();
  return <span className={mergeClasses(s.sub, card && s.subSettings)}>{children}</span>;
};
export const Note = ({ children, card }: { children: ReactNode; card?: boolean }) => {
  const s = useStyles();
  return <span className={mergeClasses(s.note, card && s.noteSettings)}>{children}</span>;
};
/** A card of rows (Settings). */
export const Group = ({ children }: { children: ReactNode }) => <div className={useStyles().group}>{children}</div>;

/** A card that fills the rest of the page and scrolls by itself (Settings › Font's long list). */
export const ScrollGroup = forwardRef<HTMLDivElement, { children: ReactNode; onScroll?: () => void; label: string }>(function ScrollGroup({ children, onScroll, label }, ref) {
  const s = useStyles();
  return (
    <div ref={ref} role="listbox" aria-label={label} className={mergeClasses(s.group, s.scrollGroup)} onScroll={onScroll}>
      {children}
    </div>
  );
});

/** `id`: the row's name for Settings search, which scrolls to it (data-setting). */
/** `icon`: a small preview in front of the words (Appearance's Motion / Top bar rows), dimmed with `dim` (switch off). */
export function Row({ title, desc, children, id, onClick, icon, dim }: { title: ReactNode; desc?: ReactNode; children?: ReactNode; id?: string; onClick?: () => void; icon?: ReactNode; dim?: boolean }) {
  const s = useStyles();
  return (
    <div className={mergeClasses("windm-row", s.row, onClick && s.rowClick)} data-setting={id} onClick={onClick}>
      {icon && <span className={mergeClasses(s.rowIcon, dim && s.rowIconDim)}>{icon}</span>}
      <div className={s.rowText}>
        <span className={s.rowTitle}>{title}</span>
        {desc && <span className={mergeClasses("windm-row-desc", s.rowDesc)}>{desc}</span>}
      </div>
      {children && <div className={s.controls}>{children}</div>}
    </div>
  );
}
