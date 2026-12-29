// Scheduler (owner's Figma "Scheduler (#169)", 45-14694, in the Settings look; before: "§5 Scheduler", 175034-9807):
// the queues on the left (icon, name, status pill + line, start / stop button), the picked queue on the right: name,
// status, Start now · Stop · Delete queue, then Schedule / Files in the queue. Same settings as v1.5:
// start / stop times, days, files at the same time, repeat, and what to do when the queue finishes.
import { moveToQueue, startQueue } from "./queuemove";
import { useEffect, useRef, useState } from "react";
import { makeStyles, tokens } from "@fluentui/react-components";
import { Switch } from "./ui/Toggles";
import { api, AppState, formatBytes, MAIN_QUEUE, Queue, Task } from "./api";
import { FileIcon } from "./fileicon";
import { ProgressCell } from "./home";
import { useLiveTask } from "./taskstore";
import { TimeField, time12 } from "./ui/Field";
import { I } from "./icons";
import { c } from "./theme";
import { Button } from "./ui/Button";
import { Field, NumberField, numberText, Option, Select } from "./ui/Field";
import { Group, Pane, Row } from "./ui/Pane";
import { Switcher } from "./ui/Switcher";
import { Dialog } from "./ui/Dialog";
import { Highlight, HighlightItem } from "@animate-ui/react/primitives/effects/highlight";
import { ToggleGroup, ToggleGroupItem } from "@/components/animate-ui/ui/toggle-group";
import { CutText, StatusLabel } from "./ui/Table";

