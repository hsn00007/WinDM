// Downloader page in v2 (approved v2.2 look, Figma (design reference)):
// toolbar (add · resume pause stop · delete queue more · file types · columns), the table (no checkboxes: click,
// Ctrl, Shift, drag select), the information panel in three groups, the frosted right-click menu and the v2 dialogs
// (Rename, Remove all finished / failed; Delete and Add download live in pages.tsx). The link field is in the title bar (App.tsx).
import { moveToQueue, startQueue } from "./queuemove";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { makeStyles, tokens, Tooltip } from "@fluentui/react-components";
import { Spinner } from "./ui/Spinner";
import { writeText } from "./clipboard";
import { api, compareText, formatBytes, hostOf, LINK_WORDS, MAIN_QUEUE, Queue, Task, timeLeft } from "./api";
import { useLiveTask, useLiveTasks } from "./taskstore";
import { FileIcon } from "./fileicon";
import { RemoveDialog } from "./pages";
import { RowSpeed } from "./downloadwindow";
import { ExplorerMenu } from "./menu";
import { ColumnsButton, ColumnsContextMenu, useHiddenColumns, useSavedSort } from "./columns";
import { I } from "./icons";
import { downloaderFilter, progressOf, ProgressCell } from "./home";
import { when } from "./errorlog";
import { c } from "./theme";
import { Button } from "./ui/Button";
import { CardToolbar, Grow, ToolbarSep } from "./ui/Card";
import { Dialog } from "./ui/Dialog";
import { Field } from "./ui/Field";
import { InfoPanel } from "./ui/InfoPanel";
import { SelectionPanel } from "./selection";
import { Highlight, useReveal } from "./search";
import { Menu, MenuDivider, MenuGroupHeader, MenuItem, MenuList, MenuSurface, MenuTrigger } from "./ui/Menu";
import { Switcher } from "./ui/Switcher";
import { Column, CutText, StatusLabel, Table, Tone, usePageKeys } from "./ui/Table";
import { pressed } from "./shortcuts";

/** Opens a download's file or folder; a file that was moved or deleted shows a message instead (FEEDBACK #15). */
let notice: (text: string) => void = () => {};
function openFile(id: string, reveal: boolean) {
  api.open(id, reveal).catch((e) => notice(String(e)));
}

const types = [
  { value: "all", label: "All" },
  { value: "video", label: "Video" },
  { value: "music", label: "Music" },
  { value: "documents", label: "Documents" },
  { value: "compressed", label: "Compressed" },
  { value: "programs", label: "Programs" },
];

const useStyles = makeStyles({
  name: { display: "flex", alignItems: "center", gap: "6px", minWidth: 0 },
  // Figma "Row buttons": 24 px buttons, 14 px icons
  gone: { display: "flex", flexShrink: 0, color: c.critical },
  rowBtn: { width: "24px", maxWidth: "24px", height: "24px", minHeight: "24px" },
  ell: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", minWidth: 0 },
  dim: { color: c.text2 },
  busy: { display: "inline-flex", alignItems: "center", gap: "6px", maxWidth: "100%", minWidth: 0 },
  // A narrow Speed column ends the word in "…" instead of cutting it ("Connectir", owner 2026-11-29).
  busyText: { minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  sort: { display: "inline-flex", alignItems: "center", gap: "6px" },
  toolbar: { margin: "-8px -12px 0" },
  // Fix 1.04: the file types, their line and the columns button wrap together (at the right), so the columns button
  // never drops alone to a second line (960 px wide with Ubuntu's wider font).
  toolbarEnd: { display: "flex", alignItems: "center", gap: "2px", marginLeft: "auto" },
  tableArea: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, margin: "0 -4px" },
  empty: { padding: "48px 0", textAlign: "center", color: c.text2 },
  note: { color: c.text2, fontSize: tokens.fontSizeBase200 },
});

/** Where a download came from (source, quality, format…). */
export function describe(t: Task) {
  const quality = t.quality === "transcript" ? "transcript" : t.quality?.startsWith("audio") ? "audio" : t.quality === "best" ? "best quality" : t.quality ? `${t.quality}p` : null;
  const extra = [t.format?.toUpperCase(), t.clip ? `part ${t.clip}` : null, t.subs ? `subtitles ${t.subs}` : null].filter(Boolean);
  return [t.source ?? hostOf(t.url), t.kind === "video" ? quality : null, ...extra].filter(Boolean).join(" · ");
}

/** The status pill of the info panel. */
function status(t: Task): [Tone, string] {
  const p = t.total ? Math.round((t.downloaded / t.total) * 100) : null;
  switch (t.status) {
    case "completed":
      return ["success", "Complete"];
    case "failed":
      return ["critical", "Failed"];
    case "paused":
      return ["caution", p !== null ? `Paused · ${p}%` : "Paused"];
    case "queued":
      return ["accent", "Queued"];
    default:
      return ["accent", p !== null ? `Downloading · ${p}%` : "Downloading"];
  }
}

