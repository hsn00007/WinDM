// Dialogs: Animate UI's dialog (owner, v1.9.2 phase 3, FEEDBACK #92: "use these dialog boxes everywhere"; copied from
// https://animate-ui.com/docs/primitives/radix-ui/dialog into src/components/animate-ui/ui/dialog.tsx): their overlay,
// open / close motion, surface, close button and footer band. The props stay WinDM's (title, footer, width).
// Fluent controls inside render outside Fluent's provider (Radix portal): the dialog carries the provider's theme class
// so they keep their colors (`ThemeShell`).
import { makeStyles, tokens, useThemeClassName } from "@fluentui/react-components";
import { Dialog as AnimateDialog, DialogContent as AnimateDialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/animate-ui/ui/dialog";
import { cn } from "@/lib/utils";
import type { CSSProperties, ReactNode } from "react";
import { c } from "../theme";
import { toastJustClosed } from "./Toast";

const useStyles = makeStyles({
  // Long names without spaces wrap inside the dialog instead of scrolling sideways (FEEDBACK #35).
  body: { padding: "8px 20px 20px", display: "flex", flexDirection: "column", gap: "12px", overflowY: "auto", overflowX: "hidden", overflowWrap: "anywhere", minWidth: 0, maxHeight: "calc(100vh - 200px)" },
});

const useRowStyles = makeStyles({
  row: { display: "grid", gridTemplateColumns: "88px 1fr", alignItems: "center", columnGap: "12px" },
  label: { color: c.text3, fontSize: tokens.fontSizeBase300 },
  under: { gridColumn: "2", color: c.text3, fontSize: tokens.fontSizeBase200 },
});

/** A dialog form row: grey label on the left, the control on the right (Figma "Add download"). */
export function DialogRow({ label, children, note }: { label?: string; children: ReactNode; note?: ReactNode }) {
  const s = useRowStyles();
  return (
    <div className={s.row}>
      <span className={s.label}>{label}</span>
      {children}
      {note && <span className={s.under}>{note}</span>}
    </div>
  );
}

export function Dialog({
  open,
  onClose,
  title,
  footer,
  width = 560,
  children,
}: {
  open: boolean;
  onClose: () => void;
  title: ReactNode;
  footer?: ReactNode;
  width?: number;
  children: ReactNode;
}) {
  const s = useStyles();
  return (
    <AnimateDialog open={open} onOpenChange={(o) => !o && onClose()}>
      <DialogShell className="gap-0 p-0 sm:max-w-none" style={{ maxWidth: `min(${width}px, calc(100vw - 48px))` }}>
        <DialogHeader className="px-5 pt-5 pb-2 pr-12">
          <DialogTitle className="text-base font-semibold">{title}</DialogTitle>
        </DialogHeader>
        <div className={s.body}>{children}</div>
        {footer && <DialogFooter className="m-0 rounded-b-xl px-5 py-3.5">{footer}</DialogFooter>}
      </DialogShell>
    </AnimateDialog>
  );
}

/** Animate UI's dialog surface with Fluent's theme class (for the Fluent controls inside). Use inside `Dialog` from
 * @/components/animate-ui/ui/dialog for custom dialogs (previews, editors). */
/** Fix 9: a click on a toast (its Open folder, its close) isn't a click outside: the dialog stays open, its changes kept.
 *  Fix 6.08: nor is a click where a toast was a moment ago (it slides away as it closes). */
const keepOpenForToasts = (e: { target: EventTarget | null; preventDefault: () => void }) => {
  if ((e.target instanceof Element && e.target.closest("[data-windm-toast]")) || toastJustClosed()) e.preventDefault();
};

export function DialogShell({ className, style, children, "aria-label": ariaLabel, showCloseButton = true }: { className?: string; style?: CSSProperties; children: ReactNode; "aria-label"?: string; showCloseButton?: boolean }) {
  const theme = useThemeClassName();
  return (
    <AnimateDialogContent className={cn(theme, className)} style={style} aria-label={ariaLabel} aria-describedby={undefined} showCloseButton={showCloseButton} onInteractOutside={keepOpenForToasts}>
      {children}
    </AnimateDialogContent>
  );
}
export { AnimateDialog as DialogRoot };
