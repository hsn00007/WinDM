// Error log page (owner, V2_UI_CHANGES §4; Figma "§4 Error log · Open" / "· Solved"):
// (design reference)
// Every error WinDM shows is kept here (errors.rs) so the owner can copy them all at once after testing.
// v1.9.9 test #8 (owner): the entries are cards like the toast cards (Figma 82-26103) instead of table rows.
import { notify } from "./ui/Toast";
import { useEffect, useRef, useState } from "react";
import { makeStyles, mergeClasses, tokens } from "@fluentui/react-components";
import { writeText } from "./clipboard";
import { listen } from "@tauri-apps/api/event";
import { api, ErrorEntry } from "./api";
import { I } from "./icons";
import { c } from "./theme";
import { Button } from "./ui/Button";
import { CardToolbar, Grow } from "./ui/Card";
import { Dialog } from "./ui/Dialog";
import { Switcher } from "./ui/Switcher";
import { StatusLabel } from "./ui/Table";

/** The log, kept current by the backend's `error-logged` event. */
export function useErrorLog(onLogged?: (e: ErrorEntry, toast: boolean, title?: string) => void) {
  const [list, setList] = useState<ErrorEntry[]>([]);
  useEffect(() => {
    api.errorLog().then(setList).catch(() => {});
    const un = listen<{ entry: ErrorEntry; toast: boolean; title?: string | null }>("error-logged", (ev) => {
      setList((l) => [ev.payload.entry, ...l.filter((x) => x.id !== ev.payload.entry.id)]);
      onLogged?.(ev.payload.entry, ev.payload.toast, ev.payload.title ?? undefined);
    });
    return () => void un.then((f) => f());
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  return [list, setList] as const;
}

export const when = (at: number) => {
  const d = new Date(at);
  const today = new Date();
  const yesterday = new Date(today.getTime() - 86400000);
  const time = d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit", hour12: true });
  if (d.toDateString() === today.toDateString()) return `Today, ${time}`;
  if (d.toDateString() === yesterday.toDateString()) return `Yesterday, ${time}`;
  return `${d.toLocaleDateString(undefined, { month: "short", day: "numeric" })}, ${time}`;
};

/** One line of plain text per error (Copy / Copy all): a message's technical lines (#162) join its first one (7.14:
 *  Copy of one entry gave two lines; errors.rs `line` does the same for Export). */
export const errorText = (e: ErrorEntry) =>
  [new Date(e.at).toLocaleString(undefined, { hour12: true }), `WinDM ${e.version}`, e.area, e.place, e.message.split("\n").map((l) => l.trim()).filter(Boolean).join(" · "), e.solvedIn ? `solved in ${e.solvedIn}` : "", e.seenAgain ? `seen again (was solved in ${e.seenAgain})` : ""]
    .filter(Boolean)
    .join(" · ");

const useStyles = makeStyles({
  page: { flex: 1, minHeight: 0, display: "flex", flexDirection: "column" },
  toolbar: { margin: "0 -12px", padding: "2px 12px 10px", gap: "8px" }, // space between Clear, Export, Copy all (owner)
  msg: { display: "flex", alignItems: "center", gap: "8px", minWidth: 0, padding: "11px 0" }, // more room per line (owner, v1.9.8 test)
  // The whole message; the row grows to fit it (owner, FEEDBACK #40).
  msgText: { whiteSpace: "normal", overflowWrap: "anywhere", lineHeight: "18px", minWidth: 0 },
  ell: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", minWidth: 0 },
  // empty state: icon, one line title, one grey line, centered (no table header when there's nothing to show)
  emptyBox: { display: "flex", flexDirection: "column", alignItems: "center", gap: "8px", padding: "72px 24px", textAlign: "center" },
  emptyIcon: { display: "flex", color: c.text3, marginBottom: "4px" },
  emptyTitle: { fontSize: "14px", lineHeight: "20px", fontWeight: tokens.fontWeightSemibold, color: c.text },
  emptyText: { fontSize: "13px", lineHeight: "18px", color: c.text2, maxWidth: "360px" },
  // Entries as cards (owner, v1.9.9 test #8: "like the toast cards", Figma 82-26103 "Toast · frosted"): icon 20,
  // title 14 semibold, text 12 secondary, buttons after 8 px, a close (here: delete) button at the top right;
  // padding 14 / 10 / 14 / 16, gap 12, 12 px corners, the pop-up surface.
  list: { flex: 1, minHeight: 0, overflowY: "auto", display: "flex", flexDirection: "column", gap: "8px", padding: "2px 0 12px" },
  card: {
    display: "flex",
    alignItems: "flex-start",
    gap: "12px",
    padding: "14px 10px 14px 16px",
    borderRadius: "12px",
    backgroundColor: c.frost,
    border: `1px solid ${c.strokeFlyout}`,
    // No shadow: in a list the shadows ran together into a dark band between the cards (owner, 2026-11-28).
    flexShrink: 0,
  },
  cardIcon: { display: "flex", flexShrink: 0 },
  cardBody: { flex: 1, minWidth: 0, display: "flex", flexDirection: "column", gap: "4px" },
  cardTitle: { display: "flex", alignItems: "center", gap: "8px", minWidth: 0, fontSize: "14px", lineHeight: "20px", fontWeight: tokens.fontWeightSemibold, color: c.text },
  cardText: { fontSize: "12px", lineHeight: "16px", color: c.text2, whiteSpace: "normal", overflowWrap: "anywhere" },
  cardMeta: { fontSize: "12px", lineHeight: "16px", color: c.text3 },
  cardActions: { display: "flex", gap: "8px", paddingTop: "8px" },
  selected: { backgroundColor: c.selected },
  note: { color: c.text3, fontSize: tokens.fontSizeBase200, padding: "12px 8px", borderTop: `1px solid ${c.divider}`, flexShrink: 0 },
});

/** The Activity list (owner, #144): starts, downloads, tools and browser requests, kept current while the page is open. */
function useActivity() {
  const [list, setList] = useState<ErrorEntry[]>([]);
  useEffect(() => {
    api.activityLog().then((l) => setList(l ?? [])).catch(() => {});
    const un = listen<ErrorEntry>("activity-logged", (ev) => setList((l) => [ev.payload, ...l.filter((x) => x.id !== ev.payload.id)]));
    return () => void un.then((f) => f());
  }, []);
  return [list, setList] as const;
}

export function ErrorLogPage({ list, setList }: { list: ErrorEntry[]; setList: (l: ErrorEntry[]) => void }) {
  const s = useStyles();
  const [tab, setTab] = useState<"open" | "solved" | "activity">("open");
  const [selected, setSelected] = useState<number | null>(null);
  const [activity, setActivity] = useActivity();
  const open = list.filter((e) => !e.solvedIn);
  const solved = list.filter((e) => e.solvedIn);
  const rows = tab === "open" ? open : tab === "solved" ? solved : activity;
  // 40 cards at first, 40 more as the list nears its end (owner, 2026-11-28: switching to Activity, ~190 entries,
  // lagged; loading takes 5 ms, drawing every card at once was the delay).
  const [limit, setLimit] = useState(40);
  useEffect(() => setLimit(40), [tab]);
  const more = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = more.current;
    if (!el) return;
    const io = new IntersectionObserver((x) => x.some((e) => e.isIntersecting) && setLimit((l) => l + 40), { rootMargin: "400px" });
    io.observe(el);
    return () => io.disconnect();
  }, [limit, rows.length, tab]);
  // A delete button on each entry, so a tester can remove what they don't want to share (owner, #145).
  const remove = (e: ErrorEntry) => {
    const isActivity = tab === "activity";
    api
      .deleteLogEntries([e.id], isActivity)
      .then(() => (isActivity ? setActivity(activity.filter((x) => x.id !== e.id)) : setList(list.filter((x) => x.id !== e.id))))
      .catch(() => {});
  };
  // Everything (open, solved, activity) as one text file in the download folder (owner, Q15).
  const exportAll = () =>
    api
      .exportLog()
      .then((path) => notify.success("Log exported", path.split(/[\\/]/).pop(), { label: "Open folder", onClick: () => void api.openFolder(path).catch(() => {}) }))
      .catch((e) => notify.error("Couldn't export the log", String(e)));

  // Clear asks first (owner decision S-39); `clearing` is the tab it was asked on.
  const [clearing, setClearing] = useState<typeof tab | null>(null);
  const clear = () => {
    setClearing(null);
    if (tab === "activity") {
      api.clearActivity().then(() => setActivity([])).catch(() => {});
      return;
    }
    api.clearErrors(tab === "solved").then(() => setList(tab === "solved" ? open : solved)).catch(() => {});
  };

  return (
    <div className={s.page}>
      <CardToolbar className={s.toolbar}>
        <Switcher
          label="Errors"
          value={tab}
          onChange={setTab}
          items={[
            { value: "open", label: `Open · ${open.length}` },
            { value: "solved", label: `Solved · ${solved.length}` },
            { value: "activity", label: `Activity · ${activity.length}` },
          ]}
        />
        <Grow />
        <Button look="secondary" icon={<I.Close size={16} />} disabled={rows.length === 0} onClick={() => setClearing(tab)}>
          {tab === "solved" ? "Clear solved" : "Clear"}
        </Button>
        <Button look="secondary" icon={<I.Download size={16} />} disabled={list.length + activity.length === 0} onClick={exportAll}>
          Export
        </Button>
        <Button look="primary" icon={<I.CopyAll />} disabled={rows.length === 0} onClick={() => writeText(rows.map(errorText).join("\n"))}>
          Copy all
        </Button>
      </CardToolbar>
      {rows.length === 0 ? (
        <div className={s.emptyBox}>
          <span className={s.emptyIcon}>
            <I.Done size={32} />
          </span>
          <span className={s.emptyTitle}>{tab === "open" ? "No errors" : tab === "solved" ? "Nothing solved yet" : "No activity yet"}</span>
          <span className={s.emptyText}>
            {tab === "open"
              ? "Errors WinDM shows while you use it are kept here, so you can copy them all at once."
              : tab === "solved"
                ? "Errors that stop happening after an update show up here."
                : "What WinDM does shows up here: starts, downloads, tools and the browser extension."}
          </span>
        </div>
      ) : (
        // key: another tab opens at its top, not at the last tab's scroll place (7.14: Solved opened in the middle).
        <div key={tab} className={s.list} role="list" aria-label="Error log">
          {rows.slice(0, limit).map((e) => (
            <div key={e.id} role="listitem" className={mergeClasses(s.card, selected === e.id && s.selected)} onClick={() => setSelected(e.id)}>
              <span className={s.cardIcon} style={{ color: tab === "open" ? c.critical : tab === "solved" ? c.success : c.text2 }}>
                {tab === "open" ? <I.ErrorOpen /> : tab === "solved" ? <I.ErrorSolved /> : <I.ErrorInfo />}
              </span>
              <div className={s.cardBody}>
                <span className={s.cardTitle}>
                  <span className={s.ell}>{e.place ? `${e.area} · ${e.place}` : e.area}</span>
                  {e.seenAgain && <StatusLabel tone="critical">Seen again (was solved in {e.seenAgain})</StatusLabel>}
                </span>
                <span className={mergeClasses(s.cardText, "selectable")}>{e.message}</span>
                <span className={s.cardMeta}>
                  {when(e.at)} · {tab === "solved" ? `Solved in ${e.solvedIn}` : `WinDM ${e.version}`}
                </span>
                <div className={s.cardActions}>
                  <Button look="secondary" icon={<I.Copy size={16} />} onClick={() => writeText(errorText(e))}>
                    Copy
                  </Button>
                </div>
              </div>
              <Button look="icon" label="Delete" icon={<I.Close size={16} />} onClick={() => remove(e)} />
            </div>
          ))}
          {rows.length > limit && <div ref={more} style={{ height: 1, flexShrink: 0 }} />}
        </div>
      )}
      {/* The note sits at the bottom of the page, not right under the rows (owner, v1.9.8 test). */}
      {rows.length > 0 && <div className={s.note}>
            {tab === "open"
              ? 'Errors from this version. When a newer WinDM starts, these move to Solved. If one happens again it comes back here as "Seen again". Copy all copies the list as plain text (with version and area).'
              : tab === "solved"
                ? "Errors that didn't happen again after an update: your history of what got fixed. Kept until you clear them."
                : "Links show only the site's name. Delete any line you don't want to share, then Copy all or Export (Export saves errors and activity as one text file)."}
          </div>}
      <Dialog
        open={clearing !== null}
        onClose={() => setClearing(null)}
        title={tab === "open" ? "Clear the open errors?" : tab === "solved" ? "Clear the solved errors?" : "Clear the activity?"}
        width={440}
        footer={
          <>
            <Button onClick={() => setClearing(null)}>Cancel</Button>
            <Button look="primary" onClick={clear}>
              {tab === "solved" ? "Clear solved" : "Clear"}
            </Button>
          </>
        }
      >
        {`${rows.length} ${rows.length === 1 ? "entry is" : "entries are"} removed from the Error log.`}
      </Dialog>
    </div>
  );
}
