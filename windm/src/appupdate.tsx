// The update window (owner, 2026-12-06): "when there is an update user should see a dialog box to update to the new
// version", at every start until WinDM is updated and once while it runs when a new version is found; "Update now"
// downloads, installs and restarts WinDM; "small bullet points what got updated and fixed" (latest.json's notes).
// Later closes it until the next start. Settings › About & privacy › Tell me about updates (off = no window).
// Look (owner, 2026-12-06, Figma Design System › Patterns, "Update window + Settings › General · Frosted"): logo and
// "Update available", the version arrow (yours → the new one), What's new in a box, Later / Update now.
import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { listen } from "@tauri-apps/api/event";
import { Image, makeStyles, mergeClasses, tokens } from "@fluentui/react-components";
import { api, updateText, type AppUpdateState, type UpdatePrompt, type VersionNotes } from "./api";
import { Dialog } from "./ui/Dialog";
import { Button } from "./ui/Button";
import { c } from "./theme";
import { I } from "./icons";

const useStyles = makeStyles({
  list: { margin: 0, paddingLeft: "18px", display: "flex", flexDirection: "column", gap: "4px" },
  title: { display: "flex", alignItems: "center", gap: "10px", fontSize: "20px", lineHeight: "28px" },
  // Your version → the new one (Figma "Version step"). The new one is filled with the accent, like Update now.
  step: { display: "flex", alignItems: "center", gap: "8px", color: c.text2 },
  // Both pills alike (owner, 2026-12-06: "match and align the font weight and alignment"): same height, weight and line.
  pill: { display: "inline-flex", alignItems: "center", gap: "6px", height: "24px", padding: "0 10px", boxSizing: "border-box", borderRadius: "999px", fontSize: "13px", lineHeight: "24px", fontWeight: tokens.fontWeightSemibold, fontVariantNumeric: "tabular-nums", borderTopWidth: "1px", borderRightWidth: "1px", borderBottomWidth: "1px", borderLeftWidth: "1px", borderTopStyle: "solid", borderRightStyle: "solid", borderBottomStyle: "solid", borderLeftStyle: "solid" },
  pillOld: { color: c.text2, backgroundColor: c.card, borderTopColor: tokens.colorNeutralStroke1, borderRightColor: tokens.colorNeutralStroke1, borderBottomColor: tokens.colorNeutralStroke1, borderLeftColor: tokens.colorNeutralStroke1 },
  pillNew: { color: tokens.colorNeutralForegroundOnBrand, backgroundColor: tokens.colorBrandBackground, borderTopColor: tokens.colorBrandBackground, borderRightColor: tokens.colorBrandBackground, borderBottomColor: tokens.colorBrandBackground, borderLeftColor: tokens.colorBrandBackground },
  pillTag: { fontSize: "13px", lineHeight: "24px", fontWeight: tokens.fontWeightSemibold },
  arrow: { display: "flex", alignItems: "center", color: c.text2 },
  box: { display: "flex", flexDirection: "column", gap: "6px", padding: "12px 16px 14px", borderRadius: "8px", backgroundColor: c.card, border: `1px solid ${c.strokeCard}` },
  heading: { fontWeight: tokens.fontWeightSemibold, fontSize: tokens.fontSizeBase300 },
  state: { color: c.text3, fontSize: tokens.fontSizeBase200 },
  // Settings › General: the WinDM card (owner, 2026-12-06: Help row removed, "make the setting a little better").
  appRow: { display: "flex", alignItems: "center", gap: "14px", flexWrap: "wrap" },
  appText: { flex: "1 1 200px", minWidth: 0, display: "flex", flexDirection: "column" },
  appTitle: { fontSize: tokens.fontSizeBase300, lineHeight: "20px" },
  appDesc: { display: "flex", alignItems: "center", gap: "6px", fontSize: tokens.fontSizeBase200, lineHeight: "16px", color: c.text2 },
  tick: { color: tokens.colorPaletteGreenForeground1, display: "flex" },
  // The soft accent strip under the row, lined up with the row's words (16 + 32 logo + 14).
  strip: {
    margin: "0 -16px",
    padding: "12px 16px 14px 62px",
    display: "flex",
    flexDirection: "column",
    gap: "10px",
    borderRadius: "0 0 7px 7px",
    backgroundColor: `color-mix(in srgb, ${tokens.colorBrandBackground} 8%, transparent)`,
    borderTop: `1px solid color-mix(in srgb, ${tokens.colorBrandBackground} 28%, transparent)`,
  },
  stripTop: { display: "flex", alignItems: "center", gap: "12px", flexWrap: "wrap" },
  stripText: { flex: "1 1 200px", minWidth: 0, display: "flex", flexDirection: "column", gap: "6px" },
  stripList: { color: c.text2, fontSize: tokens.fontSizeBase300 },
  // Several versions at once (owner, 2026-12-06, pick A: every version listed, newest first).
  count: { color: c.text3, fontSize: tokens.fontSizeBase200 },
  // Many missed versions: the box scrolls instead of making the window taller than the screen.
  boxScroll: { maxHeight: "300px", overflowY: "auto" },
  groups: { display: "flex", flexDirection: "column", gap: "10px" },
  group: { display: "flex", flexDirection: "column", gap: "4px", "& + &": { borderTop: `1px solid ${c.divider}`, paddingTop: "10px" } },
  groupHead: { display: "flex", alignItems: "center", gap: "8px", fontWeight: tokens.fontWeightSemibold, fontSize: tokens.fontSizeBase300, fontVariantNumeric: "tabular-nums" },
  newest: { color: tokens.colorBrandForeground1, fontSize: "11px", lineHeight: "14px", fontWeight: tokens.fontWeightSemibold },
  groupList: { color: c.text2 },
});

