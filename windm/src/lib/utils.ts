// shadcn's class helper (https://ui.shadcn.com/docs/installation/manual), used by Animate UI's components.
import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}
