// Settings › Appearance: show or hide the sound and theme buttons in the title bar (owner, 2026-11-28 late). Both are
// shown unless turned off; sound and theme stay changeable in Settings. Kept on this PC (localStorage), like the
// sound choice; an event tells the title bar in this window, the storage event the other windows.
import { useEffect, useState } from "react";

export type TitleButton = "sound" | "theme";
const key = (b: TitleButton) => `windm-show-${b}-button`;

export function titleButtonShown(b: TitleButton) {
  try {
    return localStorage.getItem(key(b)) !== "0";
  } catch {
    return true;
  }
}

export function setTitleButtonShown(b: TitleButton, on: boolean) {
  try {
    localStorage.setItem(key(b), on ? "1" : "0");
  } catch {
    /* this window only */
  }
  window.dispatchEvent(new Event("windm-titlebar"));
}

/** Re-renders when either choice changes. */
export function useTitleButtons() {
  const read = () => ({ sound: titleButtonShown("sound"), theme: titleButtonShown("theme") });
  const [shown, setShown] = useState(read);
  useEffect(() => {
    const sync = () => setShown(read());
    window.addEventListener("windm-titlebar", sync);
    window.addEventListener("storage", sync);
    return () => {
      window.removeEventListener("windm-titlebar", sync);
      window.removeEventListener("storage", sync);
    };
  }, []);
  return shown;
}