/** What's new, as small bullet points (the update window and Settings › General). */
export function UpdateNotes({ notes, className }: { notes: string[]; className?: string }) {
  const s = useStyles();
  return (
    <ul className={mergeClasses(s.list, className)}>
      {notes.map((n, i) => (
        <li key={i}>{n}</li>
      ))}
    </ul>
  );
}

/** What's new: one version's points, or every version you missed, newest first, each under its number. */
function WhatsNew({ versions, className }: { versions: VersionNotes[]; className?: string }) {
  const s = useStyles();
  if (versions.length <= 1) return versions[0]?.notes.length ? <UpdateNotes notes={versions[0].notes} className={className} /> : null;
  return (
    <div className={s.groups}>
      {versions.map((v, i) => (
        <div key={v.version} className={s.group}>
          <span className={s.groupHead}>
            {v.version}
            {i === 0 && <span className={s.newest}>Newest</span>}
          </span>
          {v.notes.length > 0 && <UpdateNotes notes={v.notes} className={mergeClasses(s.groupList, className)} />}
        </div>
      ))}
    </div>
  );
}

const hasNotes = (versions: VersionNotes[]) => versions.length > 1 || (versions[0]?.notes.length ?? 0) > 0;

/** Your version → the new one; "3 updates in one" when versions in between were missed. */
function VersionStep({ from, to, count = 1 }: { from: string; to: string; count?: number }) {
  const s = useStyles();
  return (
    <span className={s.step}>
      {from && (
        <>
          <span className={mergeClasses(s.pill, s.pillOld)}>{from}</span>
          <span className={s.arrow}>
            <I.ArrowRight />
          </span>
        </>
      )}
      <span className={mergeClasses(s.pill, s.pillNew)}>
        {to} <span className={s.pillTag}>New</span>
      </span>
      {count > 1 && <span className={s.count}>{count} updates in one</span>}
    </span>
  );
}

