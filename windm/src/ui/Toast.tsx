// Toasts: Animate UI's toast (owner, v1.9.2 phase 3, FEEDBACK #92; copied from
// https://animate-ui.com/docs/primitives/base-ui/toast into src/components/animate-ui/ui/toast.tsx), with its icon per
// kind (done, failed, info). Owner's choice (2026-11-26): a toast when a download finishes, fails, is added to the list,
// and when something is copied or saved. The main window mounts <Toaster />; `notify` works from anywhere in it.
// Owner, 2026-12-20: every top alert bar became a toast, and the toast is laid out like Claude's own: icon, bold title,
// one plain line under it, the button under the text, close at the top right; solid, with a shadow so it stands out.
// The parts are Animate UI's; only the order is WinDM's (the copied file keeps its own list as shipped).
import type { ReactNode } from "react";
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
// Solid icons like Claude's toast (owner, 2026-12-20: "use Fluent filled"; free Hugeicons has outline only).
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

const add = (type: Kind, title: string, description?: ReactNode, action?: Action, timeout = 5000) => {
  let id = "";
  id = toast.add({ type, title, description, timeout, actionProps: actionProps(() => id, action) });
  return id;
};

export const notify = {
  success: (title: string, description?: ReactNode, action?: Action) => add("success", title, description, action),
  error: (title: string, description?: ReactNode, action?: Action) => add("error", title, description, action, 8000),
  info: (title: string, description?: ReactNode, action?: Action) => add("info", title, description, action),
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
    onClose: o.onClose,
  });
}

/** Change an open toast's text in place (a countdown). */
export const updateToast = (id: string, description: ReactNode) => toast.update(id, { description });
export const closeToast = (id: string) => toast.close(id);

const icons = { success: CheckmarkCircle20Filled, info: Info20Filled, warning: Warning20Filled, error: ErrorCircle20Filled };
const tint: Record<Kind, string> = {
  success: "text-(--windm-success)",
  info: "",
  // Amber like Claude's (owner, 2026-12-20): Fluent's marigold, primary on dark, shade20 on light (readable on white).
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
    <Toast key={t.id} toast={t} data-windm-toast="">
      <ToastContent className="items-start gap-3 py-3.5 pr-3 pl-4">
        <KindIcon type={t.type} />
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <ToastTitle className="font-semibold" />
          <ToastDescription />
          {t.actionProps && <ToastAction className="mt-2.5 self-start" render={<Button variant="secondary" size="sm" />} />}
        </div>
        <ToastClose className="-mt-1.5 text-popover-foreground" />
      </ToastContent>
    </Toast>
  ));
}

export function Toaster() {
  return (
    // No countdown line along the bottom (owner, 2026-12-20: Claude's toast has none); it still closes on time.
    <ToastProvider toastManager={toast} progressBar={false}>
      <ToastPortal>
        <ToastViewport>
          <List />
        </ToastViewport>
      </ToastPortal>
    </ToastProvider>
  );
}
