// WinDM's small UI icons: the owner's Figma duotone set (ui/icons, v1.6.1) and, for icons not exported yet,
// Hugeicons free "Stroke Rounded" (MIT).
// https://hugeicons.com · https://www.npmjs.com/package/@hugeicons/react · @hugeicons/core-free-icons
// One map so every page uses the same icon for the same thing. The colorful file and section icons
// stay Fluent Color in the sidebar (sidebar.tsx); file icons fall back to Hugeicons (fileicon.tsx, owner 2026-11-28).
import { useEffect, useRef, useState, type ComponentType } from "react";
import { HugeiconsIcon } from "@hugeicons/react";
import * as H from "@hugeicons/core-free-icons";
import { FigmaIcon, FigmaIconName } from "./ui/icons";
// Fluent's window buttons and Copy (as shipped), still taken from Fluent.
import { CopyFilled, DismissRegular, MaximizeRegular, SquareMultipleRegular, SubtractRegular } from "@fluentui/react-icons";
// Motion test build (owner, 2026-11-26): Animate UI's animated Hugeicons, files as the shadcn CLI adds them
// (https://animate-ui.com/docs/icons/hugeicons, src/animate-ui/icons/hugeicons).
import { Activity01 as AActivity01 } from "./animate-ui/icons/hugeicons/activity-01";
import { Add01 as AAdd01 } from "./animate-ui/icons/hugeicons/add-01";
import { AlarmClock as AAlarmClock } from "./animate-ui/icons/hugeicons/alarm-clock";
import { ArrowDown01 as AArrowDown01 } from "./animate-ui/icons/hugeicons/arrow-down-01";
import { ArrowLeft01 as AArrowLeft01 } from "./animate-ui/icons/hugeicons/arrow-left-01";
import { ArrowRight01 as AArrowRight01 } from "./animate-ui/icons/hugeicons/arrow-right-01";
import { ArrowUp01 as AArrowUp01 } from "./animate-ui/icons/hugeicons/arrow-up-01";
import { BetweenVerticalStart as ABetweenVerticalStart } from "./animate-ui/icons/hugeicons/between-vertical-start";
import { CalendarClock as ACalendarClock } from "./animate-ui/icons/hugeicons/calendar-clock";
import { Cancel01 as ACancel01 } from "./animate-ui/icons/hugeicons/cancel-01";
import { CheckmarkCircle02 as ACheckmarkCircle02 } from "./animate-ui/icons/hugeicons/checkmark-circle-02";
import { CircleX as ACircleX } from "./animate-ui/icons/hugeicons/circle-x";
import { Clapperboard as AClapperboard } from "./animate-ui/icons/hugeicons/clapperboard";
import { ClipboardCheck as AClipboardCheck } from "./animate-ui/icons/hugeicons/clipboard-check";
import { ClipboardList as AClipboardList } from "./animate-ui/icons/hugeicons/clipboard-list";
import { Copy01 as ACopy01 } from "./animate-ui/icons/hugeicons/copy-01";
import { Delete02 as ADelete02 } from "./animate-ui/icons/hugeicons/delete-02";
import { Download01 as ADownload01 } from "./animate-ui/icons/hugeicons/download-01";
import { Download04 as ADownload04 } from "./animate-ui/icons/hugeicons/download-04";
import { FilterHorizontal as AFilterHorizontal } from "./animate-ui/icons/hugeicons/filter-horizontal";
import { FolderOpen as AFolderOpen } from "./animate-ui/icons/hugeicons/folder-open";
import { Gauge as AGauge } from "./animate-ui/icons/hugeicons/gauge";
import { Globe02 as AGlobe02 } from "./animate-ui/icons/hugeicons/globe-02";
import { Info as AInfo } from "./animate-ui/icons/hugeicons/info";
import { Layers01 as ALayers01 } from "./animate-ui/icons/hugeicons/layers-01";
import { Link01 as ALink01 } from "./animate-ui/icons/hugeicons/link-01";
import { LinkSquare02 as ALinkSquare02 } from "./animate-ui/icons/hugeicons/link-square-02";
import { List as AList } from "./animate-ui/icons/hugeicons/list";
import { Maximize01 as AMaximize01 } from "./animate-ui/icons/hugeicons/maximize-01";
import { MoreHorizontal as AMoreHorizontal } from "./animate-ui/icons/hugeicons/more-horizontal";
import { Paintbrush as APaintbrush } from "./animate-ui/icons/hugeicons/paintbrush";
import { PanelBottom as APanelBottom } from "./animate-ui/icons/hugeicons/panel-bottom";
import { PanelLeft as APanelLeft } from "./animate-ui/icons/hugeicons/panel-left";
import { Pause as APause } from "./animate-ui/icons/hugeicons/pause";
import { PencilEdit02 as APencilEdit02 } from "./animate-ui/icons/hugeicons/pencil-edit-02";
import { Play as APlay } from "./animate-ui/icons/hugeicons/play";
import { Refresh as ARefresh } from "./animate-ui/icons/hugeicons/refresh";
import { Search01 as ASearch01 } from "./animate-ui/icons/hugeicons/search-01";
import { Settings02 as ASettings02 } from "./animate-ui/icons/hugeicons/settings-02";
import { SlidersHorizontal as ASlidersHorizontal } from "./animate-ui/icons/hugeicons/sliders-horizontal";
import { ShieldCheck as AShieldCheck } from "./animate-ui/icons/hugeicons/shield-check";
import { SquareArrowOutUpRight as ASquareArrowOutUpRight } from "./animate-ui/icons/hugeicons/square-arrow-out-up-right";
import { TriangleAlert as ATriangleAlert } from "./animate-ui/icons/hugeicons/triangle-alert";
import { Upload04 as AUpload04 } from "./animate-ui/icons/hugeicons/upload-04";
import { VolumeHigh as AVolumeHigh } from "./animate-ui/icons/hugeicons/volume-high";
import { VolumeMute01 as AVolumeMute01 } from "./animate-ui/icons/hugeicons/volume-mute-01";

