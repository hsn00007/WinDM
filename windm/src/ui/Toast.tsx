// Toasts: Animate UI's toast (owner, v1.9.2 phase 3, FEEDBACK #92; copied from
// https://animate-ui.com/docs/primitives/base-ui/toast into src/components/animate-ui/ui/toast.tsx), with its icon per
// kind (done, failed, info). Owner's choice (2026-11-26): a toast when a download finishes, fails, is added to the list,
// and when something is copied or saved. The main window mounts <Toaster />; `notify` works from anywhere in it.
import { toast, Toaster as AnimateToaster } from "@/components/animate-ui/ui/toast";

type Action = { label: string; onClick: () => void };
// Clicking a toast's button does what it says and closes the toast (found testing v1.9.3: "Link copied" stayed up
// behind the Add download dialog).
const add = (type: "success" | "error" | "info", title: string, description?: string, action?: Action, timeout = 5000) => {
  const id: string = toast.add({
    type,
    title,
    description,
    timeout,
    actionProps: action
      ? {
          children: action.label,
          onClick: () => {
            action.onClick();
            toast.close(id);
          },
        }
      : undefined,
  });
  return id;
};

export const notify = {
  success: (title: string, description?: string, action?: Action) => add("success", title, description, action),
  error: (title: string, description?: string, action?: Action) => add("error", title, description, action, 8000),
  info: (title: string, description?: string, action?: Action) => add("info", title, description, action),
};

/** A toast that stays until it's answered or its time runs out; `onClose` runs once either way. `id` keeps one at a
 * time (a new one with the same id replaces it). */
export function ask(o: { id: string; title: string; description?: string; action: Action; timeout: number; onClose: () => void }) {
  toast.close(o.id);
  toast.add({
    id: o.id,
    type: "info",
    title: o.title,
    description: o.description,
    timeout: o.timeout,
    actionProps: {
      children: o.action.label,
      onClick: () => {
        o.action.onClick();
        toast.close(o.id);
      },
    },
    onClose: o.onClose,
  });
}

export function Toaster() {
  return <AnimateToaster />;
}
