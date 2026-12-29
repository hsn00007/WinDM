// Item 1 (owner, 2026-12-27 evening; again 2026-12-28 after phase B): the Site grabber's "Download all" gives ONE
// "Download complete" pop-up and ONE sound per batch ("30 files downloaded"), not one per file. The grabber registers
// the batch's downloads here; App.tsx hands every "task-finished" to `taskFinished`, which also gives the usual
// per-file pop-up and sound for downloads outside a batch.
// Phase B: small files can end before `api.addTask` returns their id to the grabber, so a finish that no batch knows
// yet is held while a batch is still being added; the batch claims it when its id arrives (`add`), and one no batch
// claims gets its own pop-up when the last open batch is sealed.
import { api, rememberPage, type Task } from "./api";
import { cue } from "./sound";
import { notify } from "./ui/Toast";

interface Batch {
  left: Set<string>;
  /** Ids already seen in the task list: only those can be "gone" (a list sent before the batch began lacks them). */
  seen: Set<string>;
  done: number;
  dir: string;
  /** All its downloads are added: only then can it end (a fast first file mustn't end it alone). */
  sealed: boolean;
}

const batches: Batch[] = [];

/** Downloads that already finished, newest last (a few hundred kept), for ids the grabber learns after the end. */
const finished = new Map<string, Task>();
/** Finishes held back while a batch was still being added (not yet claimed by one). */
const held = new Set<string>();

/** 5.02: the grabbed page of each Site grabber download; it becomes the saved site's "Grab again" page only when the
 *  download finished fine (a failed one, e.g. an empty file, doesn't count). */
const pageOf = new Map<string, string>();
export function rememberOnSuccess(id: string, page: string | null | undefined) {
  if (!page) return;
  const t = finished.get(id);
  if (t) {
    // It ended before the grabber heard its id (phase B: the page of a fast batch was never kept).
    if (t.status === "completed") rememberPage(page);
  } else pageOf.set(id, page);
}

/** Opened before the first download is added, so a file that ends at once already counts for the batch. */
export function openBatch(dir: string) {
  const b: Batch = { left: new Set(), seen: new Set(), done: 0, dir, sealed: false };
  batches.push(b);
  return {
    add: (id: string) => {
      const t = finished.get(id);
      if (!t) b.left.add(id);
      else if (held.delete(id) && t.status === "completed") b.done++;
    },
    /** All added: it ends when its last file does (or now, when they all ended already). */
    seal: (): { count: number; dir: string } | null => {
      b.sealed = true;
      if (!batches.some((x) => !x.sealed)) {
        // Finishes no batch claimed (another download that ended meanwhile): their own pop-up now.
        for (const id of [...held]) {
          held.delete(id);
          const t = finished.get(id);
          if (t) fileFinished(t);
        }
      }
      if (b.left.size > 0) return null;
      batches.splice(batches.indexOf(b), 1);
      return { count: b.done, dir };
    },
  };
}

/** null = not part of a batch (the usual pop-up); otherwise the batch's pop-up when this was its last download
 *  (`count` files finished), or "wait" while others are still running (or a batch is still being added). */
export function finishInBatch(t: Task): null | "wait" | { count: number; dir: string } {
  finished.delete(t.id);
  finished.set(t.id, t);
  if (finished.size > 500) finished.delete(finished.keys().next().value as string);
  const page = pageOf.get(t.id);
  pageOf.delete(t.id);
  if (page && t.status === "completed") rememberPage(page);
  const i = batches.findIndex((b) => b.left.has(t.id));
  if (i < 0) {
    if (batches.some((b) => !b.sealed)) {
      held.add(t.id);
      return "wait";
    }
    return null;
  }
  const b = batches[i];
  b.left.delete(t.id);
  if (t.status === "completed") b.done++;
  if (b.left.size > 0 || !b.sealed) return "wait";
  batches.splice(i, 1);
  return { count: b.done, dir: b.dir };
}

/** Downloads removed before they finished never send "task-finished": they leave their batch so it can still end. */
export function dropGone(ids: Set<string>): { count: number; dir: string }[] {
  const ended: { count: number; dir: string }[] = [];
  for (let i = batches.length - 1; i >= 0; i--) {
    const b = batches[i];
    for (const id of [...b.left]) {
      if (ids.has(id)) b.seen.add(id);
      else if (b.seen.has(id)) b.left.delete(id);
    }
    if (b.sealed && b.left.size === 0) {
      batches.splice(i, 1);
      if (b.done > 0) ended.push({ count: b.done, dir: b.dir });
    }
  }
  return ended;
}

/** Owner, 2026-12-28 (after phase C): downloads that finish while a "Download complete" pop-up is still up join it
 *  ("3 files downloaded") instead of stacking one pop-up each. Kept until that pop-up is gone. */
const DONE_GROUP = "windm-done-group";
let group: { count: number; lastId: string } | null = null;

/** One download outside a batch: its sound and its pop-up, or it joins the one still showing, quietly (failures:
 *  errors.rs → error-logged, with their own sound). */
function fileFinished(t: Task) {
  if (t.status === "completed") {
    // One sound per group too (owner, 2026-12-28): only the download that opens the pop-up plays it.
    if (!group) cue("success");
    const onClose = () => {
      group = null;
    };
    if (!group) {
      group = { count: 1, lastId: t.id };
      notify.keyed(DONE_GROUP, "Download complete", t.fileName, { label: "Open", onClick: () => api.open(t.id, false).catch(() => {}) }, onClose);
    } else {
      group.count += 1;
      group.lastId = t.id;
      const last = t.id;
      // Several folders are possible: Open folder shows the newest file in its folder.
      notify.keyed(DONE_GROUP, "Download complete", `${group.count} files downloaded`, { label: "Open folder", onClick: () => api.open(last, true).catch(() => {}) }, onClose);
    }
  } else if (t.status === "failed") cue("error");
}

/** App.tsx: every "task-finished". */
export function taskFinished(t: Task) {
  const batch = finishInBatch(t);
  if (batch === null) fileFinished(t);
  else if (batch !== "wait") batchDone(batch);
}

/** The batch's one sound and one "Download complete" pop-up. No pop-up when every file failed: their own error
 *  pop-ups said so. */
export function batchDone(b: { count: number; dir: string }) {
  cue(b.count > 0 ? "success" : "error");
  if (b.count === 0) return;
  notify.success("Download complete", `${b.count} ${b.count === 1 ? "file" : "files"} downloaded`, { label: "Open folder", onClick: () => void api.openFolder(b.dir).catch(() => {}) });
}
