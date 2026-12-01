// Keyboard shortcuts (owner, 2026-11-28 late: a page in Settings to see them and change the keys; design reference:
// the owner's reference app's Settings › Keyboard shortcuts). One list: every place that handles a key asks `pressed(id, e)`, so a changed
// key works at once. Changes are kept on this PC (localStorage); "" = the shortcut was removed.
import { useEffect, useState } from "react";

export type ShortcutId =
  | "add"
  | "paste"
  | "search"
  | "settings"
  | "downloader"
  | "torrents"
  | "site"
  | "selectAll"
  | "open"
  | "pauseResume"
  | "copyLink"
  | "rename"
  | "delete"
  | "pauseAll"
  | "resumeAll"
  | "close";

export interface Shortcut {
  id: ShortcutId;
  group: "Main" | "Downloads list";
  title: string;
  keys: string;
  /** Can't be changed (Esc closes, like Windows). */
  fixed?: boolean;
}

export const SHORTCUTS: Shortcut[] = [
  { id: "add", group: "Main", title: "Add a download", keys: "Ctrl+N" },
  { id: "paste", group: "Main", title: "Paste a link", keys: "Ctrl+V" },
  { id: "search", group: "Main", title: "Search", keys: "Ctrl+F" },
  { id: "settings", group: "Main", title: "Open Settings", keys: "Ctrl+," },
  { id: "downloader", group: "Main", title: "Go to Downloader", keys: "Ctrl+1" },
  { id: "torrents", group: "Main", title: "Go to Torrents", keys: "Ctrl+2" },
  { id: "site", group: "Main", title: "Go to Site grabber", keys: "Ctrl+3" },
  { id: "close", group: "Main", title: "Close a window", keys: "Esc", fixed: true },
  { id: "selectAll", group: "Downloads list", title: "Select all", keys: "Ctrl+A" },
  { id: "open", group: "Downloads list", title: "Open a download", keys: "Enter" },
  // WinDM says "Stop" for pausing a download (owner, v1.9.9), so the names here do too.
  { id: "pauseResume", group: "Downloads list", title: "Stop or resume", keys: "Space" },
  { id: "copyLink", group: "Downloads list", title: "Copy link", keys: "Ctrl+C" },
  { id: "rename", group: "Downloads list", title: "Rename", keys: "F2" },
  { id: "delete", group: "Downloads list", title: "Delete", keys: "Delete" },
  { id: "pauseAll", group: "Downloads list", title: "Stop all", keys: "Ctrl+Shift+P" },
  { id: "resumeAll", group: "Downloads list", title: "Resume all", keys: "Ctrl+Shift+R" },
];

const KEY = "windm-shortcuts";
function changes(): Partial<Record<ShortcutId, string>> {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? "{}");
  } catch {
    return {};
  }
}

/** The keys a shortcut uses now ("" = none). */
export function keysOf(id: ShortcutId) {
  const s = SHORTCUTS.find((x) => x.id === id)!;
  const own = changes()[id];
  return own ?? s.keys;
}
export const isChanged = (id: ShortcutId) => changes()[id] !== undefined;

/** keys = undefined puts the shortcut back to its own keys. */
export function setKeys(id: ShortcutId, keys: string | undefined) {
  const c = changes();
  if (keys === undefined || keys === SHORTCUTS.find((x) => x.id === id)?.keys) delete c[id];
  else c[id] = keys;
  try {
    localStorage.setItem(KEY, JSON.stringify(c));
  } catch {
    /* this window only */
  }
  window.dispatchEvent(new Event("windm-shortcuts"));
}

/** Which other shortcut already uses these keys. */
export const usedBy = (id: ShortcutId, keys: string) => SHORTCUTS.find((s) => s.id !== id && keys && keysOf(s.id) === keys);

const NAMES: Record<string, string> = { " ": "Space", Escape: "Esc", ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right" };
/** A key press as "Ctrl+Shift+P"; null for a lone Ctrl / Shift / Alt. */
export function keysFromEvent(e: { key: string; code?: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }) {
  if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) return null;
  // Digits by their key position, so Ctrl+Shift+1 is "1", not "!".
  let k = e.code?.startsWith("Digit") ? e.code.slice(5) : NAMES[e.key] ?? e.key;
  if (k.length === 1) k = k.toUpperCase();
  return [e.ctrlKey || e.metaKey ? "Ctrl" : "", e.altKey ? "Alt" : "", e.shiftKey ? "Shift" : "", k].filter(Boolean).join("+");
}

/** Was this key press the shortcut? */
export const pressed = (id: ShortcutId, e: Parameters<typeof keysFromEvent>[0]) => {
  const k = keysOf(id);
  return !!k && keysFromEvent(e) === k;
};

/** "Ctrl+Shift+P" → ["Ctrl", "Shift", "P"] for the key caps. */
export const capsOf = (keys: string) => (keys === "Ctrl++" ? ["Ctrl", "+"] : keys.split("+").filter(Boolean));

/** Re-renders when a shortcut changes (this window or another). */
export function useShortcuts() {
  const [, tick] = useState(0);
  useEffect(() => {
    const bump = () => tick((n) => n + 1);
    window.addEventListener("windm-shortcuts", bump);
    const other = (e: StorageEvent) => e.key === KEY && bump();
    window.addEventListener("storage", other);
    return () => {
      window.removeEventListener("windm-shortcuts", bump);
      window.removeEventListener("storage", other);
    };
  }, []);
}
