// Fix 1.06: pop-ups (menus, drop-downs, the time picker) stay inside the screen, not only inside the window. A page
// only knows its own window, so with the window hanging over a screen edge a menu opened near that edge went past the
// screen and its lower items couldn't be reached. The part of the window that is off the screen's work area is given to
// the pop-up as Radix's `collisionPadding` (https://www.radix-ui.com/primitives/docs/components/dropdown-menu#content),
// so it flips or moves like it does at the window's own edge. Numbers come from Tauri (window place, monitor work
// area, both in physical pixels) and are turned into page pixels with the scale and WinDM's Size zoom.
import { useSyncExternalStore } from "react";
import { currentMonitor, getCurrentWindow } from "@tauri-apps/api/window";
import { uiZoom } from "../theme";

type Pad = { top: number; right: number; bottom: number; left: number };
const NONE: Pad = { top: 0, right: 0, bottom: 0, left: 0 };
let pad: Pad = NONE;
const listeners = new Set<() => void>();

async function measure() {
  let next = NONE;
  try {
    const win = getCurrentWindow();
    const [pos, size, mon] = await Promise.all([win.innerPosition(), win.innerSize(), currentMonitor()]);
    if (mon) {
      const k = mon.scaleFactor * uiZoom(); // physical pixels per page pixel
      const a = mon.workArea;
      const off = (n: number) => Math.max(0, Math.ceil(n / k));
      next = {
        top: off(a.position.y - pos.y),
        left: off(a.position.x - pos.x),
        bottom: off(pos.y + size.height - (a.position.y + a.size.height)),
        right: off(pos.x + size.width - (a.position.x + a.size.width)),
      };
    }
  } catch {
    // A plain browser (UI checks without Tauri): the window is the screen.
  }
  if (Object.keys(next).some((k) => next[k as keyof Pad] !== pad[k as keyof Pad])) {
    pad = next;
    listeners.forEach((l) => l());
  }
}

let watching = false;
function subscribe(l: () => void) {
  listeners.add(l);
  if (!watching) {
    watching = true;
    void measure();
    // A resize of the page also comes when the Size setting changes the zoom.
    window.addEventListener("resize", () => void measure());
    try {
      getCurrentWindow().onMoved(() => void measure()).catch(() => {});
    } catch {
      // no Tauri
    }
  }
  return () => listeners.delete(l);
}

/** The collision padding for pop-ups: measured once, then again whenever the window moves or the page resizes.
 *  All zero while the window is fully on the screen. */
export function useScreenPadding(): Pad {
  return useSyncExternalStore(subscribe, () => pad);
}