/** Shown by the main window. */
export function UpdateWindow() {
  const s = useStyles();
  const [prompt, setPrompt] = useState<UpdatePrompt | null>(null);
  const [upd, setUpd] = useState<AppUpdateState | null>(null);
  const [current, setCurrent] = useState("");
  // Set once the download has started: back to "available" after that = the download failed (reason in the Error log).
  const [started, setStarted] = useState(false);
  useEffect(() => {
    getVersion().then(setCurrent, () => {});
    // Found before this page listened (the start check), or later (the daily check).
    api.appUpdatePrompt().then((p) => p && setPrompt(p), () => {});
    const offPrompt = listen<UpdatePrompt>("app-update-prompt", (e) => setPrompt(e.payload));
    const offState = listen<AppUpdateState>("app-update", (e) => setUpd(e.payload));
    return () => {
      offPrompt.then((f) => f());
      offState.then((f) => f());
    };
  }, []);
  useEffect(() => {
    if (upd?.state === "downloading") setStarted(true);
  }, [upd?.state]);
  if (!prompt) return null;
  const busy = upd?.state === "downloading" || upd?.state === "ready";
  const failed = started && upd?.state === "available";
  return (
    <Dialog
      open
      width={460}
      // Closable while it waits for your downloads (it installs by itself then), not while downloading / installing.
      onClose={() => !busy && setPrompt(null)}
      title={
        <span className={s.title}>
          <Image src="/logo.png" width={20} height={20} alt="" />
          Update available
        </span>
      }
      footer={
        <>
          <Button disabled={busy} onClick={() => setPrompt(null)}>
            {upd?.state === "waiting" ? "Close" : "Later"}
          </Button>
          <Button
            look="primary"
            disabled={busy || upd?.state === "waiting"}
            onClick={() => {
              setStarted(false);
              void api.appUpdateDownload();
            }}
          >
            Update now
          </Button>
        </>
      }
    >
      <VersionStep from={current} to={prompt.version} count={prompt.versions.length} />
      {hasNotes(prompt.versions) && (
        <div className={mergeClasses(s.box, s.boxScroll)}>
          <span className={s.heading}>{prompt.versions.length > 1 && current ? `What's new since ${current}` : "What's new"}</span>
          <WhatsNew versions={prompt.versions} />
        </div>
      )}
      <span className={s.state}>Your downloads and settings stay.</span>
      {(busy || upd?.state === "waiting") && <span className={s.state}>{updateText(upd)}</span>}
      {failed && <span className={s.state}>Couldn't download the update. Check your connection and try again.</span>}
    </Dialog>
  );
}

/** Settings › General: the WinDM card. The row (logo, version, Check for updates) and, when a new version is out, a
 * soft accent strip in the same card: the version arrow, What's new and Update now (owner, 2026-12-06). */
export function UpdateCard({ upd, version }: { upd: AppUpdateState | null; version: string }) {
  const s = useStyles();
  const checking = upd?.state === "checking" || upd?.state === "downloading" || upd?.state === "waiting";
  const found = upd?.state === "available" || upd?.state === "downloading" || upd?.state === "ready" || upd?.state === "waiting" ? upd : null;
  const desc =
    upd?.state === "latest" ? (
      <>
        <span className={s.tick}>
          <I.Check size={14} />
        </span>
        You have the newest version
      </>
    ) : upd?.state === "checking" || upd?.state === "failed" ? (
      updateText(upd)
    ) : (
      "Checks for a new version once a day"
    );
  return (
    <>
      <div className={mergeClasses("windm-row", s.appRow)} data-setting="version">
        <Image src="/logo.png" width={32} height={32} alt="" />
        <div className={s.appText}>
          <span className={s.appTitle}>{version ? `WinDM ${version}` : "WinDM"}</span>
          <span className={s.appDesc}>{desc}</span>
        </div>
        <Button disabled={checking} onClick={() => api.appUpdateCheck()}>
          Check for updates
        </Button>
      </div>
      {found && (
        <div className={s.strip}>
          <div className={s.stripTop}>
            <div className={s.stripText}>
              <span className={s.heading}>A new version is ready</span>
              <VersionStep from={version} to={found.version} count={found.state === "available" ? found.versions.length : 1} />
            </div>
            <Button look="primary" disabled={found.state !== "available"} onClick={() => void api.appUpdateDownload()}>
              Update now
            </Button>
          </div>
          {found.state === "available" ? <WhatsNew versions={found.versions} className={s.stripList} /> : <span className={s.stripList}>{updateText(found)}</span>}
          <span className={s.state}>Your downloads and settings stay.</span>
        </div>
      )}
    </>
  );
}
