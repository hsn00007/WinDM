// T-3 (owner, 2026-12-29): the Site grabber's files (Download all / Download picked) never show on the Downloader page;
// their progress shows here instead: one line while they download, and a failed file can be retried here.
// Parts: Animate UI's Progress (as on the welcome card), WinDM's own Button and icons, theme colors.
import { makeStyles, tokens } from "@fluentui/react-components";
import { Progress } from "@animate-ui/react/primitives/radix-ui";
import { api, formatBytes, type Task } from "./api";
import { progressOf } from "./home";
import { I } from "./icons";
import { useLiveTasks } from "./taskstore";
import { c } from "./theme";
import { Button as V2Button } from "./ui/Button";

const useStyles = makeStyles({
  line: { display: "flex", flexDirection: "column", gap: "6px", margin: "8px 16px 0", padding: "8px 12px", borderRadius: tokens.borderRadiusLarge, backgroundColor: "var(--windm-card)", border: "1px solid var(--windm-card-stroke)", flexShrink: 0, minWidth: 0 },
  top: { display: "flex", alignItems: "center", gap: "8px", minWidth: 0, minHeight: "24px" },
  text: { flex: 1, minWidth: 0, fontSize: "13px", lineHeight: "18px", color: c.text, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  failed: { color: c.text2 },
  icon: { display: "inline-flex", flexShrink: 0, color: c.text2 },
  bad: { color: tokens.colorStatusDangerForeground1 },
});

/** The grabber files of the current run: every unfinished one, and those finished since the oldest of them was added
 *  (so "3 of 12" counts the whole Download, not only what's left). Empty when nothing is left to do. */
export function grabRun(tasks: Task[]) {
  const mine = tasks.filter((t) => t.grabber);
  const open = mine.filter((t) => t.status !== "completed");
  if (!open.length) return { files: [] as Task[], running: [] as Task[], failed: [] as Task[], done: 0 };
  const since = Math.min(...open.map((t) => t.addedAt));
  const files = mine.filter((t) => t.status !== "completed" || (t.completedAt ?? 0) >= since);
  return {
    files,
    running: files.filter((t) => t.status === "queued" || t.status === "downloading" || t.status === "paused"),
    failed: files.filter((t) => t.status === "failed"),
    done: files.filter((t) => t.status === "completed").length,
  };
}

/** The progress line at the top of the Site grabber page; nothing while no grabber file is left to do. */
export function GrabProgress({ tasks }: { tasks: Task[] }) {
  const s = useStyles();
  const run = grabRun(useLiveTasks(tasks.filter((t) => t.grabber)));
  if (!run.files.length) return null;
  const n = run.files.length;
  const pct = Math.round((run.files.reduce((sum, t) => sum + (t.status === "failed" ? 0 : progressOf(t).p), 0) / n) * 100);
  const speed = run.running.reduce((sum, t) => sum + (t.status === "downloading" ? t.speed : 0), 0);
  const nf = run.failed.length;
  const failedWords = `${nf} ${nf === 1 ? "file" : "files"} failed`;
  const retry = () => run.failed.forEach((t) => void api.resume(t.id).catch(() => {}));
  // Clear: the failed files leave this line (and WinDM's list); whatever they downloaded stays on the PC.
  const clear = () => run.failed.forEach((t) => void api.remove(t.id, false).catch(() => {}));
  return (
    <div className={s.line} role="status" aria-label="Site grabber downloads">
      <div className={s.top}>
        <span className={run.running.length ? s.icon : `${s.icon} ${s.bad}`}>{run.running.length ? <I.Download size={14} /> : <I.ErrorOpen size={14} />}</span>
        <span className={s.text} title={run.failed.map((t) => t.fileName).join("\n") || undefined}>
          {run.running.length
            ? `Downloading ${n === 1 ? "1 file" : `files · ${run.done} of ${n} done`}${speed > 0 ? ` · ${formatBytes(speed)}/s` : ""}`
            : `${run.done} of ${n} ${n === 1 ? "file" : "files"} downloaded`}
          {nf > 0 && <span className={s.failed}>{` · ${failedWords}`}</span>}
        </span>
        {nf > 0 && (
          <>
            <V2Button icon={<I.Refresh size={14} />} onClick={retry}>
              Retry
            </V2Button>
            {!run.running.length && (
              <V2Button look="subtle" onClick={clear}>
                Clear
              </V2Button>
            )}
          </>
        )}
      </div>
      {run.running.length > 0 && (
        <Progress.Root value={pct} className="h-1 w-full overflow-hidden rounded-full bg-input" aria-label={`${pct}%`}>
          <Progress.Indicator className="size-full rounded-full bg-primary" style={{ transform: `translateX(-${100 - pct}%)` }} />
        </Progress.Root>
      )}
    </div>
  );
}