/** Size column: the file's size; a failed download shows what is kept next to it, "252.3 / 529.0 MB" (owner, v1.9.8
 * test: tell kept and size apart). */
function sizeCell(t: Task) {
  if (t.status !== "failed" || !t.downloaded) return t.total ? formatBytes(t.total) : "";
  const kept = formatBytes(t.downloaded);
  if (!t.total) return <span title="Kept so far (the full size isn't known)">{kept}</span>;
  const total = formatBytes(t.total);
  const [kn, ku] = kept.split(" ");
  const short = ku && total.endsWith(" " + ku) ? `${kn} / ${total}` : `${kept} / ${total}`;
  return <span title={`${kept} kept of ${total}`}>{short}</span>;
}

const STATUS_RANK: Record<string, number> = { failed: 0, paused: 1, queued: 2, downloading: 3, completed: 4, seeding: 4 };
const progressRank = (t: Task) => (STATUS_RANK[t.status] ?? 1) * 2 + (t.status === "completed" || t.status === "seeding" ? 1 : t.total ? Math.min(1, t.downloaded / t.total) : 0);
type SortKey = "name" | "size" | "progress" | "speed" | "added";
const compare: Record<SortKey, (a: Task, b: Task) => number> = {
  name: (a, b) => compareText(a.fileName, b.fileName),
  size: (a, b) => (a.total ?? 0) - (b.total ?? 0),
  // Status first, then how far it got: a failed bar is drawn full, so sorting by the bar put failed rows among the
  // finished ones (owner, v1.9.8 test).
  progress: (a, b) => progressRank(a) - progressRank(b),
  speed: (a, b) => a.speed - b.speed,
  added: (a, b) => a.addedAt - b.addedAt,
};

/** Information panel for the clicked download: Progress / Connection / File. */
function Details({ task, queues, openWindow }: { task: Task; queues: Queue[]; openWindow: (id: string) => void }) {
  const t = useLiveTask(task); // progress from the task store (M6 part 2)
  const [segs, setSegs] = useState<{ n: number; done: number } | null>(null);
  useEffect(() => {
    let live = true;
    const load = () =>
      api
        .taskSegments(t.id)
        .then((g) => live && setSegs(g ? { n: g.segments.length, done: g.segments.filter((x) => x.downloaded >= x.end - x.start).length } : null))
        .catch(() => live && setSegs(null));
    load();
    const timer = t.status === "downloading" ? setInterval(load, 2000) : undefined;
    return () => {
      live = false;
      if (timer) clearInterval(timer);
    };
  }, [t.id, t.status]);
  const [tone, label] = status(t);
  const downloaded = t.status === "completed" ? formatBytes(t.total ?? t.downloaded) : t.total ? `${formatBytes(t.downloaded)} of ${formatBytes(t.total)}` : formatBytes(t.downloaded);
  const progress: [string, React.ReactNode][] = [
    ["Downloaded", downloaded],
    ["Speed", t.status === "downloading" ? `${formatBytes(t.speed)}/s` : "—"],
    ["Time left", timeLeft(t).replace(" left", "") || "—"],
  ];
  if (t.status === "failed") progress.push(["Error", t.error ?? "unknown error"]);
  else if (t.stage) progress.push(["Now", t.stage]);
  const file: [string, React.ReactNode][] = [
    ["Save to", t.path || "—"],
    ["Queue", queues.find((q) => q.id === t.queue)?.name ?? "None"],
    ["Added", when(t.addedAt)],
  ];
  if (t.post) file.push(["After download", t.post]);
  return (
    <InfoPanel
      motionKey={t.id}
      icon={<FileIcon task={t} size={20} />}
      title={t.fileName}
      status={<StatusLabel tone={tone}>{label}</StatusLabel>}
      actions={
        <>
          <Button icon={<I.Folder size={14} />} onClick={() => openFile(t.id, true)}>
            Show in folder
          </Button>
          {/* Only while it isn't finished (owner, FEEDBACK #24). */}
          {t.status !== "completed" && (
            <Button icon={<I.Window size={14} />} onClick={() => openWindow(t.id)}>
              Download window
            </Button>
          )}
        </>
      }
      groups={[
        { title: "Progress", rows: progress },
        {
          title: "Connection",
          rows: [
            ["Connections", segs ? `${segs.n} (${segs.done} finished)` : t.kind === "file" ? String(t.connections) : "—"],
            ["Resume", segs ? "Supported" : "—"],
            ["Source", describe(t) || "—"],
          ],
        },
        { title: "File", rows: file },
      ]}
    />
  );
}