type IconData = Parameters<typeof HugeiconsIcon>[0]["icon"];

/** The one place for the Hugeicons' default size and line width (next-phases.md §A). A different icon set means
 *  editing only this file: the rest of the app uses `I` (and `selectChevron`). */
const ICON_SIZE = 18;
const ICON_STROKE = 1.6;

function make(icon: IconData, defaultSize: number | string = ICON_SIZE, stroke = ICON_STROKE) {
  const Icon = ({ size = defaultSize }: { size?: number | string }) => <HugeiconsIcon icon={icon} size={size} strokeWidth={stroke} color="currentColor" aria-hidden />;
  return Icon;
}

/** A Hugeicon at the size its parent gives it (the theme button sizes its own icons). */
function bare(icon: IconData, stroke: number) {
  const Icon = () => <HugeiconsIcon icon={icon} strokeWidth={stroke} />;
  return Icon;
}

/** A Fluent icon as shipped (sized by the font size around it). */
function fluent(Glyph: ComponentType) {
  const Icon = () => <Glyph />;
  return Icon;
}

/** The drop-down's down arrow: Animate UI's select takes the icon itself, not a drawn one (ui/Field.tsx). */
export const selectChevron = H.ArrowDown01Icon;

/** An icon from the owner's Figma set (windm/src/ui/icons), default size as drawn in Figma. */
function fig(name: FigmaIconName, defaultSize = 16) {
  const Icon = ({ size = defaultSize }: { size?: number }) => <FigmaIcon name={name} size={size} />;
  return Icon;
}

/** Queue start / stop (owner's pick B, 2026-11-28, docs/plans/queue-buttons/B-queue-icons.png): the queue's list icon
 *  with a small filled ▷ or □ (Hugeicons) at its bottom right, so they don't look like Resume / Stop all. */
function queueBadge(badge: typeof H.PlayIcon, defaultSize = 16) {
  const Icon = ({ size = defaultSize }: { size?: number }) => {
    const b = Math.round(size * 0.5);
    return (
      <span aria-hidden style={{ position: "relative", display: "inline-flex", width: size, height: size }}>
        <AnimatedIcon icon={AList} size={size} />
        {/* Inline size: menus size every icon in an item to 16 px with a class. */}
        <span style={{ position: "absolute", right: -1, bottom: -1, display: "flex", lineHeight: 0 }}>
          <HugeiconsIcon icon={badge} size={b} strokeWidth={2.5} fill="currentColor" style={{ width: b, height: b }} />
        </span>
      </span>
    );
  };
  return Icon;
}

