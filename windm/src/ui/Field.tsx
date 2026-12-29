// v2 Field (Figma "Field — text, search, number, dropdown"): filled, borderless, 28 px, 8 px corners, white 4 %.
import { Input, makeStyles, mergeClasses, SpinButton } from "@fluentui/react-components";
import type { InputProps, SpinButtonProps } from "@fluentui/react-components";
import { Children, isValidElement, useEffect, useRef, useState, type CSSProperties, type MouseEvent, type ReactElement, type ReactNode } from "react";
import { flushSync } from "react-dom";
import { Popover, PopoverAnchor, PopoverContent } from "@/components/animate-ui/ui/popover";
import { Select as AnimateSelect, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/animate-ui/ui/select";
import { cn } from "@/lib/utils";
import { FROST } from "./frost";
import { useScreenPadding } from "./screen";
import { c, size } from "../theme";
import { I, selectChevron } from "../icons";

const useStyles = makeStyles({
  field: {
    height: size.control,
    minHeight: size.control,
    borderRadius: size.radius,
    backgroundColor: c.field,
    border: "none",
    paddingInline: "10px",
    columnGap: "8px",
    fontSize: "13px",
    "& input": { fontSize: "13px", lineHeight: "18px", paddingInline: 0 },
    "& button": { fontSize: "13px", lineHeight: "18px", whiteSpace: "nowrap", paddingInlineStart: 0 },
    "& input::placeholder": { color: c.placeholder },
    "::after": { display: "none" },
    ":hover": { backgroundColor: c.hover },
    ":focus-within": { backgroundColor: c.field },
  },
  icon: { display: "flex", color: c.text3 },
  // The arrows' own 24 px buttons already leave room: the field ends 3 px after them, so the arrows sit as far
  // from the right edge as the number from the left (owner, FEEDBACK #51).
  number: { paddingInlineEnd: "3px" },
  // The drop-down's inner button already has 10 px at the right: no second 10 px around it (chevron 10 px from the
  // edge like the text on the left, FEEDBACK #51).
  select: { paddingInlineEnd: 0 },
  // Time field: "16 : 15" with the arrows at the right (owner's Settings Figma).
  time: { display: "inline-flex", alignItems: "center", columnGap: "2px", width: "120px", boxSizing: "border-box", paddingInlineEnd: "6px", color: c.text, cursor: "default" },
  timeAp: { width: "24px", marginLeft: "4px", caretColor: "transparent", cursor: "default" },
  // Time picker columns (Windows 11 time picker look: hour · minute · AM/PM), rows 28 px like the drop-down's items.
  timeCol: { height: "196px", width: "52px", overflowY: "auto", display: "flex", flexDirection: "column", gap: "2px", padding: "0 2px", scrollbarWidth: "none", "::-webkit-scrollbar": { display: "none" } },
  timeItem: { flexShrink: 0, height: "28px", borderRadius: "6px", display: "flex", alignItems: "center", justifyContent: "center", fontSize: "13px", color: c.text, cursor: "default", fontVariantNumeric: "tabular-nums", ":hover": { backgroundColor: c.hover } },
  timeItemOn: { backgroundColor: "var(--windm-accent)", color: "var(--windm-accent-text)", ":hover": { backgroundColor: "var(--windm-accent)" } },
  timePart: { width: "20px", border: "none", outline: "none", background: "transparent", color: "inherit", font: "inherit", fontSize: "13px", lineHeight: "18px", textAlign: "center", padding: 0, borderRadius: "4px", ":focus": { backgroundColor: c.hover } },
  timeColon: { color: c.text2, padding: "0 1px" },
  arrows: { position: "relative", display: "flex", marginLeft: "auto", color: c.text2 },
  arrowHalf: { position: "absolute", left: 0, right: 0, height: "50%", border: "none", background: "transparent", padding: 0, cursor: "default" },
  arrowUp: { top: 0 },
  arrowDown: { bottom: 0 },
  // Color field: swatch 16 px (4 px corners, white 15 % line), hex, UnfoldMore.
  color: { display: "inline-flex", alignItems: "center", width: "200px", boxSizing: "border-box", paddingInline: "6px 8px", color: c.text },
  swatch: { width: "16px", height: "16px", borderRadius: "4px", border: "1px solid rgba(255, 255, 255, 0.15)", padding: 0, flexShrink: 0, cursor: "pointer" },
  hiddenPicker: { position: "absolute", width: 0, height: 0, opacity: 0, pointerEvents: "none" },
  hex: { flex: 1, minWidth: 0, border: "none", outline: "none", background: "transparent", color: "inherit", font: "inherit", fontSize: "13px", lineHeight: "18px", padding: 0 },
  unfold: { display: "flex", color: c.text2, cursor: "pointer" },
  // Field · labelled (Figma 97:13917): padding 8, gap 6, label Small 12/16 tertiary, value Body 13/18.
  labelled: { paddingInline: "8px", columnGap: "6px", minWidth: 0 },
  inLabel: { fontSize: "12px", lineHeight: "16px", color: c.text3, cursor: "ew-resize", userSelect: "none", whiteSpace: "nowrap" },
  unit: { fontSize: "13px", lineHeight: "18px", color: c.text3 },
});

/** "Field · labelled" (Figma 97:13917, owner 2026-11-28, SVG editor): a number with a short label inside (W, H,
 *  Stroke, Padding), like Figma's own inputs. Type a number, or drag on the label (1 step per 2 px). Empty = no value
 *  (the placeholder, e.g. "As it is"). */
export function LabelledField({
  label,
  value,
  onChange,
  placeholder,
  unit,
  min = 0,
  max = 99999,
  step = 1,
  className,
}: {
  label: string;
  value: number | null | undefined;
  onChange: (v: number | undefined) => void;
  placeholder?: string;
  unit?: string;
  min?: number;
  max?: number;
  step?: number;
  className?: string;
}) {
  const s = useStyles();
  const [text, setText] = useState(value == null ? "" : String(value));
  const [typing, setTyping] = useState(false);
  useEffect(() => {
    if (!typing) setText(value == null ? "" : String(value));
  }, [value, typing]);
  const clamp = (n: number) => Math.min(max, Math.max(min, Math.round(n / step) * step));
  const drag = (e: { currentTarget: HTMLSpanElement; pointerId: number; clientX: number }) => {
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    const x0 = e.clientX;
    const v0 = value ?? 0;
    const move = (m: PointerEvent) => onChange(clamp(v0 + Math.round((m.clientX - x0) / 2) * step));
    const up = () => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
  };
  return (
    <Input
      appearance="filled-lighter"
      className={mergeClasses(s.field, s.labelled, className)}
      aria-label={label}
      inputMode="decimal"
      value={text}
      placeholder={placeholder}
      contentBefore={
        <span className={s.inLabel} onPointerDown={drag}>
          {label}
        </span>
      }
      contentAfter={unit && text !== "" ? <span className={s.unit}>{unit}</span> : undefined}
      onFocus={() => setTyping(true)}
      onBlur={() => setTyping(false)}
      onChange={(_, d) => {
        setText(d.value);
        const n = parseFloat(d.value);
        onChange(d.value.trim() === "" || isNaN(n) ? undefined : clamp(n));
      }}
    />
  );
}

export function Field({ search, className, ...p }: InputProps & { search?: boolean }) {
  const s = useStyles();
  return (
    <Input
      {...p}
      appearance="filled-lighter"
      contentBefore={search ? <span className={s.icon}><I.Search size={14} /></span> : p.contentBefore}
      className={mergeClasses(s.field, className)}
    />
  );
}

export function NumberField({ className, ...p }: SpinButtonProps) {
  const s = useStyles();
  // S-12: Fluent's arrow buttons step from the last number the box was given, not from one just typed (250 typed, up
  // → 576 instead of 314): with a `value` from WinDM the typed text reaches onChange in the same press, too late for
  // the step (the arrow keys pass the typed text, the buttons don't; react-spinbutton `useSpinButton`). Leaving the
  // box first hands the typed number over, and flushSync lets the box take it before the button steps from it.
  const takeTyped = (e: MouseEvent<HTMLSpanElement>) => {
    const box = e.currentTarget.querySelector("input");
    if (box && document.activeElement === box && (e.target as HTMLElement).closest("button")) flushSync(() => box.blur());
  };
  return <SpinButton {...p} root={{ onMouseDownCapture: takeTyped }} appearance="filled-lighter" className={mergeClasses(s.field, s.number, className)} />;
}

/** The number in a NumberField's typed text (its onChange `displayValue`): a decimal comma counts as a point (6.10:
 *  "1,5" went back to the old number without a word). Not a number: NaN, as `Number()` gives. */
export const numberText = (text?: string) => Number(String(text ?? "").trim().replace(",", "."));

const SELECT_LOOK =
  "min-w-0 border-0 py-0 pl-2.5 pr-2 text-[13px] leading-[18px] data-[size=sm]:rounded-lg bg-(--v2-field) dark:bg-(--v2-field) hover:bg-(--v2-hover) dark:hover:bg-(--v2-hover) [&_svg]:text-(--v2-text2)";

/** A choice in a Select. Only carries its value and label; Select draws it as Animate UI's item. */
export function Option(_: { value: string; text?: string; children?: ReactNode; disabled?: boolean }) {
  return null;
}

/** Drop-downs: Animate UI's select (owner, v1.9.2 phase 3, FEEDBACK #92; https://animate-ui.com/docs/primitives/radix-ui/select,
 * copied to src/components/animate-ui/ui/select.tsx), at its small size (28 px, WinDM's control height). The props are
 * the ones WinDM's pages already pass (Fluent Dropdown's `value` / `selectedOptions` / `onOptionSelect`). */
export function Select({
  value,
  selectedOptions,
  onOptionSelect,
  children,
  className,
  style,
  disabled,
  placeholder,
  chevron,
  onOpenChange,
  "aria-label": ariaLabel,
}: {
  /** The list opened / closed (3.03: the Speed flyout window grows for it). */
  onOpenChange?: (open: boolean) => void;
  /** "down": a plain down arrow instead of the up-down one (the speed boxes' unit, owner 2026-11-28). */
  chevron?: "down";
  value?: string;
  selectedOptions?: string[];
  onOptionSelect?: (e: null, data: { optionValue?: string; optionText?: string }) => void;
  children?: ReactNode;
  className?: string;
  style?: CSSProperties;
  disabled?: boolean;
  placeholder?: string;
  "aria-label"?: string;
  /** Fluent's listbox slot: no longer used. */
  listbox?: unknown;
}) {
  const options = Children.toArray(children).filter(isValidElement) as ReactElement<{ value: string; text?: string; children?: ReactNode; disabled?: boolean }>[];
  const picked = selectedOptions?.[0];
  const pad = useScreenPadding();
  return (
    <AnimateSelect
      value={picked}
      disabled={disabled}
      onOpenChange={onOpenChange}
      onValueChange={(v) => {
        const o = options.find((x) => x.props.value === v);
        onOptionSelect?.(null, { optionValue: v, optionText: o?.props.text ?? (typeof o?.props.children === "string" ? o.props.children : undefined) });
      }}
    >
      {/* One field look (owner, v1.9.9 test #5; Figma "Drop-down"): filled like the text / number / time fields, no
          border, 8 px corners, 13 px text, padding 10 / 8, chevron in secondary text. Measured before: 6 px corners,
          a 0.8 px border, 14 px text and Animate UI's input/30 fill. */}
      <SelectTrigger size="sm" icon={chevron === "down" ? selectChevron : undefined} className={cn(SELECT_LOOK, className)} style={style} aria-label={ariaLabel} data-cuelume-select="" data-cuelume-emphasis="subtle">
        <SelectValue placeholder={placeholder}>{value}</SelectValue>
      </SelectTrigger>
      <SelectContent position="popper" className={cn("max-h-80", FROST)} collisionPadding={pad}>
        {options.map((o) => (
          <SelectItem key={o.props.value} value={o.props.value} disabled={o.props.disabled} data-cuelume-select="" data-cuelume-emphasis="subtle">
            {o.props.children}
          </SelectItem>
        ))}
      </SelectContent>
    </AnimateSelect>
  );
}

/** "HH:MM" (24-hour, as stored) → "8:00 AM", the way Windows' clock writes it (owner, v1.9.9 test: 12-hour
 * everywhere, no leading zero in text). */
export function time12(hhmm: string) {
  const [h0, m0] = hhmm.split(":").map((n) => parseInt(n, 10));
  const h = Number.isFinite(h0) ? ((h0 % 24) + 24) % 24 : 0;
  const m = Number.isFinite(m0) ? m0 : 0;
  return `${h % 12 === 0 ? 12 : h % 12}:${String(m).padStart(2, "0")} ${h < 12 ? "AM" : "PM"}`;
}

/** Time field (owner, Q8 and the Settings Figma "16 : 15"; v1.9.9 test #4: 12-hour with AM/PM): one 28 px field
 * "08 : 00 AM" with three parts. The arrows on the right (or ↑ ↓) change the part that was clicked last; typing works
 * too (A / P for the last part). A click on the field also opens a picker under it with three columns (hour · minute ·
 * AM/PM, like the Windows 11 time picker, owner's pick); a click on a value sets it at once. Value "HH:MM", 24-hour. */
export function TimeField({ value, onChange, label }: { value: string; onChange: (hhmm: string) => void; label?: string }) {
  const s = useStyles();
  const [h0, m0] = value.split(":").map((n) => parseInt(n, 10));
  const h = Number.isFinite(h0) ? ((h0 % 24) + 24) % 24 : 0;
  const m = Number.isFinite(m0) ? ((m0 % 60) + 60) % 60 : 0;
  const pm = h >= 12;
  const h12 = h % 12 === 0 ? 12 : h % 12;
  const [part, setPart] = useState<"h" | "m" | "ap">("h");
  const [draft, setDraftState] = useState<{ part: "h" | "m"; text: string } | null>(null);
  // Read by `commit` on blur: moving to the next part blurs this one in the same event, before React has the new draft.
  const draftNow = useRef(draft);
  const setDraft = (d: typeof draft) => {
    draftNow.current = d;
    setDraftState(d);
  };
  const [open, setOpen] = useState(false);
  const screenPad = useScreenPadding();
  const pad = (n: number) => String(n).padStart(2, "0");
  const put = (nh: number, nm: number) => onChange(`${pad(((nh % 24) + 24) % 24)}:${pad(((nm % 60) + 60) % 60)}`);
  const to24 = (hour12: number, isPm: boolean) => (hour12 % 12) + (isPm ? 12 : 0);
  const step = (d: number, which = part) => (which === "h" ? put(h + d, m) : which === "m" ? put(h, m + d) : put(h + 12, m));
  // Q-7 (owner, 2026-12-28): typing sets the time from the keyboard like Windows' own time boxes: once a part is
  // complete (two digits, or one digit no other digit can follow: hours 2-9, minutes 6-9) it is saved and the next
  // part gets the cursor (hours → minutes → AM/PM).
  const hourBox = useRef<HTMLInputElement>(null);
  const minuteBox = useRef<HTMLInputElement>(null);
  const apBox = useRef<HTMLInputElement>(null);
  const group = useRef<HTMLSpanElement>(null);
  // The picker stays open while the cursor moves between the field's own parts (typing moves it on by itself).
  const inField = (e: { target: EventTarget | null; preventDefault: () => void }) => group.current?.contains(e.target as Node) && e.preventDefault();
  const next = (which: "h" | "m") => (which === "h" ? minuteBox : apBox).current?.focus();
  const commit = () => {
    const d = draftNow.current;
    if (!d) return;
    const n = parseInt(d.text, 10);
    if (Number.isFinite(n)) d.part === "h" ? n >= 1 && put(to24(Math.min(12, n), pm), m) : put(h, Math.min(59, n));
    setDraft(null);
  };
  const box = (which: "h" | "m") => (
    <input
      ref={which === "h" ? hourBox : minuteBox}
      className={s.timePart}
      aria-label={`${label ? label + " " : ""}${which === "h" ? "hours" : "minutes"}`}
      inputMode="numeric"
      maxLength={2}
      value={draft?.part === which ? draft.text : pad(which === "h" ? h12 : m)}
      onFocus={(e) => {
        setPart(which);
        e.currentTarget.select();
      }}
      // Fix 6.06: a click selects the part too. On Linux (WebKitGTK) the click put the cursor between the digits
      // after onFocus had selected them, and with two digits already there (maxLength 2) typed digits were dropped.
      onMouseUp={(e) => {
        e.preventDefault();
        e.currentTarget.select();
      }}
      onChange={(e) => {
        const text = e.target.value.replace(/\D/g, "").slice(0, 2);
        const n = parseInt(text, 10);
        const done = text.length === 2 || (text.length === 1 && n >= (which === "h" ? 2 : 6));
        if (done) {
          if (which === "h") n >= 1 && put(to24(Math.min(12, n), pm), m);
          else put(h, Math.min(59, n));
          setDraft(null);
          next(which);
        } else setDraft({ part: which, text });
      }}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "ArrowUp" || e.key === "ArrowDown") {
          e.preventDefault();
          setDraft(null);
          step(e.key === "ArrowUp" ? 1 : -1, which);
        } else if (e.key === "Enter") commit();
        else if (e.key === "Escape" && open) {
          e.stopPropagation();
          setOpen(false);
        }
      }}
    />
  );
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverAnchor asChild>
        <span
          ref={group}
          className={mergeClasses(s.field, s.time)}
          role="group"
          aria-label={label}
          onClick={(e) => {
            setOpen(true);
            // Q-7: a click beside the digits (the colon, the edges) still puts the cursor in the hours, ready to type.
            if (!(e.target as HTMLElement).closest("input, button")) hourBox.current?.focus();
          }}
        >
          {box("h")}
          <span className={s.timeColon}>:</span>
          {box("m")}
          <input
            ref={apBox}
            className={mergeClasses(s.timePart, s.timeAp)}
            aria-label={`${label ? label + " " : ""}AM or PM`}
            readOnly
            value={pm ? "PM" : "AM"}
            onFocus={(e) => {
              setPart("ap");
              e.currentTarget.select();
            }}
            onKeyDown={(e) => {
              const k = e.key.toLowerCase();
              if (e.key === "ArrowUp" || e.key === "ArrowDown") {
                e.preventDefault();
                step(1, "ap");
              } else if (k === "a" && pm) put(h - 12, m);
              else if (k === "p" && !pm) put(h + 12, m);
              else if (e.key === "Escape" && open) {
                e.stopPropagation();
                setOpen(false);
              }
            }}
          />
          <Arrows onUp={() => step(1)} onDown={() => step(-1)} />
        </span>
      </PopoverAnchor>
      <PopoverContent
        align="start"
        className={cn("w-auto flex-row gap-0 p-1", FROST)}
        onOpenAutoFocus={(e) => e.preventDefault()}
        onCloseAutoFocus={(e) => e.preventDefault()}
        onFocusOutside={inField}
        onPointerDownOutside={inField}
        collisionPadding={screenPad}
        aria-label={`${label ?? "Time"} picker`}
      >
        <TimeColumn label="Hour" items={Array.from({ length: 12 }, (_, i) => i + 1)} picked={h12} show={pad} onPick={(v) => put(to24(v, pm), m)} />
        <TimeColumn label="Minute" items={Array.from({ length: 60 }, (_, i) => i)} picked={m} show={pad} onPick={(v) => put(h, v)} />
        <TimeColumn label="AM or PM" items={[0, 1]} picked={pm ? 1 : 0} show={(v) => (v ? "PM" : "AM")} onPick={(v) => put(to24(h12, v === 1), m)} />
      </PopoverContent>
    </Popover>
  );
}

