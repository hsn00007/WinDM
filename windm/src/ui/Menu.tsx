// Menus: Animate UI's dropdown menu (and its context menu for right-click lists), owner v1.9.2 phase 3 (FEEDBACK #92:
// "copy this exact component … structure-wise keep it the same": their look and motion, WinDM's left icon without the
// accent, the text and the hint on the right). Components copied from animate-ui.com into
// src/components/animate-ui/ui/dropdown-menu.tsx and context-menu.tsx (https://animate-ui.com/docs/primitives/radix-ui/
// dropdown-menu, …/context-menu). This file keeps the names and props WinDM's pages already use (they were Fluent's):
// Menu, MenuTrigger, MenuSurface, MenuList, MenuItem (icon, secondaryContent), MenuItemCheckbox / MenuItemRadio
// (checkedValues), MenuGroupHeader, MenuDivider; a Menu inside an open menu is a submenu.
import { createContext, isValidElement, useCallback, useContext, useEffect, useState, type CSSProperties, type ReactElement, type ReactNode } from "react";
import * as DM from "@/components/animate-ui/ui/dropdown-menu";
import * as CM from "@/components/animate-ui/ui/context-menu";
import { cn } from "@/lib/utils";
import { FROST } from "./frost";
import { useScreenPadding } from "./screen";

type Kind = "dropdown" | "context";
type Checked = Record<string, string[]>;
type CheckChange = (e: null, data: { name: string; checkedItems: string[] }) => void;
interface Ctx {
  kind: Kind;
  /** Inside an open menu's content: a nested Menu becomes a submenu. */
  inContent: boolean;
  /** A submenu being built: its trigger is drawn as a sub trigger. */
  sub: boolean;
  checked?: Checked;
  onChecked?: CheckChange;
}
const MenuCtx = createContext<Ctx>({ kind: "dropdown", inContent: false, sub: false });

/** Every list keeps WinDM's minimum width and Animate UI's look; the width follows the content, not the button. */
// No scroll bar on menus (owner, 2026-11-28, and FEEDBACK #158): Animate UI's hover highlight slides out toward a
// submenu for ~300 ms, the list overflowed for that moment and a scroll bar flashed. A long list still scrolls with
// the wheel in a very small window.
const CONTENT = `w-auto min-w-56 ${FROST} [scrollbar-width:none] [&::-webkit-scrollbar]:hidden`;

export function Menu({
  children,
  open,
  onOpenChange,
  checkedValues,
  onCheckedValueChange,
  openOnContext,
}: {
  children: ReactNode;
  open?: boolean;
  onOpenChange?: (e: null, data: { open: boolean }) => void;
  checkedValues?: Checked;
  onCheckedValueChange?: CheckChange;
  /** Right-click on the trigger opens it (Animate UI's context menu). */
  openOnContext?: boolean;
  positioning?: unknown;
}) {
  const parent = useContext(MenuCtx);
  const change = onOpenChange ? (o: boolean) => onOpenChange(null, { open: o }) : undefined;
  const checks = { checked: checkedValues ?? parent.checked, onChecked: onCheckedValueChange ?? parent.onChecked };
  if (parent.inContent) {
    const Sub = parent.kind === "context" ? CM.ContextMenuSub : DM.DropdownMenuSub;
    return (
      <Sub open={open} onOpenChange={change}>
        <MenuCtx.Provider value={{ ...parent, ...checks, sub: true, inContent: false }}>{children}</MenuCtx.Provider>
      </Sub>
    );
  }
  if (openOnContext)
    return (
      <CM.ContextMenu onOpenChange={change}>
        <MenuCtx.Provider value={{ kind: "context", inContent: false, sub: false, ...checks }}>{children}</MenuCtx.Provider>
      </CM.ContextMenu>
    );
  return (
    <DM.DropdownMenu open={open} onOpenChange={change} modal={false}>
      <MenuCtx.Provider value={{ kind: "dropdown", inContent: false, sub: false, ...checks }}>{children}</MenuCtx.Provider>
    </DM.DropdownMenu>
  );
}