export function DownloaderHome({
  tasks,
  filter,
  query,
  queues,
  showPanel,
  onAdd,
  openWindow,
  onCount,
  onQueueSettings,
  onQueueDeleted,
  welcome,
}: {
  /** Q-9: the welcome card of a new install, shown instead of the empty list's line (the info panel hides meanwhile). */
  welcome?: ReactNode;
  /** How many rows show (the count in the search box). */
  onCount?: (n: number) => void;
  /** More → Queue settings…: the Scheduler, on this queue. */
  onQueueSettings?: (id: string) => void;
  /** More → Delete queue…: the view goes back to All downloads. */
  onQueueDeleted?: () => void;
  tasks: Task[];
  filter: string;
  query: string;
  queues: Queue[];
  showPanel: boolean;
  onAdd: () => void;
  openWindow: (id: string) => void;
}) {
  const s = useStyles();
  const [type, setType] = useState("all");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [active, setActive] = useState<string | null>(null);
  const [removing, setRemoving] = useState<Task[] | null>(null);
  const [menu, setMenu] = useState<{ task: Task; x: number; y: number } | null>(null);
  // 2.08: the rows whose Speed limit dialog is open (ids: the dialog shows the live rows).
  const [speedFor, setSpeedFor] = useState<string[] | null>(null);
  const speedTasks = speedFor ? tasks.filter((t) => speedFor.includes(t.id)) : [];
  // More (…) holds actions for the whole list (owner, v1.9.5 test #6): remove every finished or failed one, retry failed.
  const [clearing, setClearing] = useState<"completed" | "failed" | null>(null);
  const [renaming, setRenaming] = useState<Task | null>(null);
  const [sort, setSort] = useSavedSort("downloads", Object.keys(compare) as SortKey[]);
  const [hidden, setHidden] = useHiddenColumns("downloads");
  const [message, setMessage] = useState<string | null>(null);
  notice = setMessage;
  // Finished downloads whose file is gone: checked when the page opens, the list changes, or WinDM gets focus.
  const [missing, setMissing] = useState<Set<string>>(new Set());
  const doneCount = tasks.filter((t) => t.status === "completed").length;
  useEffect(() => {
    const check = () => api.missingFiles().then((ids) => setMissing(new Set(ids))).catch(() => {});
    check();
    window.addEventListener("focus", check);
    return () => window.removeEventListener("focus", check);
  }, [doneCount]);

  // Sorted by progress, speed or size: follow the live values so the order keeps up (M6 part 2: progress no longer
  // reaches this page otherwise; a running download's size is a progress value too, fix 2.03).
  const live = useLiveTasks(tasks, sort?.key === "progress" || sort?.key === "speed" || sort?.key === "size");
  const shown = useMemo(() => {
    const tasks = live;
    const test = downloaderFilter(filter);
    const q = query.trim().toLowerCase();
    const list = tasks.filter((t) => test(t) && (type === "all" || t.category === type) && (!q || t.fileName.toLowerCase().includes(q) || t.url.toLowerCase().includes(q)));
    if (sort) return list.sort((a, b) => (sort.desc ? -1 : 1) * compare[sort.key](a, b));
    // A queue shows its downloads in queue order; everything else newest first.
    return filter.startsWith("queues/") ? list : list.sort((a, b) => b.addedAt - a.addedAt);
  }, [live, filter, query, type, sort]);
  const picked = shown.filter((t) => selected.has(t.id));
  useEffect(() => onCount?.(shown.length), [shown.length]);
  // Picked in the search drop-down (search.tsx): every type, that row selected.
  useReveal((id) => {
    if (!tasks.some((t) => t.id === id && t.kind !== "torrent")) return false;
    setType("all");
    setSelected(new Set([id]));
    setActive(id);
    return true;
  });
  const resumable = picked.filter((t) => t.status === "paused" || t.status === "failed");
  const stoppable = picked.filter((t) => t.status === "downloading" || t.status === "queued");
  // Start/Stop queue act on the queue picked in the sidebar.
  const activeQueue = filter.startsWith("queues/") ? queues.find((q) => q.id === filter.split("/")[1]) : undefined;
  // More → Empty queue… / Delete queue… ask first (owner, 2026-11-28).
  const [queueAsk, setQueueAsk] = useState<"empty" | "delete" | null>(null);
  const inQueue = activeQueue ? tasks.filter((t) => t.queue === activeQueue.id) : [];
  // In a queue's view the "all" actions (More, Stop all) act on that queue only (owner, 2026-11-28).
  const scope = activeQueue ? tasks.filter((t) => t.queue === activeQueue.id) : tasks;
  const completed = scope.filter((t) => t.kind !== "torrent" && t.status === "completed");
  const failed = scope.filter((t) => t.kind !== "torrent" && t.status === "failed");
  // T-3: `tasks` here leaves out the Site grabber's files, so Stop all / Resume all go one by one over this list (the
  // engine's pause_all would stop them too; it stays for the tray, quitting and updates).
  const stopAll = () => scope.filter((t) => t.status === "downloading" || t.status === "queued").forEach((t) => api.pause(t.id));
  const resumeAll = () => scope.filter((t) => t.status === "paused" || t.status === "failed").forEach((t) => api.resume(t.id));
  const clearList = clearing === "failed" ? failed : completed;
  const activeTask = shown.find((t) => t.id === active) ?? (picked.length === 1 ? picked[0] : undefined);

  const head = (key: SortKey, title: string) => (
    <span className={s.sort}>
      {title}
      {sort?.key === key && (sort.desc ? <I.ChevronDown size={10} /> : <span style={{ display: "flex", transform: "rotate(180deg)" }}><I.ChevronDown size={10} /></span>)}
    </span>
  );
  const sortBy = (key: SortKey) => () => setSort((o) => (o?.key === key ? (o.desc ? { key, desc: false } : null) : { key, desc: true }));
  const allColumns: (Column<Task> & { label: string })[] = [
    {
      id: "name",
      label: "File name",
      title: head("name", "File name"),
      onHeaderClick: sortBy("name"),
      cell: (t) => (
        <span className={s.name}>
          <FileIcon task={t} size={16} />
          <CutText full={t.fileName} className={s.ell} style={missing.has(t.id) ? { color: c.text3, textDecoration: "line-through" } : undefined}>
            <Highlight text={t.fileName} q={query} />
          </CutText>
          {missing.has(t.id) && (
            <Tooltip content="Not on your PC any more (moved or deleted)" relationship="label" withArrow>
              <span className={s.gone}>
                <I.Failed size={14} />
              </span>
            </Tooltip>
          )}
        </span>
      ),
    },
    { id: "size", label: "Size", title: head("size", "Size"), width: 120, dim: true, onHeaderClick: sortBy("size"), cell: sizeCell },
    { id: "progress", label: "Progress", title: head("progress", "Progress"), width: 132, onHeaderClick: sortBy("progress"), cell: (t) => <ProgressCell task={t} width="fill" /> },
    {
      id: "speed",
      label: "Speed",
      title: head("speed", "Speed"),
      width: 92,
      onHeaderClick: sortBy("speed"),
      cell: (t) =>
        t.status === "downloading" && t.speed > 0 && t.stage !== "Connecting" ? (
          `${formatBytes(t.speed)}/s`
        ) : t.status === "downloading" ? (
          // Right after Start/Resume, until the first bytes arrive (owner: show that it's working).
          <span className={s.busy}>
            <Spinner size="extra-tiny" />
            <span className={s.busyText} title={t.stage && t.stage !== "Downloading" && t.stage !== "Connecting" ? t.stage : "Connecting…"}>
              {t.stage && t.stage !== "Downloading" && t.stage !== "Connecting" ? t.stage : "Connecting…"}
            </span>
          </span>
        ) : t.status === "queued" ? (
          <span className={s.dim}>Waiting</span>
        ) : (
          ""
        ),
    },
    { id: "left", label: "Time left", title: "Time left", width: 96, dim: true, cell: (t) => timeLeft(t).replace(" left", "") },
    { id: "last", label: "Added", title: head("added", "Added"), width: 128, dim: true, onHeaderClick: sortBy("added"), cell: (t) => when(t.addedAt) },
  ];
  const columnChoices = allColumns.filter((col) => col.id !== "name").map((col) => ({ id: col.id, label: col.label }));
  // Narrow window: every column stays; the table scrolls sideways (owner, FEEDBACK #105).
  const columns = allColumns.filter((col) => col.id === "name" || !hidden.includes(col.id));

  // The shortcuts shown in the right-click menu work on the selected rows (Explorer-style).
  // Keys from Settings › Keyboard shortcuts (shortcuts.ts), so a changed key works here at once.
  const onKeys = (e: Parameters<Parameters<typeof usePageKeys>[0]>[0]) => {
    if ((e.target as HTMLElement).closest("input, textarea")) return;
    if (pressed("pauseAll", e)) return e.preventDefault(), stopAll();
    if (pressed("resumeAll", e)) return e.preventDefault(), resumeAll();
    const list = picked.length ? picked : activeTask ? [activeTask] : [];
    if (list.length === 0) return;
    if (pressed("delete", e)) setRemoving(list);
    else if (pressed("rename", e) && list.length === 1 && list[0].status === "completed") setRenaming(list[0]);
    else if (pressed("open", e) && list.length === 1) list[0].status === "completed" ? openFile(list[0].id, false) : openWindow(list[0].id);
    else if (pressed("copyLink", e) && !window.getSelection()?.toString()) writeText(list.map((t) => t.url).join("\n"));
    else if (pressed("pauseResume", e)) {
      // Like the right-click menu: anything running stops; otherwise the stopped ones resume.
      const running = list.filter((t) => t.status === "downloading" || t.status === "queued");
      if (running.length) running.forEach((t) => api.pause(t.id));
      else list.filter((t) => t.status === "paused" || t.status === "failed").forEach((t) => api.resume(t.id));
    } else return;
    e.preventDefault();
  };
  usePageKeys(onKeys);

  return (
    <>
      <CardToolbar
        className={s.toolbar}
        role="toolbar"
        aria-label="Download actions"
        // Empty space in the command bar / chip row clears the selection too (owner, v1.8 test #58).
        onMouseDown={(e) => {
          if (e.button === 0 && !(e.target as HTMLElement).closest("button, input, [role=radio], [role=tab], [role=menu]")) {
            setSelected(new Set());
            setActive(null);
          }
        }}
      >
        <Button look="icon" label="Add download" icon={<I.Add />} onClick={onAdd} />
        <ToolbarSep />
        <Button look="icon" label="Resume" icon={<I.Play />} onClick={() => resumable.forEach((t) => api.resume(t.id))} disabled={resumable.length === 0} />
        <Button look="icon" label="Stop" icon={<I.Pause />} onClick={() => stoppable.forEach((t) => api.pause(t.id))} disabled={stoppable.length === 0} />
        <Button look="icon" label={activeQueue ? `Stop all in ${activeQueue.name}` : "Stop all"} icon={<I.Stop />} onClick={stopAll} />
        <ToolbarSep />
        <Button look="icon" label="Delete" icon={<I.Delete />} onClick={() => setRemoving(picked)} disabled={picked.length === 0} />
        <Menu>
          <MenuTrigger disableButtonEnhancement>
            <Button look="icon" label={picked.some((t) => t.queue) ? "Move to queue" : "Add to queue"} icon={<I.Queue />} disabled={picked.length === 0} />
          </MenuTrigger>
          <MenuSurface>
            <MenuList>
              {queues.map((q) => {
                const here = picked.length > 0 && picked.every((t) => t.queue === q.id);
                return (
                  <MenuItem key={q.id} icon={here ? <I.Done /> : <span style={{ width: 16 }} />} disabled={here} onClick={() => moveToQueue(picked, q.id, queues)}>
                    {q.name}
                  </MenuItem>
                );
              })}
              {picked.some((t) => t.queue) && <MenuDivider />}
              {picked.some((t) => t.queue) && (
                <MenuItem icon={<I.Close />} onClick={() => moveToQueue(picked, null, queues)}>
                  Take out of the queue
                </MenuItem>
              )}
            </MenuList>
          </MenuSurface>
        </Menu>
        {activeQueue && (
          <>
            <ToolbarSep />
            <Button look="icon" label={`Start queue: ${activeQueue.name}`} icon={<I.QueueStart />} onClick={() => startQueue(activeQueue.id)} disabled={activeQueue.running} />
            <Button look="icon" label={`Stop queue: ${activeQueue.name}`} icon={<I.QueueStop />} onClick={() => api.stopQueue(activeQueue.id)} disabled={!activeQueue.running} />
          </>
        )}
        <Menu>
          <MenuTrigger disableButtonEnhancement>
            <Button look="icon" label="More" icon={<I.More size={18} />} />
          </MenuTrigger>
          <MenuSurface>
            <MenuList>
              {/* A queue's own view: the queue's commands first (owner, 2026-11-28). */}
              {activeQueue && (
                <>
                  <MenuGroupHeader>{activeQueue.name}</MenuGroupHeader>
                  <MenuItem icon={<I.QueueStart />} disabled={activeQueue.running} onClick={() => startQueue(activeQueue.id)}>
                    Start queue
                  </MenuItem>
                  <MenuItem icon={<I.QueueStop />} disabled={!activeQueue.running} onClick={() => api.stopQueue(activeQueue.id)}>
                    Stop queue
                  </MenuItem>
                  <MenuItem icon={<I.Scheduler />} onClick={() => onQueueSettings?.(activeQueue.id)}>
                    Queue settings
                  </MenuItem>
                  <MenuItem icon={<I.Close />} disabled={inQueue.length === 0} onClick={() => setQueueAsk("empty")}>
                    Empty queue
                  </MenuItem>
                  <MenuItem icon={<I.Delete />} disabled={activeQueue.id === MAIN_QUEUE} onClick={() => setQueueAsk("delete")}>
                    Delete queue
                  </MenuItem>
                  <MenuDivider />
                </>
              )}
              {/* Owner, FEEDBACK #162 / docs/WORDING.md: short names, plus Resume all and Pause all. */}
              <MenuItem icon={<I.Play />} onClick={resumeAll}>
                Resume all
              </MenuItem>
              <MenuItem icon={<I.Stop />} onClick={stopAll}>
                Stop all
              </MenuItem>
              <MenuItem icon={<I.Refresh />} disabled={failed.length === 0} onClick={() => failed.forEach((t) => api.resume(t.id))}>
                Retry all failed
              </MenuItem>
              <MenuDivider />
              <MenuItem icon={<I.Done />} disabled={completed.length === 0} onClick={() => setClearing("completed")}>
                Remove all finished
              </MenuItem>
              <MenuItem icon={<I.Failed />} disabled={failed.length === 0} onClick={() => setClearing("failed")}>
                Remove all failed
              </MenuItem>
            </MenuList>
          </MenuSurface>
        </Menu>
        <Grow />
        <span className={s.toolbarEnd}>
          <Switcher label="File types" items={types} value={type} onChange={setType} />
          <ToolbarSep />
          <ColumnsButton columns={columnChoices} hidden={hidden} setHidden={setHidden} table="Downloads" />
        </span>
      </CardToolbar>

      <div className={s.tableArea}>
        <Table
          label="Downloads"
          animateKey={query.trim().toLowerCase()}
          memoKey={`${query}|${[...missing].join(",")}`}
          live={useLiveTask}
          // Several rows picked: no row keeps its icons (FEEDBACK #91).
          activeId={picked.length > 1 ? null : (activeTask?.id ?? null)}
          columns={columns}
          rows={shown}
          rowId={(t) => t.id}
          wrapHeader={(h) => (
            <ColumnsContextMenu columns={columnChoices} hidden={hidden} setHidden={setHidden} table="Downloads">
              {h}
            </ColumnsContextMenu>
          )}
          selected={selected}
          onSelect={(sel, id) => {
            setSelected(sel);
            // Nothing selected any more: the info panel and the row's icons go too (owner, v1.8 test #58).
            // The panel and row buttons follow a selected row: a Ctrl+click that takes the clicked row out keeps the
            // last one still selected, or none (then a single selected row fills the panel) (fix 2.02).
            setActive((a) => (id && sel.has(id) ? id : a && sel.has(a) ? a : null));
          }}
          // Double-click: open a finished file, or the download window of one that isn't.
          onOpen={(t) => (t.status === "completed" ? openFile(t.id, false) : openWindow(t.id))}
          onMenu={(t, e) => {
            setActive(t.id);
            setMenu({ task: t, x: e.clientX, y: e.clientY });
          }}
          rowEnd={(t) => (
            <>
              <Button look="icon" className={s.rowBtn} label="Show in folder" icon={<I.Folder size={14} />} onClick={() => openFile(t.id, true)} />
              <Button
                look="icon"
                className={s.rowBtn}
                label="More"
                icon={<I.More size={14} />}
                onClick={(e) => {
                  const r = e.currentTarget.getBoundingClientRect();
                  setActive(t.id);
                  setMenu({ task: t, x: r.left, y: r.bottom });
                }}
              />
            </>
          )}
          empty={tasks.some((t) => t.kind !== "torrent") ? "No downloads here" : (welcome ?? "No downloads yet. Paste a link above or copy one.")}
        />
      </div>

      {showPanel &&
        !(welcome && !tasks.some((t) => t.kind !== "torrent")) &&
        (picked.length > 1 ? (
          <SelectionPanel tasks={picked} />
        ) : activeTask ? (
          <Details task={activeTask} queues={queues} openWindow={openWindow} />
        ) : (
          <InfoPanel empty="Click a download to see its details." />
        ))}

      {menu && (
        <RowMenu
          task={menu.task}
          x={menu.x}
          y={menu.y}
          // Acts on all selected rows when the right-clicked row is one of them.
          tasks={selected.has(menu.task.id) && picked.length > 1 ? picked : [menu.task]}
          queues={queues}
          openWindow={openWindow}
          onDelete={setRemoving}
          onRename={setRenaming}
          onSpeed={(t) => setSpeedFor(t.map((x) => x.id))}
          onClose={() => setMenu(null)}
        />
      )}
      {activeQueue && (
        <Dialog
          open={queueAsk !== null}
          onClose={() => setQueueAsk(null)}
          // Empty: the wording of "Empty and stop …?" (owner's decision 6) when it runs; Delete: the Scheduler's question.
          title={queueAsk === "delete" ? `Delete ${activeQueue.name}?` : activeQueue.running ? `Empty and stop ${activeQueue.name}?` : `Empty ${activeQueue.name}?`}
          width={440}
          footer={
            <>
              <Button onClick={() => setQueueAsk(null)}>Cancel</Button>
              <Button
                look="primary"
                onClick={async () => {
                  const ask = queueAsk;
                  setQueueAsk(null);
                  if (ask === "delete") {
                    await api.deleteQueue(activeQueue.id).catch(() => {});
                    onQueueDeleted?.();
                  } else {
                    if (activeQueue.running) await api.stopQueue(activeQueue.id).catch(() => {});
                    await api.setTaskQueue(inQueue.map((t) => t.id), null).catch(() => {});
                  }
                }}
              >
                {queueAsk === "delete" ? "Delete queue" : activeQueue.running ? "Take out and stop" : "Take out"}
              </Button>
            </>
          }
        >
          {inQueue.length === 0
            ? "It has no downloads in it."
            : `${inQueue.length === 1 ? "Its download stays in your list and just leaves" : `Its ${inQueue.length} downloads stay in your list and just leave`} the queue. Downloads that are running keep going.`}
        </Dialog>
      )}
      <Dialog open={message !== null} onClose={() => setMessage(null)} title={message && message === LINK_WORDS.missingFolder ? "Folder not found" : "File not found"} width={420} footer={<Button look="primary" onClick={() => setMessage(null)}>OK</Button>}>
        {message}
      </Dialog>
      {renaming && <RenameDialog task={renaming} onClose={() => setRenaming(null)} />}
      <RemoveDialog tasks={removing} onClose={() => setRemoving(null)} />
      <Dialog
        open={speedFor !== null && speedTasks.length > 0}
        onClose={() => setSpeedFor(null)}
        title={speedTasks.length > 1 ? `Speed limit · ${speedTasks.length} downloads` : "Speed limit"}
        width={340}
        footer={
          <Button look="primary" onClick={() => setSpeedFor(null)}>
            Done
          </Button>
        }
      >
        {speedFor && <RowSpeed key={speedFor.join()} tasks={speedTasks} />}
      </Dialog>
      <Dialog
        open={clearing !== null}
        onClose={() => setClearing(null)}
        title={clearing === "failed" ? "Remove failed downloads from the list?" : "Remove finished downloads from the list?"}
        width={480}
        footer={
          <>
            <Button onClick={() => setClearing(null)}>Cancel</Button>
            <Button
              look="primary"
              onClick={() => {
                clearList.forEach((t) => api.remove(t.id, false));
                setClearing(null);
              }}
            >
              Remove
            </Button>
          </>
        }
      >
        {clearing === "failed"
          ? `${failed.length} failed ${failed.length === 1 ? "download is" : "downloads are"} removed from the list, with what ${failed.length === 1 ? "it" : "they"} had downloaded so far.`
          : `${completed.length} finished ${completed.length === 1 ? "download is" : "downloads are"} removed from the list. The files stay on your PC.`}
      </Dialog>
    </>
  );
}

