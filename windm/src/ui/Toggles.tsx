// Checkbox, switch and radio group from Animate UI (owner, v1.9.2 phase 3, FEEDBACK #92: "update all the checkboxes,
// switches and radio groups, anywhere"). The look and motion are Animate UI's, copied from their docs pages
// (src/components/animate-ui/ui/*: https://animate-ui.com/docs/primitives/radix-ui/checkbox, …/switch,
// …/radio-group). These wrappers only keep the props WinDM's pages already pass (Fluent-style `onChange(e, data)`,
// `label`), add the label and the Cuelume sound. Sources for every UI piece: docs/UI_SOURCES.md.
import type { CSSProperties, MouseEvent, ReactNode } from "react";
import { Checkbox as AnimateCheckbox } from "@/components/animate-ui/ui/checkbox";
import { Switch as AnimateSwitch } from "@/components/animate-ui/ui/switch";
import { RadioGroup as AnimateRadioGroup, RadioGroupItem } from "@/components/animate-ui/ui/radio-group";
import { cn } from "@/lib/utils";

type Checked = boolean | "mixed";
/** Fluent's slot form (`{ className, style, children }`) or plain content. */
type LabelProp = ReactNode | { className?: string; style?: CSSProperties; children?: ReactNode };
const labelParts = (l: LabelProp) =>
  l && typeof l === "object" && !Array.isArray(l) && "children" in (l as object) && !("$$typeof" in (l as object))
    ? (l as { className?: string; style?: CSSProperties; children?: ReactNode })
    : { children: l as ReactNode };

export function Checkbox({
  checked,
  onChange,
  onClick,
  label,
  className,
  style,
  disabled,
  tabIndex,
  "aria-label": ariaLabel,
}: {
  checked?: Checked;
  onChange?: (e: MouseEvent | null, data: { checked: Checked }) => void;
  onClick?: (e: MouseEvent) => void;
  label?: LabelProp;
  className?: string;
  style?: CSSProperties;
  disabled?: boolean;
  tabIndex?: number;
  "aria-label"?: string;
  /** Fluent's indicator slot: no longer used (Animate UI draws its own). */
  indicator?: unknown;
}) {
  const l = labelParts(label);
  const box = (
    <AnimateCheckbox
      checked={checked === "mixed" ? "indeterminate" : !!checked}
      onCheckedChange={(v) => onChange?.(null, { checked: v === "indeterminate" ? "mixed" : v })}
      onClick={(e: MouseEvent) => onClick?.(e)}
      disabled={disabled}
      tabIndex={tabIndex}
      aria-label={ariaLabel}
      data-cuelume-toggle=""
    />
  );
  if (!l.children) return <span className={cn("inline-flex items-center", className)} style={style}>{box}</span>;
  return (
    <label className={cn("inline-flex items-center gap-2 cursor-pointer select-none", disabled && "opacity-50 cursor-default", className)} style={style}>
      {box}
      <span className={l.className} style={l.style}>
        {l.children}
      </span>
    </label>
  );
}

export function Switch({
  checked,
  onChange,
  label,
  labelPosition = "after",
  className,
  disabled,
  "aria-label": ariaLabel,
}: {
  checked?: boolean;
  onChange?: (e: null, data: { checked: boolean }) => void;
  label?: ReactNode;
  labelPosition?: "before" | "after";
  className?: string;
  disabled?: boolean;
  "aria-label"?: string;
}) {
  const sw = <AnimateSwitch checked={!!checked} onCheckedChange={(v) => onChange?.(null, { checked: v })} disabled={disabled} aria-label={ariaLabel ?? (typeof label === "string" ? label : undefined)} data-cuelume-toggle="" />;
  if (!label) return <span className={cn("inline-flex items-center", className)}>{sw}</span>;
  return (
    <label className={cn("inline-flex items-center gap-3 cursor-pointer select-none", disabled && "opacity-50 cursor-default", className)}>
      {labelPosition === "before" && <span>{label}</span>}
      {sw}
      {labelPosition === "after" && <span>{label}</span>}
    </label>
  );
}

export function RadioGroup({ value, onChange, className, children, "aria-label": ariaLabel }: { value?: string; onChange?: (e: null, data: { value: string }) => void; className?: string; children: ReactNode; "aria-label"?: string }) {
  return (
    <AnimateRadioGroup value={value} onValueChange={(v) => onChange?.(null, { value: v })} className={cn("gap-0", className)} aria-label={ariaLabel}>
      {children}
    </AnimateRadioGroup>
  );
}

/** One choice: Animate UI's radio item with its label (a whole row can be the label). */
export function Radio({ value, label, className, disabled }: { value: string; label?: LabelProp; className?: string; disabled?: boolean; indicator?: unknown }) {
  const l = labelParts(label);
  return (
    <label className={cn("flex items-center gap-2 cursor-pointer select-none", disabled && "opacity-50 cursor-default", className)}>
      <RadioGroupItem value={value} disabled={disabled} data-cuelume-select="" data-cuelume-emphasis="subtle" />
      {l.children && (
        <span className={l.className} style={l.style}>
          {l.children}
        </span>
      )}
    </label>
  );
}
