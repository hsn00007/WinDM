// Shared parts of the v1.5 pages (approved mockup): the link field with its main button, the command bar with
// subtle separators, chips, the information panel under a table, and table styles (no box, rows with a subtle
// line, columns that shrink to fit: no horizontal scrollbar). Fluent UI React v9 components only.
import { useEffect, useState } from "react";
import { Button, Caption1, Input, makeStyles, mergeClasses, Text, ToggleButton, tokens, Tooltip } from "@fluentui/react-components";
import { I } from "./icons";

export const usePageStyles = makeStyles({
  linkRow: { display: "flex", gap: "8px", alignItems: "center", flexShrink: 0 },
  linkField: { flex: 1, minWidth: 0 },
  bar: { display: "flex", alignItems: "center", gap: "2px", flexWrap: "wrap", rowGap: "6px", flexShrink: 0 },
  sep: { width: "1px", height: "20px", backgroundColor: "var(--windm-divider)", margin: "0 6px", flexShrink: 0 },
  grow: { flex: 1 },
  chips: { display: "flex", gap: "4px", flexWrap: "wrap" },
  chip: { borderRadius: tokens.borderRadiusCircular, minWidth: 0 },
  // The table sits on the window and fills the page; only it scrolls (up and down).
  tableWrap: { flex: 1, minHeight: 0, overflowY: "auto", overflowX: "hidden" },
  grid: { minWidth: 0 },
  head: { color: "var(--windm-text-secondary)", fontSize: tokens.fontSizeBase200 },
  row: {
    borderBottom: "1px solid var(--windm-divider)",
    ":hover": { backgroundColor: "var(--windm-subtle-hover)" },
  },
  rowActive: { backgroundColor: "var(--windm-subtle-hover)" },
  cell: { minWidth: 0, overflow: "hidden", whiteSpace: "nowrap", textOverflow: "ellipsis" },
  secondary: { color: "var(--windm-text-secondary)" },
  empty: { padding: "48px 0", textAlign: "center", color: "var(--windm-text-secondary)" },
  rowEnd: { display: "flex", justifyContent: "flex-end", width: "100%" },
  // Information panel under the table (Downloader: General; Torrents: all tabs).
  panel: { borderTop: "1px solid var(--windm-divider)", padding: "8px 0 12px", display: "flex", flexDirection: "column", gap: "8px", flexShrink: 0, minHeight: 0 },
  panelHead: { display: "flex", alignItems: "center", gap: "8px", padding: "0 8px", minWidth: 0 },
  pairs: {
    display: "grid",
    gridTemplateColumns: "repeat(auto-fill, minmax(240px, 1fr))",
    rowGap: "6px",
    columnGap: "24px",
    padding: "0 8px",
    fontSize: tokens.fontSizeBase300,
  },
  pair: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", minWidth: 0 },
  ell: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", minWidth: 0 },
});

/** The link field and its main button at the top of a page. */
export function LinkField({
  value,
  onChange,
  onSubmit,
  placeholder,
  icon,
  button,
  buttonIcon,
}: {
  value: string;
  onChange: (v: string) => void;
  onSubmit: () => void;
  placeholder: string;
  icon?: JSX.Element;
  button: string;
  buttonIcon?: JSX.Element;
}) {
  const s = usePageStyles();
  return (
    <div className={s.linkRow}>
      <Input
        className={s.linkField}
        value={value}
        placeholder={placeholder}
        contentBefore={icon ?? <I.Link />}
        onChange={(_, d) => onChange(d.value)}
        onKeyDown={(e) => {
          // Stop the key here: the window that opens takes focus, and the same Enter would otherwise "click"
          // its first button and close it again.
          if (e.key === "Enter") {
            e.preventDefault();
            onSubmit();
          }
        }}
      />
      <Button appearance="primary" icon={buttonIcon} disabled={!value.trim()} onClick={onSubmit}>
        {button}
      </Button>
    </div>
  );
}

/** An icon command with its name as tooltip. */
export function Cmd({ label, icon, onClick, disabled }: { label: string; icon: JSX.Element; onClick?: () => void; disabled?: boolean }) {
  return (
    <Tooltip content={label} relationship="label" withArrow>
      <Button appearance="subtle" icon={icon} disabled={disabled} onClick={onClick} />
    </Tooltip>
  );
}

export function Sep() {
  const s = usePageStyles();
  return <div className={s.sep} role="separator" />;
}

/** Filter chips: one is picked. */
export function Chips({ items, value, onChange, label }: { items: { id: string; label: string }[]; value: string; onChange: (id: string) => void; label: string }) {
  const s = usePageStyles();
  return (
    <div className={s.chips} role="radiogroup" aria-label={label}>
      {items.map((c) => (
        <ToggleButton
          key={c.id}
          size="small"
          role="radio"
          aria-checked={c.id === value}
          className={s.chip}
          checked={c.id === value}
          appearance={c.id === value ? "primary" : "subtle"}
          onClick={() => onChange(c.id)}
        >
          {c.label}
        </ToggleButton>
      ))}
    </div>
  );
}

/** Column widths that share the table's width (weights), so the table never scrolls sideways. */
export function flexOf(weights: Record<string, number>, id: string | number): React.CSSProperties {
  const w = weights[String(id)] ?? 10;
  return { flex: `${w} 1 0px`, minWidth: 0 };
}

/** True while `el` is narrower than `px`: a title bar field folds into an icon (owner, FEEDBACK #105). Not measured
 * while `hold` (the opened field covers the title bar, so its width says nothing). */
export function useFolded(el: HTMLElement | null, px: number, hold = false) {
  const [folded, setFolded] = useState(false);
  useEffect(() => {
    if (!el || hold) return;
    // Folds below `px`, opens again only 24 px above it: near the edge the field kept folding and opening while the
    // window was resized (launch review #139).
    const ro = new ResizeObserver(([e]) => setFolded((was) => (was ? e.contentRect.width < px + 24 : e.contentRect.width < px)));
    ro.observe(el);
    return () => ro.disconnect();
  }, [el, px, hold]);
  return folded;
}

/** True while the window is narrower than `px` (narrow window: fewer columns, a smaller title bar). */
export function useNarrower(px: number) {
  const [narrow, setNarrow] = useState(() => window.innerWidth < px);
  useEffect(() => {
    const on = () => setNarrow(window.innerWidth < px);
    window.addEventListener("resize", on);
    return () => window.removeEventListener("resize", on);
  }, [px]);
  return narrow;
}