/** Right-click menu on a download row (Windows-style context menu on the frost surface). */
function RowMenu({
  task,
  tasks,
  x,
  y,
  queues,
  openWindow,
  onDelete,
  onRename,
  onSpeed,
  onClose,
}: {
  task: Task;
  tasks: Task[];
  onSpeed: (t: Task[]) => void;
  x: number;
  y: number;
  queues: Queue[];
  openWindow: (id: string) => void;
  onDelete: (t: Task[]) => void;
  onRename: (t: Task) => void;
  onClose: () => void;
}) {
  const many = tasks.length > 1;
  const done = task.status === "completed";
  const unfinished = tasks.filter((t) => t.status !== "completed");
  const canResume = tasks.some((t) => t.status === "paused" || t.status === "failed");
  const canStop = tasks.some((t) => t.status === "downloading" || t.status === "queued");
  const run = (f: () => unknown) => () => {
    f();
    onClose();
  };
  return (
    <ExplorerMenu x={x} y={y} onClose={onClose}>
      {many && <MenuGroupHeader>{tasks.length} downloads</MenuGroupHeader>}
      {!many && done && (
        <MenuItem icon={<I.Open />} secondaryContent="Enter" onClick={run(() => openFile(task.id, false))}>
          Open
        </MenuItem>
      )}
      {!many && (
        <MenuItem icon={<I.Folder />} onClick={run(() => openFile(task.id, true))}>
          Show in folder
        </MenuItem>
      )}
      {!many && !done && (
        <MenuItem icon={<I.Window />} secondaryContent="Enter" onClick={run(() => openWindow(task.id))}>
          Download window
        </MenuItem>
      )}
      {many && unfinished.length > 0 && (
        <MenuItem icon={<I.Window />} onClick={run(() => unfinished.forEach((t) => openWindow(t.id)))}>
          {unfinished.length > 1 ? `Download windows (${unfinished.length})` : "Download window"}
        </MenuItem>
      )}
      {(canResume || canStop) && <MenuDivider />}
      {canResume && (
        <MenuItem icon={<I.Play />} secondaryContent={canStop ? undefined : "Space"} onClick={run(() => tasks.filter((t) => t.status === "paused" || t.status === "failed").forEach((t) => api.resume(t.id)))}>
          Resume
        </MenuItem>
      )}
      {canStop && (
        <MenuItem icon={<I.Pause />} secondaryContent="Space" onClick={run(() => tasks.filter((t) => t.status === "downloading" || t.status === "queued").forEach((t) => api.pause(t.id)))}>
          Stop
        </MenuItem>
      )}
      {/* 2.08 (owner, 2026-12-27): Speed limit with the Speed box's choices, in a small dialog (not for torrents). */}
      {tasks.some((t) => t.kind !== "torrent" && t.status !== "completed") && (
        <MenuItem icon={<I.Speed />} onClick={run(() => onSpeed(tasks.filter((t) => t.kind !== "torrent" && t.status !== "completed")))}>
          Speed limit…
        </MenuItem>
      )}
      <MenuDivider />
      <MenuItem icon={<I.Copy />} secondaryContent="Ctrl+C" onClick={run(() => writeText(tasks.map((t) => t.url).join("\n")))}>
        {many ? "Copy links" : "Copy link"}
      </MenuItem>
      {!many && done && (
        <MenuItem icon={<I.Rename />} secondaryContent="F2" onClick={run(() => onRename(task))}>
          Rename
        </MenuItem>
      )}
      {/* Already in a queue: "Move to queue", the current queue ticked, then "Take out of the queue" after a line
          (owner, 2026-11-28 late). Not in one: "Add to queue". */}
      <Menu>
        <MenuTrigger disableButtonEnhancement>
          <MenuItem icon={<I.Queue />}>{tasks.some((t) => t.queue) ? "Move to queue" : "Add to queue"}</MenuItem>
        </MenuTrigger>
        <MenuSurface>
          <MenuList>
            {queues.map((q) => {
              const here = tasks.every((t) => t.queue === q.id);
              return (
                <MenuItem key={q.id} icon={here ? <I.Done /> : <span style={{ width: 16 }} />} disabled={here} onClick={run(() => moveToQueue(tasks, q.id, queues))}>
                  {q.name}
                </MenuItem>
              );
            })}
            {tasks.some((t) => t.queue) && <MenuDivider />}
            {tasks.some((t) => t.queue) && (
              <MenuItem icon={<I.Close />} onClick={run(() => moveToQueue(tasks, null, queues))}>
                Take out of the queue
              </MenuItem>
            )}
          </MenuList>
        </MenuSurface>
      </Menu>
      {!many && done && (
        <MenuItem
          icon={<I.Refresh />}
          onClick={run(() =>
            task.kind === "file"
              ? // The name it had (S-2: without it the link's own name was used, `getfile.php` for a server-named file).
                api.addTask({ url: task.url, fileName: task.fileName, start: true })
              : api.addMedia({ kind: task.kind, url: task.url, quality: task.quality ?? "best", title: task.fileName, thumbnail: task.thumbnail ?? undefined, source: task.source ?? undefined, start: true }),
          )}
        >
          Download again
        </MenuItem>
      )}
      <MenuDivider />
      <MenuItem icon={<I.Delete />} secondaryContent="Delete" onClick={run(() => onDelete(tasks))}>
        Delete
      </MenuItem>
    </ExplorerMenu>
  );
}

/** Rename a finished download (F2 or the right-click menu). */
function RenameDialog({ task, onClose }: { task: Task; onClose: () => void }) {
  const s = useStyles();
  const [name, setName] = useState(task.fileName);
  const [error, setError] = useState("");
  const save = () =>
    api
      .renameTask(task.id, name)
      .then(onClose)
      .catch((e) => setError(String(e)));
  return (
    <Dialog
      open
      onClose={onClose}
      title="Rename"
      width={420}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button look="primary" disabled={!name.trim()} onClick={save}>
            Rename
          </Button>
        </>
      }
    >
      <Field
        autoFocus
        value={name}
        onChange={(_, d) => setName(d.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            // Like the Rename button: nothing to do with an empty name (fix 2.07).
            if (name.trim()) save();
          }
        }}
      />
      {error && <span className={s.note} style={{ color: c.critical }}>{error}</span>}
    </Dialog>
  );
}