// Owner's Figma (v1.9.9 test #7): queue rows 8 / 10 / 6 padding, 6 px corners, picked = white 9 %; name 13 px; a status
// pill + an 11 px line; a 200 px name field; section titles 12 px semibold; day buttons 40 × 28.
const useStyles = makeStyles({
  queue: {
    position: "relative",
    display: "flex",
    alignItems: "center",
    gap: "10px",
    padding: "8px 6px 8px 10px",
    borderRadius: "6px",
    cursor: "default",
    ":hover": { backgroundColor: c.hover },
  },
  // The page lays its parts out in a column, which stretched the switcher across the whole page (owner, 2026-11-28).
  tabs: { alignSelf: "flex-start" },
  qHighlight: { inset: 0, backgroundColor: c.selected, borderRadius: "6px" },
  qText: { flex: 1, minWidth: 0, display: "flex", flexDirection: "column", gap: "4px" },
  qName: { fontSize: "13px", lineHeight: "18px", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  qState: { display: "flex", alignItems: "center", gap: "6px", minWidth: 0, overflow: "hidden" },
  qLine: { fontSize: "11px", lineHeight: "14px", color: c.text2, whiteSpace: "nowrap", overflow: "hidden", textOverflow: "ellipsis" },
  add: { display: "flex", alignItems: "center", gap: "6px", height: "28px", padding: "0 10px", borderRadius: "8px", fontSize: "14px", lineHeight: "20px", color: c.text, cursor: "default", ":hover": { backgroundColor: c.hover } },
  // One row always (S-29, owner 2026-12-27): the buttons keep their size at the right end, so a longer status ("Running
  // · 3 left") never moves Delete queue; when the room runs out the name box and the status get narrower and the
  // status's words end in "…". Before, the row wrapped and Delete queue dropped to a second row.
  head: { display: "flex", alignItems: "center", gap: "8px", flexWrap: "nowrap", minWidth: 0, "& > button": { flexShrink: 0 } },
  statusSlot: { display: "flex", flex: "0 1 auto", minWidth: 0 },
  grow: { flex: 1 },
  // 7.10 / 7.11: why a change was refused.
  problem: { fontSize: "12px", lineHeight: "16px", color: c.critical },
  section: { display: "block", fontSize: "12px", lineHeight: "16px", fontWeight: tokens.fontWeightSemibold, color: c.text2 },
  file: { display: "flex", alignItems: "center", gap: "10px", minHeight: "40px", borderBottom: `1px solid ${c.divider}` },
  fileText: { flex: 1, minWidth: 0, display: "flex", flexDirection: "column" },
  ell: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", fontSize: "13px", lineHeight: "18px" },
  dim: { fontSize: "12px", lineHeight: "16px", color: c.text3 },
  empty: { padding: "32px 0", textAlign: "center", color: c.text2, fontSize: "13px" },
});

// Day buttons (Figma "Day toggle"): Animate UI's toggle group item, 28 px high, 40 px wide, 8 px corners, 13 px medium;
// picked days filled with the accent in every theme (Custom too) instead of the base's grey. The accent border keeps
// picked days apart: Animate UI's highlight joins neighbouring picked items into one band unless they have a visible
// border (@animate-ui/react internal/controls/highlight.js, linkOf).
const DAY_LOOK =
  "h-7 w-10 min-w-10 px-2 rounded-lg text-[13px] font-medium shadow-none border-(--windm-control-stroke2) data-[state=on]:border-(--windm-accent) data-[state=on]:bg-(--windm-accent) data-[state=on]:text-(--windm-accent-text) data-[state=on]:hover:bg-(--windm-accent)/90";

const onDoneLabels: Record<Queue["onDone"], string> = {
  nothing: "Do nothing",
  exit: "Close WinDM",
  sleep: "Put the PC to sleep",
  shutdown: "Shut down the PC",
};

// Monday-first short day names in the user's language (1 Jan 2024 was a Monday).
const dayNames = Array.from({ length: 7 }, (_, d) => new Date(2024, 0, 1 + d).toLocaleDateString(undefined, { weekday: "short" }));
// 12-hour with AM / PM everywhere (owner, v1.9.9 test #4).
const clock = (ms: number) => {
  const d = new Date(ms);
  return time12(`${d.getHours()}:${d.getMinutes()}`);
};
/** A typed number rounded and kept to its box's limits, like the arrows (7.09: 9999 minutes was taken, 50 at the same
 *  time showed until the list reloaded). */
const keepIn = (min: number, max: number, v: number) => Math.min(max, Math.max(min, Math.round(v)));
/** A file's size, live: it becomes known while the file downloads (S-31). */
function LiveSize({ task }: { task: Task }) {
  const t = useLiveTask(task);
  return <>{t.total ? formatBytes(t.total) : "Size not known yet"}</>;
}
/** When the queue starts next (a repeat first), or null when it isn't scheduled. */
const nextStart = (q: Queue) => (q.nextRun ? clock(q.nextRun) : q.startEnabled ? time12(q.startTime) : null);

/** The picked queue's status label: "Running · 2 left" (owner, 2026-11-29, docs/WORDING.md), "Repeats at 3:15 PM",
 *  "Starts at 2:00 AM", "Stopped". */
function statusOf(q: Queue, done: number, total: number) {
  if (q.running) return `Running · ${total - done} left`;
  if (q.nextRun) return `Repeats at ${clock(q.nextRun)}`;
  if (q.startEnabled) return `Starts at ${time12(q.startTime)}`;
  return "Stopped";
}

export function SchedulerPopup({ state, refresh, onClose, initialQueue, startNew }: { state: AppState; refresh: () => void; onClose: () => void; initialQueue?: string; startNew?: boolean }) {
  const s = useStyles();
  const queues = state.queues;
  const [selectedId, setSelectedId] = useState(initialQueue ?? MAIN_QUEUE);
  const [tab, setTab] = useState<"schedule" | "files">("schedule");
  const [deleting, setDeleting] = useState(false);
  // Part B (row 19 note): the queue picked "minutes" for. The unit comes from the number (120 = 2 hours), so switching
  // 2 hours to minutes saved 119 to stay in minutes; it keeps 120 now and shows minutes while this stays set.
  const [minutesFor, setMinutesFor] = useState<string | null>(null);
  const q = queues.find((x) => x.id === selectedId) ?? queues[0];
  const [name, setName] = useState(q?.name ?? "");
  useEffect(() => setName(q?.name ?? ""), [q?.id, q?.name]);
  // A new queue, made by the Scheduler's "New queue" and by the sidebar's "+ New queue" (S-28: the sidebar only opened
  // the Scheduler on the Main queue). Once per opening, also when React runs the effect twice.
  async function addQueue() {
    if (!q) return;
    // The first free "Queue N" (owner, 2026-11-28: after a queue was deleted, a new one got an existing name).
    let n = 1;
    while (queues.some((x) => x.name.trim().toLowerCase() === `queue ${n}`)) n++; // compared as the engine does (7.11)
    const created = await api.putQueue({ ...q, id: "", name: `Queue ${n}`, running: false, nextRun: null, startEnabled: false, stopEnabled: false, repeatEnabled: false, onDone: "nothing" });
    refresh();
    setSelectedId(created.id);
  }
  const madeNew = useRef(false);
  useEffect(() => {
    if (!startNew || madeNew.current) return;
    madeNew.current = true;
    addQueue();
  }, []);

  // Why the last change was refused (7.10 equal times, 7.11 a taken name); the engine decides, the fields keep the
  // queue's saved values.
  const [problem, setProblem] = useState("");
  useEffect(() => setProblem(""), [q?.id]);
  if (!q) return null;
  const save = async (change: Partial<Queue>) => {
    try {
      await api.putQueue({ ...q, ...change });
      setProblem("");
    } catch (e) {
      setProblem(String(e));
      if (change.name !== undefined) setName(q.name); // the field goes back to the name kept
    }
    refresh();
  };
  const files = state.tasks.filter((t) => t.queue === q.id);
  const repeatHours = minutesFor !== q.id && q.repeatMinutes % 60 === 0 && q.repeatMinutes >= 60;
  const sw = (on: boolean, change: (v: boolean) => Partial<Queue>) => <Switch label={on ? "On" : "Off"} labelPosition="after" checked={on} onChange={(_, d) => save(change(d.checked))} />;

  // The picked queue's background slides from queue to queue: Animate UI's Highlight, as in their sidebar (owner,
  // v1.9.2 phase 3).
  const nav = (
    <>
      <Highlight controlledItems value={q.id} className={s.qHighlight}>
      {queues.map((x) => {
        const inQueue = state.tasks.filter((t) => t.queue === x.id);
        const done = inQueue.filter((t) => t.status === "completed").length;
        const start = nextStart(x);
        const count = `${inQueue.length} ${inQueue.length === 1 ? "file" : "files"}`;
        return (
          <HighlightItem key={x.id} value={x.id}>
          <div
            role="button"
            tabIndex={0}
            aria-current={x.id === q.id}
            className={s.queue}
            onClick={() => setSelectedId(x.id)}
            onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && setSelectedId(x.id)}
          >
            <I.QueueList size={16} />
            <span className={s.qText}>
              <span className={s.qName}>{x.name}</span>
              <span className={s.qState}>
                <StatusLabel tone={x.running ? "accent" : "neutral"}>{x.running ? "Running" : start ? "Scheduled" : "Stopped"}</StatusLabel>
                <span className={s.qLine}>{x.running ? `${inQueue.length - done} left` : count}</span>
              </span>
              {/* 7.13 (owner, 2026-12-27): the time on a small line of its own, so "11:00 PM · 12 files" is never cut. */}
              {!x.running && start && <span className={s.qLine}>{start}</span>}
            </span>
            <Button
              look="icon"
              label={x.running ? "Stop this queue" : "Start this queue now"}
              icon={x.running ? <I.Stop size={16} /> : <I.Play size={16} />}
              onClick={(e) => {
                e.stopPropagation();
                (x.running ? api.stopQueue(x.id) : startQueue(x.id)).then(refresh);
              }}
            />
          </div>
          </HighlightItem>
        );
      })}
      </Highlight>
      <div
        role="button"
        tabIndex={0}
        className={s.add}
        onClick={addQueue}
        // 7.08: Enter or Space presses it, like the queue rows above (it had no key handler).
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            addQueue();
          }
        }}
      >
        <I.Add size={16} />
        New queue
      </div>
    </>
  );

  return (
    <Pane title="Scheduler" onClose={onClose} nav={nav} listName="queues" look="scheduler">
      <div className={s.head}>
        <Field style={{ flex: "100 1 140px", maxWidth: 200, minWidth: 0 }} value={name} aria-label="Queue name" onChange={(_, d) => setName(d.value)} onBlur={() => {
            // An emptied name isn't saved: the field shows the name kept again (7.06: it stayed blank).
            if (!name.trim()) setName(q.name);
            else if (name.trim() !== q.name) save({ name: name.trim() });
          }} onKeyDown={(e) => e.key === "Enter" && (e.currentTarget as HTMLInputElement).blur()} />
        <span className={s.statusSlot}>
          <StatusLabel shrink tone={q.running ? "accent" : "neutral"}>{statusOf(q, files.filter((t) => t.status === "completed").length, files.length)}</StatusLabel>
        </span>
        <span className={s.grow} />
        <Button icon={<I.Play size={16} />} disabled={q.running} onClick={() => startQueue(q.id).then(refresh)}>
          Start now
        </Button>
        <Button icon={<I.Stop size={16} />} disabled={!q.running && !q.nextRun} onClick={() => api.stopQueue(q.id).then(refresh)}>
          Stop
        </Button>
        {/* Owner (V2_UI_CHANGES §5; kept after Stop in the v1.9.9 test): Delete queue; the main queue can't be deleted.
            Its downloads stay in the list. */}
        {q.id !== MAIN_QUEUE && (
          <Button
            icon={<I.Delete size={16} />}
            onClick={() => setDeleting(true)}
          >
            Delete queue
          </Button>
        )}
        {/* Owner (2026-11-28, Figma 89:20471): Delete queue asks first. */}
        <Dialog
          open={deleting}
          onClose={() => setDeleting(false)}
          title={`Delete ${q.name}?`}
          width={440}
          footer={
            <>
              <Button onClick={() => setDeleting(false)}>Cancel</Button>
              <Button
                look="primary"
                onClick={async () => {
                  setDeleting(false);
                  await api.deleteQueue(q.id);
                  setSelectedId(MAIN_QUEUE);
                  refresh();
                }}
              >
                Delete queue
              </Button>
            </>
          }
        >
          {files.length === 0
            ? "It has no downloads in it."
            : `${files.length === 1 ? "Its download stays in your list and just leaves" : `Its ${files.length} downloads stay in your list and just leave`} the queue. Downloads that are running keep going.`}
        </Dialog>
      </div>
      {problem && (
        <span className={s.problem} role="alert">
          {problem}
        </span>
      )}
      <Switcher
        className={s.tabs}
        label="Queue"
        value={tab}
        onChange={setTab}
        items={[
          { value: "schedule", label: "Schedule" },
          { value: "files", label: `Files in the queue (${files.length})` },
        ]}
      />

      {tab === "schedule" ? (
        <>
          <span className={s.section}>When</span>
          <Group>
            <Row title="Start the queue at" desc="On the days below. WinDM must be running (the tray is fine).">
              <TimeField label="Start time" value={q.startTime} onChange={(v) => save({ startTime: v })} />
              {sw(q.startEnabled, (v) => ({ startEnabled: v }))}
            </Row>
            <Row title="Stop the queue at" desc="Running downloads in this queue pause and continue next time.">
              <TimeField label="Stop time" value={q.stopTime} onChange={(v) => save({ stopTime: v })} />
              {sw(q.stopEnabled, (v) => ({ stopEnabled: v }))}
            </Row>
            <Row title="Days" desc={q.days.length === 7 ? "Every day" : q.days.length === 0 ? "No days picked: the schedule won't run" : "Only on the picked days"}>
              {/* Animate UI's toggle group, several days can be on (owner, v1.9.2 phase 3). */}
              <ToggleGroup
                type="multiple"
                variant="outline"
                size="sm"
                spacing={1}
                aria-label="Days"
                className="flex-wrap justify-end"
                value={q.days.map(String)}
                onValueChange={(v: string[]) => save({ days: v.map(Number).sort((a, b) => a - b) })}
              >
                {dayNames.map((label, d) => (
                  <ToggleGroupItem key={d} value={String(d)} className={DAY_LOOK} data-cuelume-toggle="">
                    {label}
                  </ToggleGroupItem>
                ))}
              </ToggleGroup>
            </Row>
          </Group>
          <span className={s.section}>How</span>
          <Group>
            <Row title="Downloads at the same time" desc="How many downloads of this queue run together">
              <NumberField style={{ width: 96 }} value={q.maxConcurrent} min={1} max={10} onChange={(_, d) => save({ maxConcurrent: keepIn(1, 10, d.value ?? (numberText(d.displayValue) || q.maxConcurrent)) })} />
            </Row>
            <Row title="Repeat" desc="Starts again this long after it finishes; changed files download again">
              <NumberField
                style={{ width: 96 }}
                value={repeatHours ? q.repeatMinutes / 60 : q.repeatMinutes}
                min={1}
                max={repeatHours ? 168 : 1440}
                onChange={(_, d) => {
                  const v = d.value ?? (numberText(d.displayValue) || (repeatHours ? q.repeatMinutes / 60 : q.repeatMinutes));
                  save({ repeatMinutes: repeatHours ? keepIn(1, 168 * 60, v * 60) : keepIn(1, 1440, v) }); // whole minutes (fix 17), 1.5 hours = 90
                }}
              />
              <Select
                style={{ width: 100 }}
                value={repeatHours ? "hours" : "minutes"}
                selectedOptions={[repeatHours ? "hours" : "minutes"]}
                onOptionSelect={(_, d) => {
                  if (d.optionValue === "hours" && !repeatHours) {
                    setMinutesFor(null);
                    save({ repeatMinutes: Math.max(1, Math.round(q.repeatMinutes / 60)) * 60 });
                  }
                  if (d.optionValue === "minutes" && repeatHours) {
                    setMinutesFor(q.id);
                    save({ repeatMinutes: Math.min(1440, q.repeatMinutes) });
                  }
                }}
              >
                <Option value="minutes">minutes</Option>
                <Option value="hours">hours</Option>
              </Select>
              {sw(q.repeatEnabled, (v) => ({ repeatEnabled: v }))}
            </Row>
            <Row title="When the queue finishes" desc={q.repeatEnabled ? "Not used while Repeat is on" : "You get 60 seconds to cancel"}>
              <Select style={{ width: 160 }} value={onDoneLabels[q.onDone]} selectedOptions={[q.onDone]} onOptionSelect={(_, d) => save({ onDone: (d.optionValue as Queue["onDone"]) ?? "nothing" })}>
                {Object.entries(onDoneLabels).map(([id, label]) => (
                  <Option key={id} value={id}>
                    {label}
                  </Option>
                ))}
              </Select>
            </Row>
          </Group>
        </>
      ) : files.length === 0 ? (
        <div className={s.empty}>No files yet. Use "Download later" in Add download, or select downloads and use Add to queue.</div>
      ) : (
        <div>
          {files.map((t: Task, i) => (
            <div key={t.id} className={s.file}>
              <span className={s.dim} style={{ width: 18, textAlign: "right" }}>
                {i + 1}
              </span>
              <FileIcon task={t} size={16} />
              <div className={s.fileText}>
                <CutText full={t.fileName} className={s.ell} />
                <span className={s.dim}><LiveSize task={t} /></span>
              </div>
              <ProgressCell task={t} />
              <Button look="icon" label="Move up" icon={<span style={{ display: "flex", transform: "rotate(180deg)" }}><I.ChevronDown size={12} /></span>} disabled={i === 0} onClick={() => api.moveTask(t.id, -1).then(refresh)} />
              <Button look="icon" label="Move down" icon={<I.ChevronDown size={12} />} disabled={i === files.length - 1} onClick={() => api.moveTask(t.id, 1).then(refresh)} />
              <Button look="icon" label="Take out of this queue" icon={<I.Close size={14} />} onClick={() => moveToQueue([t], null, queues).then(refresh)} />
            </div>
          ))}
        </div>
      )}
    </Pane>
  );
}