/** What makes an icon play: pointing at the button, row, tab or menu item it's in (not only at the icon). */
const TRIGGER = "button, a, label, [role=tab], [role=menuitem], [role=menuitemcheckbox], [role=menuitemradio], [role=option], [role=treeitem], [data-row-id], [data-gif]";

/** Any Animate UI icon: a size and a boolean `animate` (true plays it). */
type AnimIcon = ComponentType<{ size?: number; animate?: boolean }>;

/** "Animated icons" on / off (owner, #110), kept in localStorage like the sound switch so every window follows it. */
const ANIM_KEY = "windm-animated-icons";
const ANIM_EVENT = "windm-animated-icons";
export function iconsAnimate() {
  try {
    return localStorage.getItem(ANIM_KEY) !== "0";
  } catch {
    return true;
  }
}
export function setIconsAnimate(on: boolean) {
  try {
    localStorage.setItem(ANIM_KEY, on ? "1" : "0");
  } catch {
    /* only a convenience */
  }
  window.dispatchEvent(new Event(ANIM_EVENT));
}
function useIconsAnimate() {
  const [on, setOn] = useState(iconsAnimate);
  useEffect(() => {
    const update = () => setOn(iconsAnimate());
    window.addEventListener(ANIM_EVENT, update);
    window.addEventListener("storage", update); // another WinDM window changed it
    return () => {
      window.removeEventListener(ANIM_EVENT, update);
      window.removeEventListener("storage", update);
    };
  }, []);
  return on;
}

function AnimatedIcon({ icon: Icon, size }: { icon: AnimIcon; size: number }) {
  const ref = useRef<HTMLSpanElement>(null);
  const [on, setOn] = useState(false);
  const enabled = useIconsAnimate();
  useEffect(() => {
    if (!enabled) {
      setOn(false);
      return;
    }
    const host = (ref.current?.closest(TRIGGER) ?? ref.current?.parentElement) as HTMLElement | null;
    if (!host) return;
    const enter = () => setOn(true);
    const leave = () => setOn(false);
    host.addEventListener("pointerenter", enter);
    host.addEventListener("pointerleave", leave);
    return () => {
      host.removeEventListener("pointerenter", enter);
      host.removeEventListener("pointerleave", leave);
    };
  }, [enabled]);
  return (
    <span ref={ref} style={{ display: "contents" }} aria-hidden>
      <Icon size={size} animate={on} />
    </span>
  );
}

/** An Animate UI icon (as shipped: Hugeicons stroke rounded at stroke 2). */
function anim(icon: AnimIcon, defaultSize = 16) {
  const Icon = ({ size = defaultSize }: { size?: number }) => <AnimatedIcon icon={icon} size={size} />;
  return Icon;
}

