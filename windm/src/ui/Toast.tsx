// Toasts: Animate UI's toast (owner, v1.9.2 phase 3, FEEDBACK #92; copied from
// https://animate-ui.com/docs/primitives/base-ui/toast into src/components/animate-ui/ui/toast.tsx), with its icon per
// kind (done, failed, info). Owner's choice (2026-11-26): a toast when a download finishes, fails, is added to the list,
// and when something is copied or saved. The main window mounts <Toaster />; `notify` works from anywhere in it.
// Owner, 2026-12-20: every top alert bar became a toast, and the toast is laid out as the owner chose: icon, bold title,
// one plain line under it, the button under the text, close at the top right; solid, with a shadow so it stands out.
// The parts are Animate UI's; only the order is WinDM's (the copied file keeps its own list as shipped).
import { useEffect, useRef, useState, type Dispatch, type ReactNode, type SetStateAction } from "react";
import {
  toast,
  Toast,
  ToastAction,
  ToastClose,
  ToastContent,
  ToastDescription,
  ToastPortal,
  ToastProvider,
  ToastTitle,
  ToastViewport,
  useToastManager,
} from "@/components/animate-ui/ui/toast";
import { Button } from "@/components/ui/button";
// Solid icons (owner, 2026-12-20: "use Fluent filled"; free Hugeicons has outline only).
import { CheckmarkCircle20Filled, ErrorCircle20Filled, Info20Filled, Warning20Filled } from "@fluentui/react-icons";

type Kind = "success" | "error" | "info" | "warning";
type Action = { label: string; onClick: () => void };

// Clicking a toast's button does what it says and closes the toast (found testing v1.9.3: "Link copied" stayed up
// behind the Add download dialog).
const actionProps = (id: () => string, action?: Action) =>
  action
    ? {
        children: action.label,
        onClick: () => {
          action.onClick();
          toast.close(id());
        },
      }
    : undefined;

// Fix 6.08: a toast that closes slides down out of its place (0.2 s). A second click on its X (a double-click) then
// landed on the dimmed layer under Settings / the Scheduler (or a dialog's) and closed that too. Those layers ignore a
// click for a moment after a toast's X is clicked (longer than a double-click). A-2 (owner, 2026-12-27): only after
// the X; a toast that closes by itself (its time ran out) doesn't block the next click.
let closedAt = -Infinity;
const noteClose = () => {
  closedAt = performance.now();
};
export const toastJustClosed = () => performance.now() - closedAt < 600;

// Q-5 (owner, 2026-12-28): a message that must be read ("Countdown cancelled") stays the front pop-up for its time: a
// pop-up that comes after it (a small file's "Download complete" a moment later) goes behind it in the pile instead of
// covering it. Both stay in the pile; hovering it shows them one above the other.
let onTop: { title: string; description?: ReactNode; type: Kind; until: number; id: string } | null = null;
let onTopN = 0;
function raiseOnTop() {
  const t = onTop;
  if (!t) return;
  const left = t.until - Date.now();
  const old = t.id;
  t.id = `windm-on-top-${++onTopN}`;
  toast.close(old);
  if (left < 1000) return void (onTop = null);
  addOnTop(t, left);
}
/** Its X (or its time running out) ends it: it isn't raised again. A close by `raiseOnTop` itself doesn't count. */
function addOnTop(t: NonNullable<typeof onTop>, ms: number) {
  const id = t.id;
  toast.add({ id, type: t.type, title: t.title, description: t.description, timeout: ms, onClose: () => void (onTop?.id === id && (onTop = null)) });
}

const add = (type: Kind, title: string, description?: ReactNode, action?: Action, timeout = 5000) => {
  let id = "";
  id = toast.add({ type, title, description, timeout, actionProps: actionProps(() => id, action) });
  raiseOnTop();
  return id;
};

export const notify = {
  success: (title: string, description?: ReactNode, action?: Action) => add("success", title, description, action),
  error: (title: string, description?: ReactNode, action?: Action) => add("error", title, description, action, 8000),
  info: (title: string, description?: ReactNode, action?: Action) => add("info", title, description, action),
  /** One pop-up kept under `id`: a second call while it is still up changes it in place and starts its time again
   *  (Base UI's toast store does that for an existing id, no close / reopen). `onClose` runs when it is gone. */
  keyed: (id: string, title: string, description: ReactNode, action: Action, onClose: () => void) => {
    toast.add({ id, type: "success", title, description, timeout: 5000, actionProps: actionProps(() => id, action), onClose });
    raiseOnTop();
  },
  /** Q-5: stays the front pop-up for `ms` even when others come after it. */
  onTop: (type: Kind, title: string, description?: ReactNode, ms = 8000) => {
    const was = onTop;
    onTop = { type, title, description, until: Date.now() + ms, id: `windm-on-top-${++onTopN}` };
    if (was) toast.close(was.id);
    addOnTop(onTop, ms);
  },
  /** Marked like the refused-link pop-up: amber icon and edge (NEXT_CHANGES 22, no English transcript). */
  warning: (title: string, description?: ReactNode) => toast.add({ type: "warning", title, description, timeout: 8000, data: { edge: true } }),
};

