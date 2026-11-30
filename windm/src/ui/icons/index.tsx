// WinDM's own icons: the owner's Figma Hugeicons duotone set (only the icons WinDM uses), saved as 24x24 SVGs in
// this folder so the code never needs Figma for icons (owner, 2026-11-25). Color follows `currentColor`; strokes
// stay 1 px at every size, as in Figma. Add an icon: export it from the Figma file into this folder, same format.
const files = import.meta.glob("./*.svg", { query: "?raw", import: "default", eager: true }) as Record<string, string>;
const inner: Record<string, string> = Object.fromEntries(
  Object.entries(files).map(([path, svg]) => [path.slice(2, -4), svg.replace(/^[\s\S]*?<svg[^>]*>/, "").replace(/<\/svg>\s*$/, "")]),
);

export type FigmaIconName =
  | "add" | "play" | "pause" | "stop" | "delete" | "queue" | "more" | "columns" | "link" | "panel" | "speed" | "folder"
  | "window" | "chevronDown" | "sidebar" | "search" | "all" | "downloading"
  | "done" | "failed" | "queueList" | "scheduler" | "settings" | "copy" | "alarm" | "chevronUp" | "download" | "magnet" | "torrentFile";

export function FigmaIcon({ name, size = 16, style }: { name: FigmaIconName; size?: number; style?: React.CSSProperties }) {
  return <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden style={{ flexShrink: 0, ...style }} dangerouslySetInnerHTML={{ __html: inner[name] ?? "" }} />;
}