export function MenuTrigger({ children }: { children: ReactElement; disableButtonEnhancement?: boolean }) {
  const ctx = useContext(MenuCtx);
  if (ctx.sub) {
    // Fluent's submenu trigger is a MenuItem: draw its icon and text as Animate UI's sub trigger.
    const p = (isValidElement(children) ? children.props : {}) as { icon?: ReactNode; children?: ReactNode };
    const SubTrigger = ctx.kind === "context" ? CM.ContextMenuSubTrigger : DM.DropdownMenuSubTrigger;
    return (
      <SubTrigger className="gap-2 px-2 py-1.5" data-cuelume-select="" data-cuelume-emphasis="subtle">
        {p.icon && <ItemIcon>{p.icon}</ItemIcon>}
        <span className="flex-1">{p.children}</span>
      </SubTrigger>
    );
  }
  const Trigger = ctx.kind === "context" ? CM.ContextMenuTrigger : DM.DropdownMenuTrigger;
  return <Trigger asChild>{children}</Trigger>;
}

export function MenuSurface({ children, className, style }: { children: ReactNode; className?: string; style?: CSSProperties }) {
  const ctx = useContext(MenuCtx);
  const Content =
    ctx.kind === "context" ? (ctx.sub ? CM.ContextMenuSubContent : CM.ContextMenuContent) : ctx.sub ? DM.DropdownMenuSubContent : DM.DropdownMenuContent;
  const pad = useScreenPadding();
  const content = (
    <Content className={cn(CONTENT, className)} style={style} collisionPadding={pad}>
      <MenuCtx.Provider value={{ ...ctx, inContent: true, sub: false }}>{children}</MenuCtx.Provider>
    </Content>
  );
  // A submenu is drawn in its own portal: inside the parent list it was cut off by the list's frost (a backdrop blur
  // on an element keeps fixed children inside it) and "Add to queue" opened hidden (owner, v1.9.5 test #2).
  if (!ctx.sub) return content;
  const Portal = ctx.kind === "context" ? CM.ContextMenuPortal : DM.DropdownMenuPortal;
  return <Portal>{content}</Portal>;
}
/** Fluent's name for the same surface. */
export const MenuPopover = MenuSurface;

export function MenuList({ children }: { children: ReactNode; className?: string }) {
  return <>{children}</>;
}

/** The item's icon: WinDM's icon, in the item's text color (no accent, FEEDBACK #88). */
function ItemIcon({ children }: { children: ReactNode }) {
  return <span className="flex size-4 shrink-0 items-center justify-center text-current [&_svg]:size-4">{children}</span>;
}

export function MenuItem({
  icon,
  secondaryContent,
  onClick,
  disabled,
  children,
  className,
}: {
  icon?: ReactNode;
  secondaryContent?: ReactNode;
  onClick?: () => void;
  disabled?: boolean;
  children?: ReactNode;
  className?: string;
}) {
  const ctx = useContext(MenuCtx);
  const Item = ctx.kind === "context" ? CM.ContextMenuItem : DM.DropdownMenuItem;
  const Shortcut = ctx.kind === "context" ? CM.ContextMenuShortcut : DM.DropdownMenuShortcut;
  return (
    <Item className={cn("gap-2 px-2 py-1.5", className)} disabled={disabled} onSelect={() => onClick?.()} data-cuelume-select="" data-cuelume-emphasis="subtle">
      {icon && <ItemIcon>{icon}</ItemIcon>}
      <span className="flex-1">{children}</span>
      {secondaryContent && <Shortcut className="pl-6 tracking-normal text-muted-foreground!">{secondaryContent}</Shortcut>}
    </Item>
  );
}