/** A toast that stays until it's answered or its time runs out; `onClose` runs once either way. `id` keeps one at a
 * time (a new one with the same id replaces it). `timeout` 0 = until closed. */
export function ask(o: { id: string; type?: Kind; title: string; description?: ReactNode; action: Action; timeout: number; onClose?: () => void }) {
  toast.close(o.id);
  toast.add({
    id: o.id,
    type: o.type ?? "info",
    title: o.title,
    description: o.description,
    timeout: o.timeout,
    actionProps: actionProps(() => o.id, o.action),
    onClose: () => o.onClose?.(),
  });
}

/** A refused link's message (the link rule: web page / torrent / download link / not a web address / only one link). */
export type LinkNote = { text: string; label?: string; run?: () => void } | null;
const LINK_NOTE = "windm-link-note";

/** Owner, 2026-12-28 (after phase A): a refused link's message was a banner under the link box that pushed the page
 *  down. It is a pop-up at the bottom now, in the toasts' place (one at a time, the page never moves), marked as a
 *  warning by its amber edge and icon, with the "Open in …" button inside. `note` null closes it; the pop-up closing
 *  (its X, its time, its button) clears `note` again. `focus` puts the focus back in the link box (it stays there). */
export function useLinkNoteToast(note: LinkNote, setNote: Dispatch<SetStateAction<LinkNote>>, focus?: () => void) {
  const focusRef = useRef(focus);
  focusRef.current = focus;
  useEffect(() => {
    if (!note) return void toast.close(LINK_NOTE);
    const mine = note;
    toast.close(LINK_NOTE);
    toast.add({
      id: LINK_NOTE,
      type: "warning",
      title: note.text,
      timeout: 8000,
      data: { edge: true },
      actionProps: note.run && note.label ? actionProps(() => LINK_NOTE, { label: note.label, onClick: note.run }) : undefined,
      // Only this message's own close clears it (a newer one with the same id replaces it).
      onClose: () => setNote((cur) => (cur === mine ? null : cur)),
    });
    focusRef.current?.();
  }, [note, setNote]);
  useEffect(() => () => toast.close(LINK_NOTE), []);
}

/** Change an open toast's text in place (a countdown). */
export const updateToast = (id: string, description: ReactNode) => toast.update(id, { description });
export const closeToast = (id: string) => toast.close(id);

const icons = { success: CheckmarkCircle20Filled, info: Info20Filled, warning: Warning20Filled, error: ErrorCircle20Filled };
const tint: Record<Kind, string> = {
  success: "text-(--windm-success)",
  info: "",
  // Amber (owner, 2026-12-20): Fluent's marigold, primary on dark, shade20 on light (readable on white).
  warning: "text-[#b27c00] dark:text-[#eaa300]",
  error: "text-destructive",
};

function KindIcon({ type }: { type?: string }) {
  const Icon = icons[type as Kind];
  if (!Icon) return null;
  return (
    <span data-slot="toast-icon" className={`shrink-0 ${tint[type as Kind]}`}>
      <Icon style={{ width: 20, height: 20, display: "block" }} aria-hidden="true" />
    </span>
  );
}

function List() {
  const { toasts } = useToastManager();
  return toasts.map((t) => (
    // A refused link's pop-up (useLinkNoteToast): an amber edge on its left so it reads as a warning.
    <Toast key={t.id} toast={t} data-windm-toast="" className={(t.data as { edge?: boolean } | undefined)?.edge ? "border-l-4 border-l-[#b27c00] dark:border-l-[#eaa300]" : undefined}>
      <ToastContent className="items-start gap-3 py-3.5 pr-3 pl-4">
        <KindIcon type={t.type} />
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <ToastTitle className="font-semibold" />
          <ToastDescription />
          {t.actionProps && <ToastAction className="mt-2.5 self-start" render={<Button variant="secondary" size="sm" />} />}
        </div>
        <ToastClose className="-mt-1.5 text-popover-foreground" onClick={noteClose} />
      </ToastContent>
    </Toast>
  ));
}

// Phase B (owner, 2026-12-28): with 5 downloads ending at once, hovering the stack showed 3 and the others couldn't be
// reached. Base UI's toast shows `limit` toasts (default 3) and hides older ones (data-limited). The limit is now as
// many as fit the window's height when the stack opens on hover (a toast with a button is about 112 px with its gap).
export const toastLimit = (height: number) => Math.max(3, Math.floor((height - 32) / 112));

export function Toaster() {
  const [limit, setLimit] = useState(() => toastLimit(window.innerHeight));
  useEffect(() => {
    const onResize = () => setLimit(toastLimit(window.innerHeight));
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  return (
    // No countdown line along the bottom (owner, 2026-12-20); it still closes on time.
    <ToastProvider toastManager={toast} progressBar={false} limit={limit}>
      <ToastPortal>
        <ToastViewport>
          <List />
        </ToastViewport>
      </ToastPortal>
    </ToastProvider>
  );
}
