// Scroll bars stay hidden until the pointer comes near them (owner, 2026-11-28: "only when I go near"): within NEAR px
// of a scrolling list's right edge (up / down) or bottom edge (sideways), that list gets [data-scroll-near] and
// global.css draws its thumb. Every window, every list and table.
const NEAR = 48;
let shown: HTMLElement | null = null;
let queued: PointerEvent | null = null;

function scrolls(el: HTMLElement) {
  const cs = getComputedStyle(el);
  const y = (cs.overflowY === "auto" || cs.overflowY === "scroll") && el.scrollHeight > el.clientHeight;
  const x = (cs.overflowX === "auto" || cs.overflowX === "scroll") && el.scrollWidth > el.clientWidth;
  return { x, y };
}

function update(e: PointerEvent) {
  let near: HTMLElement | null = null;
  for (let el = e.target instanceof HTMLElement ? e.target : null; el && el !== document.body; el = el.parentElement) {
    const { x, y } = scrolls(el);
    if (!x && !y) continue;
    const r = el.getBoundingClientRect();
    if ((y && r.right - e.clientX <= NEAR) || (x && r.bottom - e.clientY <= NEAR)) {
      near = el;
      break;
    }
  }
  if (near === shown) return;
  shown?.removeAttribute("data-scroll-near");
  near?.setAttribute("data-scroll-near", "");
  shown = near;
}

export function watchScrollBars() {
  // One check per frame, whatever the mouse speed.
  window.addEventListener(
    "pointermove",
    (e) => {
      if (!queued) requestAnimationFrame(() => (queued ? update(queued) : null, (queued = null)));
      queued = e;
    },
    { passive: true },
  );
  // A list scrolled away from its top gets [data-scrolled]: the Frosted theme's see-through table header gets a shade
  // only then (owner, 2026-11-28; global.css).
  document.addEventListener(
    "scroll",
    (e) => {
      const el = e.target;
      if (el instanceof HTMLElement) el.toggleAttribute("data-scrolled", el.scrollTop > 0);
    },
    { capture: true, passive: true },
  );
  document.addEventListener("pointerleave", () => {
    shown?.removeAttribute("data-scroll-near");
    shown = null;
  });
}
