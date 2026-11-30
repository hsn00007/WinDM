// Key caps ("Ctrl" "Shift" "P"), like the reference (Claude's Settings › Keyboard shortcuts): small boxes with a thin
// line, 12 px text in the secondary color. Used on the Keyboard shortcuts page and as small hints in fields.
import { makeStyles, mergeClasses } from "@fluentui/react-components";
import { c } from "../theme";
import { capsOf } from "../shortcuts";

const useStyles = makeStyles({
  keys: { display: "inline-flex", alignItems: "center", gap: "3px", flexShrink: 0 },
  cap: {
    minWidth: "20px",
    height: "20px",
    padding: "0 5px",
    boxSizing: "border-box",
    display: "inline-flex",
    alignItems: "center",
    justifyContent: "center",
    border: `1px solid ${c.divider}`,
    borderRadius: "4px",
    fontSize: "12px",
    lineHeight: "16px",
    color: c.text2,
    whiteSpace: "nowrap",
  },
  // In a field: a little quieter.
  hint: { opacity: 0.8 },
});

export function Keys({ keys, hint, className }: { keys: string; hint?: boolean; className?: string }) {
  const s = useStyles();
  if (!keys) return null;
  return (
    <span className={mergeClasses(s.keys, hint && s.hint, className)} aria-label={keys}>
      {capsOf(keys).map((k, i) => (
        <kbd key={i} className={s.cap} style={{ fontFamily: "inherit" }}>
          {k}
        </kbd>
      ))}
    </span>
  );
}