// Figma icons where the owner's set has them (v1.6.1); the rest stay Hugeicons free until they're exported.
export const I = {
  // frame
  Back: anim(AArrowLeft01, 18),
  Forward: anim(AArrowRight01, 18),
  // The update window and Settings › General: your version → the new one (owner, 2026-12-06).
  ArrowRight: make(H.ArrowRight02Icon, 16),
  Sidebar: anim(APanelLeft),
  Search: anim(ASearch01, 14),
  Settings: anim(ASettings02),
  Scheduler: anim(ACalendarClock),
  Speed: anim(AGauge, 14),
  Panel: anim(APanelBottom),
  Columns: anim(ABetweenVerticalStart),
  ChevronDown: anim(AArrowDown01, 10),
  ChevronRight: anim(AArrowRight01, 14),
  ChevronUp: anim(AArrowUp01, 16),
  Alarm: anim(AAlarmClock, 14),
  Close: anim(ACancel01, 18),
  More: anim(AMoreHorizontal),
  // actions
  Add: anim(AAdd01),
  Play: anim(APlay),
  Pause: anim(APause),
  Stop: fig("stop"),
  Delete: anim(ADelete02),
  Queue: anim(AList),
  QueueStart: queueBadge(H.PlayIcon),
  QueueStop: queueBadge(H.StopIcon),
  Link: anim(ALink01, 14),
  Download: anim(ADownload01, 14),
  Upload: anim(AUpload04, 18),
  Folder: anim(AFolderOpen),
  Copy: anim(ACopy01),
  Filter: anim(AFilterHorizontal),
  Refresh: anim(ARefresh, 18),
  Open: anim(ALinkSquare02, 18),
  Rename: anim(APencilEdit02, 18),
  Window: anim(ASquareArrowOutUpRight),
  Maximize: anim(AMaximize01, 12),
  // lists
  All: anim(ALayers01),
  Downloading: anim(ADownload04),
  Done: anim(ACheckmarkCircle02),
  Failed: anim(ACircleX),
  QueueList: anim(AClipboardList),
  Magnet: fig("magnet"),
  Seeding: anim(AUpload04, 18),
  Stopped: anim(APause, 18),
  Active: anim(AActivity01, 18),
  Errored: anim(ATriangleAlert, 18),
  TorrentFile: fig("torrentFile"),
  // site grabber
  Globe: anim(AGlobe02, 18),
  Site: anim(AGlobe02, 18),
  Gif: make(H.GifIcon),
  Menu: make(H.Menu01Icon), // the ☰ button of the Settings / Scheduler page list in a narrow window (FEEDBACK #107)
  Image: make(H.Image01Icon),
  Pdf: make(H.Pdf01Icon),
  Html: make(H.Html5Icon),
  Code: make(H.CodeIcon),
  Keyboard: make(H.KeyboardIcon), // Settings › Keyboard shortcuts (owner, 2026-11-28 late)
  // settings sections
  TaskDone: anim(AClipboardCheck, 18),
  Video: anim(AClapperboard, 18),
  Browser: make(H.BrowserIcon),
  Paint: anim(APaintbrush, 18),
  Shield: anim(AShieldCheck, 18),
  Info: anim(AInfo, 18),
  // Settings pages (final design, 2026-11-29): the Hugeicons the design names; Animate UI's moving one where it has it.
  PageGeneral: anim(ASettings02),
  PageAppearance: make(H.PaintBrush01Icon, 16),
  PageNotifications: make(H.Notification02Icon, 16),
  PageKeyboard: make(H.KeyboardIcon, 16),
  PageDownloads: anim(ADownload01),
  PageSpeed: make(H.DashboardSpeed02Icon, 16),
  PageTorrents: make(H.Magnet01Icon, 16),
  PageVideo: make(H.Video01Icon, 16),
  PageBrowser: make(H.BrowserIcon, 16),
  PageAdvanced: anim(ASlidersHorizontal),
  PageAbout: make(H.InformationCircleIcon, 16),
  Check: make(H.Tick02Icon, 14),
  // Appearance's preview icons (Motion, Top bar), final design round 2.
  Sparkles: make(H.SparklesIcon, 16),
  Moon: make(H.Moon02Icon, 16),
  // Sound on / off (Cuelume), next to the sidebar button
  Sound: anim(AVolumeHigh),
  Muted: anim(AVolumeMute01),
  // Window buttons (title bar, App.tsx) and Copy all (Error log): Fluent as shipped.
  WinMinimize: fluent(SubtractRegular),
  WinMaximize: fluent(MaximizeRegular),
  WinRestore: fluent(SquareMultipleRegular),
  WinClose: fluent(DismissRegular),
  CopyAll: fluent(CopyFilled),
  // Error log cards: open / solved / info.
  ErrorOpen: make(H.AlertCircleIcon, 20, 1.8),
  ErrorSolved: make(H.CheckmarkCircle02Icon, 20, 1.8),
  ErrorInfo: make(H.InformationCircleIcon, 20, 1.8),
  // File types when Windows has no icon for the file (fileicon.tsx): as big as the text around them.
  KindVideo: make(H.Video01Icon, "1em"),
  KindMusic: make(H.MusicNote01Icon, "1em"),
  KindDocument: make(H.File02Icon, "1em"),
  KindArchive: make(H.FileZipIcon, "1em"),
  KindProgram: make(H.SoftwareIcon, "1em"),
  KindImage: make(H.Image01Icon, "1em"),
  KindSocial: make(H.UserGroupIcon, "1em"),
  KindTorrent: make(H.Magnet01Icon, "1em"),
  KindOther: make(H.File01Icon, "1em"),
  // Number box arrows (ui/Field.tsx).
  Unfold: make(H.UnfoldMoreIcon, 16),
  // Theme button: sun / moon / computer (ui/ThemeButton.tsx).
  ThemeLight: bare(H.Sun03Icon, 2),
  ThemeDark: bare(H.Moon02Icon, 2),
  ThemeSystem: bare(H.ComputerIcon, 2),
};
