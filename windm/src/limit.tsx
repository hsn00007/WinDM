// "Download limit reached" (owner, 2026-11-28, docs/plans/limit-dialog.md; the owner's final mock-up, in the File
// already exists style): a download was added while "Downloads at the same time" is full. It waits in the list and
// starts by itself when one finishes; this window only says so. Cancel closes it; Change download limit opens Settings
// at Speed. The list of what is running is live.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { makeStyles } from "@fluentui/react-components";
import { api, AppState, Task } from "./api";
import { FileIcon } from "./fileicon";
import { Button } from "./ui/Button";
import { Grow } from "./ui/Card";
import { useQuiet, WindowBody, WindowFooter } from "./ui/Window";
import { c } from "./theme";

const useStyles = makeStyles({
  head: { display: "flex", alignItems: "center", gap: "12px", minWidth: 0 },
  text: { flex: 1, minWidth: 0, display: "flex", flexDirection: "column", gap: "2px" },
  title: { fontSize: "14px", lineHeight: "20px", fontWeight: 600, color: c.text },
  line: { fontSize: "12px", lineHeight: "16px", color: c.text2, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  // The rounded box listing what is running (the details card's look, ui/Window.tsx).
  list: { display: "flex", flexDirection: "column", padding: "4px 12px", borderRadius: "10px", backgroundColor: c.field },
  row: { display: "flex", alignItems: "center", gap: "8px", minHeight: "32px", fontSize: "13px", lineHeight: "18px" },
  name: { flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", color: c.text },
  where: { flexShrink: 0, color: c.text2, fontVariantNumeric: "tabular-nums" },
});

/** What "Downloads at the same time" counts: running downloads that aren't in a running queue (engine
 *  `busy_outside_queues`). */
export function runningOutsideQueues(state: AppState): Task[] {
  const running = new Set(state.queues.filter((q) => q.running).map((q) => q.id));
  return state.tasks.filter((t) => t.status === "downloading" && !(t.queue && running.has(t.queue)));
}

export function LimitWindow({ taskId, state }: { taskId: string; state: AppState }) {
  const s = useStyles();
  const quiet = useQuiet();
  const task = state.tasks.find((t) => t.id === taskId);
  const running = runningOutsideQueues(state);
  const limit = state.settings.maxConcurrent;
  const close = () => getCurrentWindow().destroy();
  return (
    <WindowBody role="dialog" aria-label="Download limit reached">
      <div className={s.head}>
        {task && <FileIcon task={task} size={32} />}
        <span className={s.text}>
          <span className={s.title}>
            {running.length} {running.length === 1 ? "download is" : "downloads are"} already running
          </span>
          <span className={s.line} title={task?.fileName}>
            {task?.fileName ?? "The new download"} can't start: your limit is {limit} at the same time.
          </span>
        </span>
      </div>
      {running.length > 0 && (
        <div className={s.list} aria-label="Running now">
          {running.map((t) => (
            <div key={t.id} className={s.row}>
              <FileIcon task={t} size={20} />
              <span className={s.name} title={t.fileName}>
                {t.fileName}
              </span>
              <span className={s.where}>
                {t.kind === "torrent" ? "Torrents" : "Downloader"}
                {t.total ? ` · ${Math.floor((t.downloaded / t.total) * 100)}%` : ""}
              </span>
            </div>
          ))}
        </div>
      )}
      <WindowFooter>
        <Grow />
        <Button look="subtle" className={quiet} onClick={close}>
          Cancel
        </Button>
        <Button
          look="primary"
          onClick={async () => {
            await api.openSettingsPage("speed").catch(() => {});
            close();
          }}
        >
          Change download limit
        </Button>
      </WindowFooter>
    </WindowBody>
  );
}
