// Moving downloads in or out of a queue. Taking the last files out of a running queue asks first, because it empties
// the queue and stops it (owner, FEEDBACK #170). Starting an empty queue doesn't start it and says so (#171).
import { useEffect, useState } from "react";
import { api, Queue, Task } from "./api";
import { taskStore } from "./taskstore";
import { Button } from "./ui/Button";
import { Dialog } from "./ui/Dialog";
import { notify } from "./ui/Toast";

type Ask = { name: string; moved: Task[]; answer: (ok: boolean) => void };
let open: ((a: Ask | null) => void) | null = null;

/** Put `tasks` in `queue` (null = take them out). Resolves once moved, or when the owner says Cancel. */
export async function moveToQueue(tasks: Task[], queue: string | null, queues: Queue[]): Promise<void> {
  const ids = new Set(tasks.map((t) => t.id));
  const all = taskStore.get();
  const emptied = queues.find((q) => q.running && q.id !== queue && tasks.some((t) => t.queue === q.id) && all.every((t) => t.queue !== q.id || ids.has(t.id)));
  if (emptied && open) {
    const ok = await new Promise<boolean>((answer) => open?.({ name: emptied.name, moved: tasks.filter((t) => t.queue === emptied.id), answer }));
    if (!ok) return;
  }
  await api.setTaskQueue([...ids], queue);
}

/** Start a queue; an empty one isn't started (no "Running · 0 of 0" flash). */
export async function startQueue(id: string): Promise<void> {
  const started = await api.startQueue(id);
  if (started === false) notify.info("Queue is empty", "Add downloads to it first.");
}

/** Mounted once in the main window. */
export function QueueConfirm() {
  const [ask, setAsk] = useState<Ask | null>(null);
  useEffect(() => {
    open = setAsk;
    return () => {
      open = null;
    };
  }, []);
  if (!ask) return null;
  const done = (ok: boolean) => {
    ask.answer(ok);
    setAsk(null);
  };
  return (
    <Dialog
      open
      onClose={() => done(false)}
      // Owner's decision 6 (2026-11-28, Figma 25:12648): "Empty and stop … queue?" + "Take out and stop".
      title={`Empty and stop ${ask.name}?`}
      width={440}
      footer={
        <>
          <Button onClick={() => done(false)}>Cancel</Button>
          <Button look="primary" onClick={() => done(true)}>
            Take out and stop
          </Button>
        </>
      }
    >
      {ask.moved.length === 1
        ? `${ask.moved[0].fileName} is the last file in this queue. Taking it out leaves the queue empty, so the queue stops. The download itself keeps going.`
        : `These ${ask.moved.length} downloads are the last ones in this queue. Taking them out leaves the queue empty, so the queue stops. The downloads themselves keep going.`}
    </Dialog>
  );
}