/** One column of the time picker: a scrolling list, the picked value scrolled to the middle when it opens. */
function TimeColumn({ label, items, picked, show, onPick }: { label: string; items: number[]; picked: number; show: (v: number) => string; onPick: (v: number) => void }) {
  const s = useStyles();
  const ref = useRef<HTMLDivElement>(null);
  // Q-7 (owner, 2026-12-28): the wheel moves the list 3 values a notch. Inside the Scheduler (a dialog that holds the
  // page's scrolling still) the browser's own wheel scrolling barely moved it, so the list scrolls itself.
  useEffect(() => {
    const list = ref.current;
    if (!list) return;
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      e.stopPropagation();
      const row = 30; // 28 px value + 2 px gap
      const notches = e.deltaMode === 1 ? e.deltaY / 3 : e.deltaY / 100;
      list.scrollTop += Math.sign(notches) * Math.max(1, Math.round(Math.abs(notches))) * row * 3;
    };
    list.addEventListener("wheel", wheel, { passive: false });
    return () => list.removeEventListener("wheel", wheel);
  }, []);
  useEffect(() => {
    const list = ref.current;
    const el = list?.querySelector<HTMLElement>("[aria-selected=true]");
    if (list && el) list.scrollTop = el.offsetTop - (list.clientHeight - el.offsetHeight) / 2;
    // only when the picker opens
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  return (
    <div ref={ref} className={s.timeCol} role="listbox" aria-label={label}>
      {items.map((v) => (
        <div key={v} role="option" aria-selected={v === picked} className={mergeClasses(s.timeItem, v === picked && s.timeItemOn)} onClick={() => onPick(v)} data-cuelume-select="" data-cuelume-emphasis="subtle">
          {show(v)}
        </div>
      ))}
    </div>
  );
}

/** The up / down arrows of a field (one UnfoldMore icon, top half = up, bottom half = down). */
function Arrows({ onUp, onDown }: { onUp: () => void; onDown: () => void }) {
  const s = useStyles();
  return (
    <span className={s.arrows}>
      <I.Unfold />
      <button type="button" tabIndex={-1} aria-label="Up" className={mergeClasses(s.arrowHalf, s.arrowUp)} onMouseDown={(e) => e.preventDefault()} onClick={onUp} />
      <button type="button" tabIndex={-1} aria-label="Down" className={mergeClasses(s.arrowHalf, s.arrowDown)} onMouseDown={(e) => e.preventDefault()} onClick={onDown} />
    </span>
  );
}

/** Color field (Settings Figma "Color field"): swatch + hex, 200 px. The swatch opens Windows' color picker; the hex can be
 * typed (saved when it's a full #RRGGBB). */
export function ColorField({ value, onChange, label, className }: { value: string; onChange: (hex: string) => void; label: string; className?: string }) {
  const s = useStyles();
  const [text, setText] = useState(value.toUpperCase());
  useEffect(() => setText(value.toUpperCase()), [value]);
  const pickRef = useRef<HTMLInputElement>(null);
  const save = (t: string) => {
    const hex = (t.startsWith("#") ? t : "#" + t).toUpperCase();
    if (/^#[0-9A-F]{6}$/.test(hex)) onChange(hex);
    else setText(value.toUpperCase());
  };
  return (
    <span className={mergeClasses(s.field, s.color, className)}>
      <button type="button" aria-label={`Pick ${label.toLowerCase()} color`} className={s.swatch} style={{ backgroundColor: value }} onClick={() => pickRef.current?.click()} />
      <input ref={pickRef} type="color" value={value} onChange={(e) => onChange(e.target.value.toUpperCase())} className={s.hiddenPicker} tabIndex={-1} aria-hidden />
      <input
        className={s.hex}
        aria-label={`${label} color (hex)`}
        value={text}
        maxLength={7}
        onChange={(e) => setText(e.target.value)}
        onBlur={() => save(text)}
        onKeyDown={(e) => e.key === "Enter" && save(text)}
      />
      <span className={s.unfold} onClick={() => pickRef.current?.click()}>
        <I.Unfold />
      </span>
    </span>
  );
}
