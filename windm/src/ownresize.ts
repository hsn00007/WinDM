/** 3.03: a flyout window grows to make room for an open drop-down (the Speed flyout's KB/s / MB/s list). Radix Select
 *  closes its list on any window "resize" event, so the window's own growth closed the list the moment it opened
 *  (aria-expanded went back to false at once). While the window is resizing itself, its "resize" events are kept from
 *  the page; a resize by anything else still reaches it. A capture listener on the window runs before the page's own. */
export function holdOwnResize(target: Window = window) {
  let until = 0;
  const swallow = (e: Event) => {
    if (Date.now() < until) e.stopImmediatePropagation();
  };
  target.addEventListener("resize", swallow, true);
  return {
    /** The window is about to resize itself (or just did): hold its resize events for `ms`. */
    mark(ms = 400) {
      until = Math.max(until, Date.now() + ms);
    },
    stop() {
      target.removeEventListener("resize", swallow, true);
    },
  };
}
