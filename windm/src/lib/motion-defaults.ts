// WinDM's changes to Animate UI's motion defaults (owner, 2026-12-01: "update the 1, 2 and 3 and you can go ahead and
// change Animate UI defaults"; Emil Kowalski's rules, playbook/my-design-taste/motion.md).
// Animate UI (@animate-ui/react, dist/utils/motion) keeps its timing in shared token objects that its parts read:
// start sizes when a part first loads (internal/anchored.js), timings when it opens (internal/modal-motion.js). So this
// file changes those objects in place and must be the first import in main.tsx, before any Animate UI part loads.
// node_modules stays untouched.
import { ease, scale, spring, transition } from "@animate-ui/react/utils/motion";

type Writable<T> = { -readonly [K in keyof T]: T[K] };

// 1. Start sizes: tooltips 0.7, pop-ups and dialogs 0.8, menus 0.9 → all 0.95 (Emil: never start from much smaller
//    than 0.9; 0.95 + fade reads as "appearing", not "growing"). Pop-ups still grow from their trigger
//    (transform-origin from Radix), dialogs from the centre.
Object.assign(scale as Writable<typeof scale>, { tooltip: 0.95, popover: 0.95, menu: 0.95, dialog: 0.95 });

// 2. Under 300 ms (Emil: UI motion under 300 ms; tooltips 125–200 ms). A tween, not a spring, so it ends on time
//    (Motion's springs here settle in 400–750 ms).
//    Dialogs: the spring (stiffness 150, damping 25, ~750 ms) becomes 250 ms with Emil's strong ease-out; the dialog's
//    fade 400 → 200 ms; the backdrop fade 400 → 200 ms. Closing (transition.dismiss, 200 ms) stays.
const dialog = spring.dialog as Record<string, unknown>;
for (const key of Object.keys(dialog)) delete dialog[key];
Object.assign(dialog, { type: "tween", duration: 0.25, ease: ease.out });
Object.assign(transition.dialogFade as Writable<typeof transition.dialogFade>, { duration: 0.2 });
Object.assign(transition.overlay as Writable<typeof transition.overlay>, { duration: 0.2 });
//    Tooltips: Animate UI's tooltip (340 ms) → 150 ms. Its Radix tooltip reuses the pop-up spring, so
//    components/animate-ui/ui/tooltip.tsx passes TOOLTIP_IN instead (pop-ups keep their spring).
//    (transition.tooltipIn is the other Animate UI tooltip's open and move timing; WinDM doesn't use that one.)
Object.assign(transition.tooltipIn as Writable<typeof transition.tooltipIn>, { duration: 0.15, ease: ease.out });
export const TOOLTIP_IN = { duration: 0.15, ease: ease.out };