/** A tick item (Fluent MenuItemCheckbox): ticked when `checkedValues[name]` has `value`; the menu stays open. */
export function MenuItemCheckbox({ name, value, disabled, children }: { name: string; value: string; disabled?: boolean; children?: ReactNode }) {
  const ctx = useContext(MenuCtx);
  const list = ctx.checked?.[name] ?? [];
  const Item = ctx.kind === "context" ? CM.ContextMenuCheckboxItem : DM.DropdownMenuCheckboxItem;
  return (
    <Item
      className="px-2 py-1.5"
      checked={list.includes(value)}
      disabled={disabled}
      onSelect={(e) => e.preventDefault()}
      onCheckedChange={(on) => ctx.onChecked?.(null, { name, checkedItems: on ? [...list, value] : list.filter((v) => v !== value) })}
      data-cuelume-toggle=""
    >
      {children}
    </Item>
  );
}

/** One choice of several (Fluent MenuItemRadio): picked when `checkedValues[name]` is `[value]`. */
export function MenuItemRadio({ name, value, disabled, children }: { name: string; value: string; disabled?: boolean; children?: ReactNode }) {
  const ctx = useContext(MenuCtx);
  const Item = ctx.kind === "context" ? CM.ContextMenuCheckboxItem : DM.DropdownMenuCheckboxItem;
  return (
    <Item
      className="px-2 py-1.5"
      checked={(ctx.checked?.[name] ?? [])[0] === value}
      disabled={disabled}
      onCheckedChange={() => ctx.onChecked?.(null, { name, checkedItems: [value] })}
      data-cuelume-select=""
      data-cuelume-emphasis="subtle"
    >
      {children}
    </Item>
  );
}

export function MenuGroupHeader({ children, className }: { children?: ReactNode; className?: string }) {
  const ctx = useContext(MenuCtx);
  const Label = ctx.kind === "context" ? CM.ContextMenuLabel : DM.DropdownMenuLabel;
  return <Label className={cn("px-2 text-xs text-muted-foreground", className)}>{children}</Label>;
}

export function MenuDivider() {
  const ctx = useContext(MenuCtx);
  return ctx.kind === "context" ? <CM.ContextMenuSeparator /> : <DM.DropdownMenuSeparator />;
}

/** A menu at a point (right-click on a row): Animate UI's dropdown menu opened under an empty spot at x, y. */
export function MenuAt({ x, y, onClose, children, className }: { x: number; y: number; onClose: () => void; children: ReactNode; className?: string }) {
  // A long menu (row menu with "Download window") fit neither above nor below the pointer and got a scroll bar
  // (FEEDBACK #158). Like Windows, move it up until the whole list fits instead, when the window is tall enough.
  const [top, setTop] = useState(y);
  useEffect(() => setTop(y), [y]);
  const pad = useScreenPadding();
  // Only while it opens, once, and only by the pixels it's short: opening and closing a submenu later moved the whole
  // menu to the bottom of the window (owner, v1.9.8 test).
  const fit = useCallback((el: HTMLDivElement | null) => {
    if (!el) return;
    const opened = performance.now();
    const ro = new ResizeObserver(() => {
      if (performance.now() - opened > 400) return ro.disconnect();
      const over = el.scrollHeight - el.clientHeight;
      if (over <= 1 || el.scrollHeight + 16 > window.innerHeight) return;
      ro.disconnect();
      // Below the pointer: move up by what's missing; above it (flipped): move down.
      const below = el.getBoundingClientRect().top >= y;
      setTop((t) => Math.max(8, below ? t - over - 4 : t + over + 4));
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [y]);
  return (
    <DM.DropdownMenu open onOpenChange={(o) => !o && onClose()} modal={false}>
      <DM.DropdownMenuTrigger asChild>
        <span aria-hidden style={{ position: "fixed", left: x, top, width: 0, height: 0 }} />
      </DM.DropdownMenuTrigger>
      <DM.DropdownMenuContent ref={fit} updatePositionStrategy="always" collisionPadding={pad} className={cn(CONTENT, "min-w-60", className)} sideOffset={2}>
        <MenuCtx.Provider value={{ kind: "dropdown", inContent: true, sub: false }}>{children}</MenuCtx.Provider>
      </DM.DropdownMenuContent>
    </DM.DropdownMenu>
  );
}
