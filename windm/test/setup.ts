// No Tauri in a test: its bridge is replaced. `invoke` answers null unless a test sets `answers`; `listen` keeps the
// handlers so a test can `fire` an event as another window would.
import { afterEach, vi } from "vitest";
import { cleanup } from "@testing-library/react";

export const answers = new Map<string, (args?: Record<string, unknown>) => unknown>();
export const calls: { cmd: string; args?: Record<string, unknown> }[] = [];
const handlers = new Map<string, Set<(e: { payload: unknown }) => void>>();
export function fire(event: string, payload: unknown) {
  for (const h of handlers.get(event) ?? []) h({ payload });
}

vi.mock("@tauri-apps/api/core", async (orig) => ({
  ...(await orig<object>()),
  invoke: vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
    calls.push({ cmd, args });
    return answers.has(cmd) ? answers.get(cmd)!(args) : null;
  }),
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (event: string, h: (e: { payload: unknown }) => void) => {
    if (!handlers.has(event)) handlers.set(event, new Set());
    handlers.get(event)!.add(h);
    return () => handlers.get(event)!.delete(h);
  }),
  emit: vi.fn(async () => {}),
}));
// Any window call (position, close…) does nothing.
const win: unknown = new Proxy({}, { get: () => async () => () => {} });
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));
vi.mock("@tauri-apps/api/webviewWindow", () => ({ getCurrentWebviewWindow: () => win }));

// jsdom lacks these browser parts the UI library reads.
window.matchMedia ??= ((q: string) => ({ matches: false, media: q, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false })) as typeof window.matchMedia;
globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} } as unknown as typeof ResizeObserver;
globalThis.IntersectionObserver ??= class { observe() {} unobserve() {} disconnect() {} takeRecords() { return []; } } as unknown as typeof IntersectionObserver;
Element.prototype.scrollIntoView ??= () => {};
// Motion's animated SVG icons ask for it (the Grab a new page's title bar icons).
globalThis.SVGGeometryElement ??= class extends SVGElement {} as unknown as typeof SVGGeometryElement;

afterEach(() => {
  cleanup();
  calls.length = 0;
  answers.clear();
  localStorage.clear();
});
