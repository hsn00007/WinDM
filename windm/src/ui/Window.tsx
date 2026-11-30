// v2 small-window parts (Figma "WinDM v2.2 – Download flow" + "§3 quality picker" + "§11 paused / failed"):
// one surface under Windows' own title bar, body padding 10 16 14, gap 12; form rows (84 px grey label) and the
// soft details card (white 4 %, 10 px corners, 76 px labels). Values from get_design_context, see docs/plans/phase-3.md.
import { HTMLAttributes, ReactNode } from "react";
import { makeStyles, mergeClasses, tokens } from "@fluentui/react-components";
import { c } from "../theme";
import { I } from "../icons";

/** The grey footer band of every dialog and window (Animate UI dialog footer: muted at 50 %, a line on top; Figma
 *  "Footer": 14 20, 8 px between buttons). Dialogs drawn by hand (SVG editor, page picture) use it as is. */
export const FOOTER_BAND = { display: "flex", alignItems: "center", gap: "8px", padding: "14px 20px", borderTop: `1px solid ${c.divider}`, backgroundColor: `color-mix(in srgb, ${c.hover} 50%, transparent)` } as const;

const useStyles = makeStyles({
  body: { display: "flex", flexDirection: "column", gap: "12px", padding: "10px 16px 14px" },
  formRow: { display: "flex", alignItems: "center", gap: "8px", minHeight: "28px" },
  formLabel: { width: "84px", flexShrink: 0, fontSize: "13px", lineHeight: "18px", color: c.text3 },
  card: { display: "flex", flexDirection: "column", padding: "6px 8px 6px 12px", borderRadius: "10px", backgroundColor: c.field },
  detail: { display: "flex", alignItems: "center", gap: "8px", minHeight: "28px", fontSize: "13px", lineHeight: "18px" },
  detailLabel: { width: "76px", flexShrink: 0, color: c.text3 },
  value: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", color: c.text },
  actions: { display: "flex", alignItems: "center", gap: "6px" },
  // The grey footer band every dialog has (Animate UI dialog footer: muted at 50 %, a line on top), across the whole
  // window under the body (Figma "Footer": 14 px top / bottom, 8 px between buttons).
  footer: { ...FOOTER_BAND, margin: "2px -16px -14px", padding: "14px 16px" },
  quiet: { color: c.text2 },
  // Figma "Message · info / warning" (pop-ups frame, 100:20903 / 100:20849): padding 8 8 8 12, gap 10, corners 8,
  // a 14 % tint of the accent (info) or the caution color (warning), icon 16, text Small 12/16.
  note: { display: "flex", alignItems: "center", gap: "10px", padding: "8px 8px 8px 12px", borderRadius: "8px", color: c.text },
  noteText: { flex: 1, minWidth: 0, fontSize: "12px", lineHeight: "16px", userSelect: "text" },
  noteError: { color: c.critical },
});

/** A message inside a small window: the duplicate warning, the download-tools note. */
export function Note({ tone, children, action }: { tone: "info" | "warning"; children: ReactNode; action?: ReactNode }) {
  const s = useStyles();
  // Warning: Fluent's dark orange (#F7630C, Figma status/caution); light mode maps it to WinUI's caution (theme.ts).
  const tint = tone === "info" ? tokens.colorBrandBackground : tokens.colorPaletteDarkOrangeBackground3;
  return (
    <div className={s.note} role={tone === "warning" ? "alert" : "status"} style={{ backgroundColor: `color-mix(in srgb, ${tint} 14%, transparent)` }}>
      {tone === "info" ? <I.Info size={16} /> : <I.Errored size={16} />}
      <span className={s.noteText}>{children}</span>
      {action}
    </div>
  );
}

/** A form row's error line, under the field (lined up with it). */
export function RowError({ children }: { children: ReactNode }) {
  const s = useStyles();
  return <div className={mergeClasses(s.noteText, s.noteError)} style={{ paddingLeft: 92, marginTop: -6 }}>{children}</div>;
}

export const WindowBody = ({ className, ...p }: HTMLAttributes<HTMLDivElement>) => <div {...p} className={mergeClasses(useStyles().body, className)} />;
export const Actions = ({ className, ...p }: HTMLAttributes<HTMLDivElement>) => <div {...p} className={mergeClasses(useStyles().actions, className)} />;
export const WindowFooter = ({ className, ...p }: HTMLAttributes<HTMLDivElement>) => <div {...p} className={mergeClasses(useStyles().footer, className)} />;
export const DetailsCard = ({ children }: { children: ReactNode }) => <div className={useStyles().card}>{children}</div>;
/** Cancel / Close: a subtle button with secondary text (Figma white 77 %). */
export const useQuiet = () => useStyles().quiet;

export function FormRow({ label, children }: { label: string; children: ReactNode }) {
  const s = useStyles();
  return (
    <div className={s.formRow}>
      <span className={s.formLabel}>{label}</span>
      {children}
    </div>
  );
}

/** A details-card row: grey label, one-line value, then its buttons (copy, Change, open folder). */
export function DetailRow({ label, value, color, children }: { label: string; value: ReactNode; color?: string; children?: ReactNode }) {
  const s = useStyles();
  return (
    <div className={s.detail}>
      <span className={s.detailLabel}>{label}</span>
      <span className={s.value} style={color ? { color } : undefined} title={typeof value === "string" ? value : undefined}>
        {value}
      </span>
      {children}
    </div>
  );
}
