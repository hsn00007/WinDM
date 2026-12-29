// Pop-overs: Animate UI's popover (owner, v1.9.2 phase 3, FEEDBACK #92; copied from
// https://animate-ui.com/docs/primitives/radix-ui/popover into src/components/animate-ui/ui/popover.tsx). The surface
// carries Fluent's theme class, so Fluent controls inside (the SVG editor's color picker) keep their colors.
import { useThemeClassName } from "@fluentui/react-components";
import type { ReactElement, ReactNode } from "react";
import { Popover, PopoverContent, PopoverTrigger as AnimatePopoverTrigger } from "@/components/animate-ui/ui/popover";
import { cn } from "@/lib/utils";
import { useScreenPadding } from "./screen";

export { Popover };

export function PopoverTrigger({ children }: { children: ReactElement }) {
  return <AnimatePopoverTrigger asChild>{children}</AnimatePopoverTrigger>;
}

export function PopoverSurface({ children, className }: { children: ReactNode; className?: string }) {
  const theme = useThemeClassName();
  const pad = useScreenPadding();
  return <PopoverContent className={cn(theme, "w-auto", className)} collisionPadding={pad}>{children}</PopoverContent>;
}
