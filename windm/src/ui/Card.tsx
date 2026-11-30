// v2 card toolbar row (Figma "Card toolbar"); the content area itself is App.tsx `main`.
import { makeStyles, mergeClasses } from "@fluentui/react-components";
import type { HTMLAttributes } from "react";
import { c } from "../theme";

const useStyles = makeStyles({
  toolbar: { display: "flex", alignItems: "center", gap: "2px", minHeight: "40px", boxSizing: "border-box", padding: "8px 12px 4px", flexShrink: 0, flexWrap: "wrap", rowGap: "6px" },
  sep: { width: "1px", height: "16px", backgroundColor: c.divider, margin: "0 4px", flexShrink: 0 },
  grow: { flex: 1 },
});

export function CardToolbar({ className, ...p }: HTMLAttributes<HTMLDivElement>) {
  return <div {...p} className={mergeClasses(useStyles().toolbar, className)} />;
}
export const ToolbarSep = () => <span className={useStyles().sep} />;
export const Grow = () => <span className={useStyles().grow} />;
