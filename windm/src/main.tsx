// First: changes Animate UI's motion defaults before any of its parts load (lib/motion-defaults.ts).
import "./lib/motion-defaults";
import React, { lazy, Suspense } from "react";
import ReactDOM from "react-dom/client";
import type { SmallKind } from "./smallwindow";
// The main window and the small windows load only their own code (phase 8: smaller start).
const App = lazy(() => import("./App").then((m) => ({ default: m.App })));
const SmallWindow = lazy(() => import("./smallwindow").then((m) => ({ default: m.SmallWindow })));
import "./global.css";
import { watchScrollBars } from "./scrollnear";
import { watchPress } from "./press";
import "./tailwind.css";
import { AnimateUIProvider } from "@animate-ui/react/provider";
import { loadEngineWords } from "./api";

// The same page serves WinDM's small windows: index.html?w=<kind>&id=<id>.
const params = new URLSearchParams(location.search);
const small = params.get("w") as SmallKind | null;
watchScrollBars();
watchPress();

// No browser menu or browser keys in any WinDM window (owner, 2026-11-28: right-click showed WebView2's Back, Refresh,
// Save as, Print, More tools). Text fields keep their Cut / Copy / Paste menu. Blocked keys: reload (F5, Ctrl+R),
// print (Ctrl+P), back / forward (Alt+arrows, mouse back keys) and the find bar (Ctrl+F, F3), which would reload or
// break the app page.
const typing = (t: EventTarget | null) => t instanceof HTMLElement && !!t.closest('input, textarea, [contenteditable="true"]');
window.addEventListener("contextmenu", (e) => {
  if (!typing(e.target)) e.preventDefault();
});
window.addEventListener(
  "keydown",
  (e) => {
    const k = e.key.toLowerCase();
    const ctrl = e.ctrlKey || e.metaKey;
    const browserKey =
      k === "f5" || k === "f3" || k === "browserback" || k === "browserforward" || k === "browserrefresh" ||
      (ctrl && (k === "r" || k === "p" || k === "f" || k === "g" || k === "u" || k === "s")) ||
      (e.altKey && (k === "arrowleft" || k === "arrowright"));
    if (browserKey) {
      e.preventDefault();
      // Still WinDM's own shortcuts (Ctrl+F search, Ctrl+Shift+R resume all…): ui/Table.tsx usePageKeys lets these through.
      (e as KeyboardEvent & { windmBrowserKey?: boolean }).windmBrowserKey = true;
    }
  },
  { capture: true },
);
// 3.17 (owner, 2026-12-27): switches, check boxes, round choices and drop-downs show their focus ring only while the
// keyboard moves the focus (Tab), like Windows Settings; a mouse click (and a key such as Ctrl after it) shows none.
// global.css keeps every other focus box hidden (v1.9.8).
window.addEventListener("keydown", (e) => e.key === "Tab" && document.documentElement.setAttribute("data-keyboard", ""), { capture: true });
window.addEventListener("pointerdown", () => document.documentElement.removeAttribute("data-keyboard"), { capture: true });
window.addEventListener("mouseup", (e) => {
  if (e.button === 3 || e.button === 4) e.preventDefault(); // mouse back / forward buttons
});

// A-3: the engine's words (refused links, typed answers) are known before any screen shows.
loadEngineWords().catch(() => {}).finally(() => ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    {/* Animate UI's motion settings for every window: ticks draw in like on animate-ui.com; Windows' "Animation
        effects" off is followed (reducedMotion "user"). */}
    <AnimateUIProvider checkAnimation="draw" reducedMotion="user">
      <Suspense fallback={null}>{small ? <SmallWindow kind={small} id={params.get("id") ?? ""} /> : <App />}</Suspense>
    </AnimateUIProvider>
  </React.StrictMode>,
));
