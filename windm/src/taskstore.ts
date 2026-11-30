// The download list as the engine last sent it, outside React state (launch review M6, part 2).
// Found testing v1.9.3/1.9.4 on the owner's PC: every progress update (2 per second) re-rendered the whole main window
// (sidebar, toolbar, tooltips, animated icons, Motion), blocking it ~90 ms each time. Now a progress-only change (bytes,
// speed, peers…) goes only to the parts that show it: the row's cells, the speed box and the info panel subscribe here.
// Everything else (added, removed, status, name, queue…) still updates the app's state as before.
import { useMemo, useSyncExternalStore } from "react";
import type { Task } from "./api";

/** Fields that change while a download runs and that only progress displays read. */
const PROGRESS: ReadonlySet<string> = new Set(["downloaded", "total", "speed", "upSpeed", "uploaded", "peers", "seeds", "peersSeen", "stage", "connections", "items"]);

let list: Task[] = [];
let version = 0;
let byId = new Map<string, Task>();
const any = new Set<() => void>();
const perId = new Map<string, Set<() => void>>();

function notify(ids: Iterable<string> | null) {
  version++;
  if (ids) for (const id of ids) perId.get(id)?.forEach((l) => l());
  else perId.forEach((ls) => ls.forEach((l) => l()));
  any.forEach((l) => l());
}

export const taskStore = {
  get: () => list,
  /** The whole list (from "tasks" or getState). */
  set(tasks: Task[]) {
    list = tasks;
    byId = new Map(tasks.map((t) => [t.id, t]));
    notify(null);
  },
  /** Changed rows ("tasks-patch"). Returns the rows whose change is more than progress (the app's state needs them),
   * or `null` when a row is unknown (fetch the whole state). */
  patch(changed: Task[]): Task[] | null {
    if (changed.some((c) => !byId.has(c.id))) return null;
    const structural = changed.filter((c) => {
      const old = byId.get(c.id)!;
      return (Object.keys(c) as (keyof Task)[]).some((k) => !PROGRESS.has(k) && c[k] !== old[k]);
    });
    changed.forEach((c) => byId.set(c.id, c));
    list = list.map((t) => byId.get(t.id) ?? t);
    notify(changed.map((c) => c.id));
    return structural;
  },
};

function subscribeId(id: string) {
  return (l: () => void) => {
    let s = perId.get(id);
    if (!s) perId.set(id, (s = new Set()));
    s.add(l);
    return () => {
      s!.delete(l);
      if (!s!.size) perId.delete(id);
    };
  };
}

const subscribeAny = (l: () => void) => {
  any.add(l);
  return () => {
    any.delete(l);
  };
};

/** The latest version of `t` (progress included); re-renders only when this download changes. */
export function useLiveTask<T extends Task | undefined>(t: T): T {
  const id = t?.id ?? "";
  const subscribe = useMemo(() => subscribeId(id), [id]);
  const live = useSyncExternalStore(subscribe, () => (id ? byId.get(id) : undefined));
  return (live ?? t) as T;
}

/** A number worked out from the whole list (e.g. the total speed); re-renders only when it changes. */
export function useLiveNumber(of: (tasks: Task[]) => number): number {
  return useSyncExternalStore(subscribeAny, () => of(list));
}

const noSubscribe = () => () => {};

/** The latest versions of `tasks`; re-renders on any change in the list. With `when` false it follows nothing (and
 * returns `tasks` as given), so a page pays for live progress only while it needs it (sorting by progress or speed). */
export function useLiveTasks(tasks: Task[], when = true): Task[] {
  useSyncExternalStore(when ? subscribeAny : noSubscribe, () => (when ? version : 0));
  return when ? tasks.map((t) => byId.get(t.id) ?? t) : tasks;
}
