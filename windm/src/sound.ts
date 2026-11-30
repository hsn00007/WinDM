// Motion test build (owner, 2026-11-26): interface sounds with Cuelume (https://cuelume-site.pages.dev/docs/, MIT).
// Owner's choices: the default material, no sound on hover (Cuelume's own rule), and not too many sounds:
// buttons (soft, except primary ones), tabs / switchers, sidebar items and section headers, input fields, switches and
// checkboxes, and a download finishing or failing (FEEDBACK #85: no open / close / navigate sounds). Typing and hovering stay silent.
// The on / off choice is kept in localStorage, so every WinDM window (same origin) follows it.
import { bind, play, setEnabled, setTheme, unlock, type SoundName } from "cuelume";

const KEY = "windm-sound";

// The first sound after a pause came late (owner, 2026-11-28): Cuelume suspends its AudioContext 1 s after the last
// sound (audio/engine.js IDLE_SUSPEND_MS) and resumes it on the next play, and waking Windows' audio output takes a
// moment. WinDM only makes sounds through Cuelume, so while sounds are on its context is kept running: suspend()
// does nothing. With sounds off, Cuelume suspends as before.
if (typeof AudioContext !== "undefined") {
  const suspend = AudioContext.prototype.suspend;
  AudioContext.prototype.suspend = function (this: AudioContext) {
    return soundOn() ? Promise.resolve() : suspend.call(this);
  };
}

export function soundOn() {
  try {
    return localStorage.getItem(KEY) !== "0";
  } catch {
    return true;
  }
}

export function setSound(on: boolean) {
  try {
    localStorage.setItem(KEY, on ? "1" : "0");
  } catch {
    /* only this window then */
  }
  setEnabled(on);
  // The title-bar sound button and Settings → Appearance follow each other in this window too (storage only fires in others).
  window.dispatchEvent(new Event("windm-sound"));
  if (on) {
    unlock().then(() => play("toggle"));
  }
}

// ---------------------------------------------------------------- single sounds on / off (owner, 2026-11-28 late)

/** The groups each sound belongs to, each with its own switch in Settings › Appearance (under Sounds). */
export type SoundGroup = "clicks" | "switches" | "tabs" | "finished" | "failed";
export const SOUND_GROUPS: { id: SoundGroup; title: string; desc: string }[] = [
  { id: "clicks", title: "Clicks", desc: "Buttons and menus" },
  { id: "switches", title: "Switches", desc: "Switches and checkboxes" },
  { id: "tabs", title: "Tabs", desc: "Tabs and the sidebar" },
  { id: "finished", title: "Download finished", desc: "" },
  { id: "failed", title: "Download failed", desc: "" },
];
const OFF_KEY = "windm-sound-off";
function offGroups(): SoundGroup[] {
  try {
    return JSON.parse(localStorage.getItem(OFF_KEY) ?? "[]");
  } catch {
    return [];
  }
}
export function soundGroupOn(g: SoundGroup) {
  return !offGroups().includes(g);
}
export function setSoundGroup(g: SoundGroup, on: boolean) {
  const off = offGroups().filter((x) => x !== g);
  if (!on) off.push(g);
  try {
    localStorage.setItem(OFF_KEY, JSON.stringify(off));
  } catch {
    /* only this window then */
  }
}

/** Which group a control's sound is in (the innermost data-cuelume-* element decides, like Cuelume). */
function groupOf(el: Element): SoundGroup {
  if (el.hasAttribute("data-cuelume-toggle")) return el.closest("nav, [role=tree], [role=navigation]") ? "tabs" : "switches";
  if (el.hasAttribute("data-cuelume-select")) {
    const role = el.getAttribute("role") ?? "";
    if (el instanceof HTMLInputElement && el.type === "radio") return "switches";
    if (role === "radio") return "switches";
    if (role === "tab" || el.hasAttribute("aria-expanded") || el.closest("nav, [role=tablist], [role=tree], [role=navigation]")) return "tabs";
  }
  return "clicks";
}

/** Cuelume can only turn every sound on or off: for one gesture on a control whose group is off, it's turned off and
 *  back on right after (Cuelume plays from its own listeners on the document, between these two). */
function muteOffGroups() {
  const events = ["pointerdown", "pointerup", "click", "keydown", "keyup", "change", "input"] as const;
  const before = (e: Event) => {
    if (!soundOn() || !(e.target instanceof Element)) return;
    const el = e.target.closest("[data-cuelume-tap], [data-cuelume-select], [data-cuelume-toggle], [data-cuelume-type]");
    if (el && !soundGroupOn(groupOf(el))) {
      setEnabled(false);
      setTimeout(() => setEnabled(soundOn()), 0);
    }
  };
  for (const ev of events) window.addEventListener(ev, before, { capture: true });
  return () => {
    for (const ev of events) window.removeEventListener(ev, before, { capture: true });
  };
}

/** One cue from code (a download that finished, failed). Soft unless said otherwise. */
export function cue(name: SoundName, strong = false) {
  if (name === "success" && !soundGroupOn("finished")) return;
  if (name === "error" && !soundGroupOn("failed")) return;
  play(name, strong ? undefined : { emphasis: "subtle" });
}

/** Wire Cuelume for this window: data-cuelume-* attributes and the mute choice. No open / close / navigate sounds
 * (owner, FEEDBACK #85): dialogs open and close quietly. */
export function startSound() {
  setTheme("default");
  setEnabled(soundOn());
  const unbind = bind();
  const unmute = muteOffGroups();
  const sync = (e: StorageEvent) => e.key === KEY && setEnabled(soundOn());
  window.addEventListener("storage", sync);
  return () => {
    unbind();
    unmute();
    window.removeEventListener("storage", sync);
  };
}
