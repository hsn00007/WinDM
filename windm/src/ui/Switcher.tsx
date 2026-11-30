// v2 Segmented switcher (Figma "Segmented switcher"): the selected option has a fill + border, and the highlight
// slides between options (owner, V2_UI_CHANGES §10).
// Motion test build (owner, 2026-11-26): the slide is Animate UI's Highlight, used like the switcher on
// animate-ui.com (apps/v2/components/layout/framework-switch.tsx: controlledItems, its default spring, the text color
// fading in 300 ms). https://animate-ui.com/docs/primitives/effects/highlight
import { Button, makeStyles, mergeClasses, tokens } from "@fluentui/react-components";
import { Highlight, HighlightItem } from "@animate-ui/react/primitives/effects/highlight";
import type { ReactNode } from "react";
import { c, size } from "../theme";

const useStyles = makeStyles({
  root: {
    display: "inline-flex",
    alignItems: "center",
    gap: "2px",
    padding: "2px",
    height: size.control,
    boxSizing: "border-box",
    borderRadius: size.radius,
    backgroundColor: c.field,
    flexShrink: 0,
  },
  item: {
    position: "relative",
    height: "24px",
    minHeight: "24px",
    minWidth: 0,
    paddingInline: "10px",
    borderRadius: size.radius,
    fontWeight: tokens.fontWeightRegular,
    fontSize: "13px",
    lineHeight: "18px",
    color: c.text2,
    backgroundColor: "transparent",
    transitionProperty: "color",
    transitionDuration: "300ms",
    // Hover makes the text white, never the accent color (owner, FEEDBACK #52).
    ":hover": { color: c.text, backgroundColor: "transparent" },
    ":hover:active": { color: c.text, backgroundColor: "transparent" },
  },
  on: { color: c.text },
  // The sliding highlight (Animate UI Highlight): Figma's picked option, white 10 % + white 8 % line.
  pill: {
    inset: 0,
    boxSizing: "border-box",
    borderRadius: size.radius,
    backgroundColor: c.segmentOn,
    border: `1px solid ${c.divider}`,
  },
  holder: { position: "relative", display: "flex" },
  label: { position: "relative", whiteSpace: "nowrap" },
});

export function Switcher<T extends string>({
  items,
  value,
  onChange,
  label,
  className,
}: {
  items: { value: T; label: ReactNode }[];
  value: T;
  onChange: (v: T) => void;
  label: string;
  className?: string;
}) {
  const s = useStyles();
  return (
    <div className={mergeClasses(s.root, className)} role="tablist" aria-label={label}>
      <Highlight controlledItems value={value} className={s.pill}>
        {items.map((it) => {
          const on = it.value === value;
          return (
            <HighlightItem key={it.value} value={it.value} className={s.holder}>
              <Button appearance="transparent" role="tab" aria-selected={on} className={mergeClasses(s.item, on && s.on)} onClick={() => onChange(it.value)}>
                <span className={s.label}>{it.label}</span>
              </Button>
            </HighlightItem>
          );
        })}
      </Highlight>
    </div>
  );
}
