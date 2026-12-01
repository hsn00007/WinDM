// Press feedback for every button (owner, 2026-12-01; Emil Kowalski: a button scales to 0.97 while pressed).
// Marks the button under the pointer with data-pressed while the mouse / pen / finger is down; global.css scales it.
// Only pointer presses: Space / Enter and shortcuts never set it (CSS :active would also fire on Space).
// Covers WinDM's Button (ui/Button.tsx), every other Fluent button (toggle, menu, split, compound) and Animate UI's
// button (components/ui/button.tsx, e.g. the dialog's close button), in the main window and the small windows.
const PRESSABLE = '.fui-Button, [data-slot="button"][data-variant]';

let pressed: HTMLElement | null = null;

function release() {
  pressed?.removeAttribute("data-pressed");
  pressed = null;
}

export function watchPress() {
  window.addEventListener(
    "pointerdown",
    (e) => {
      if (e.button !== 0) return;
      const el = e.target instanceof Element ? e.target.closest<HTMLElement>(PRESSABLE) : null;
      release();
      if (!el || el.matches(':disabled, [aria-disabled="true"]')) return;
      pressed = el;
      el.setAttribute("data-pressed", "");
    },
    { capture: true, passive: true },
  );
  for (const type of ["pointerup", "pointercancel"]) window.addEventListener(type, release, { capture: true });
  // The window's own blur only (not captured): focus moving from one control to the pressed button fires an element
  // blur right after pointerdown, which must not end the press.
  window.addEventListener("blur", release);
}
