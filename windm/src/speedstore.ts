// Torrent speed history for the Speed graph (1 sample/s, last 30 minutes). Kept outside React state so the sample
// each second re-renders only the graph that shows it, not the whole app (launch review M6).
import { useSyncExternalStore } from "react";
import type { Task } from "./api";
import type { SpeedSample } from "./speedgraph";

let history: SpeedSample[] = [];
const listeners = new Set<() => void>();

/** Samples the torrents' speed once a second from `tasks()`. Returns the stop function. */
export function startSpeedSampler(tasks: () => Task[]): () => void {
  const timer = setInterval(() => {
    const ts = tasks().filter((t) => t.kind === "torrent");
    const down = ts.reduce((a, t) => a + (t.status === "downloading" ? t.speed : 0), 0);
    const up = ts.reduce((a, t) => a + (t.status === "downloading" || t.status === "seeding" ? t.upSpeed : 0), 0);
    history = [...history.slice(-1799), { t: Date.now(), down, up }];
    listeners.forEach((l) => l());
  }, 1000);
  return () => clearInterval(timer);
}

function subscribe(l: () => void) {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
}

export function useSpeedHistory(): SpeedSample[] {
  return useSyncExternalStore(subscribe, () => history);
}
