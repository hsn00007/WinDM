// File already exists (owner, 2026-11-28, pop-ups plan part 4; Figma 25:12713): the new file's name is already in its
// folder. Rename the new file (name (1).ext) / Overwrite the old file / Skip this download; "Remember my choice" sets
// Settings → "When a file already exists". Asked in the start window when you press Start download or Download later,
// or in a window of its own for a browser download that starts with no window (kind "exists").
import { useState } from "react";
import { emit } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { makeStyles } from "@fluentui/react-components";
import { api, Existing, Settings } from "./api";
import { NameIcon } from "./fileicon";
import { Button } from "./ui/Button";
import { Grow } from "./ui/Card";
import { Checkbox, Radio, RadioGroup } from "./ui/Toggles";
import { useQuiet, WindowBody, WindowFooter } from "./ui/Window";
import { DialogRoot, DialogShell } from "./ui/Dialog";
import { c } from "./theme";

export type ExistsChoice = "rename" | "overwrite" | "skip";

/** A long name shortened in the middle, so the choice stays on one or two lines and the "(1).ext" end still shows
 *  (owner, 2026-11-29: a very long example name took 4 lines). */
function shortName(name: string, max = 48) {
  if (name.length <= max) return name;
  const tail = 18;
  return `${name.slice(0, max - tail - 1)}…${name.slice(-tail)}`;
}

const useStyles = makeStyles({
  head: { display: "flex", alignItems: "center", gap: "12px", minWidth: 0 },
  text: { flex: 1, minWidth: 0, display: "flex", flexDirection: "column", gap: "2px" },
  name: { fontSize: "14px", lineHeight: "20px", fontWeight: 600, color: c.text, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  line: { fontSize: "12px", lineHeight: "16px", color: c.text2, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  options: { display: "flex", flexDirection: "column", gap: "4px" },
});

/** The question itself; `onAnswer(null)` = Cancel. `many`: several files at once (a playlist, a page's files or SVGs;
 *  owner, 2026-11-28 late: one question for all): `found` is the first one, the answer is for every file that exists. */
export function ExistsView({ found, settings, onAnswer, many }: { found: Existing; settings: Settings; onAnswer: (choice: ExistsChoice | null) => void; many?: { count: number; total: number } }) {
  const s = useStyles();
  const quiet = useQuiet();
  const [choice, setChoice] = useState<ExistsChoice>("rename");
  const [remember, setRemember] = useState(false);
  const several = !!many && many.total > 1;
  return (
    <WindowBody role="dialog" aria-label="File already exists">
      <div className={s.head}>
        <NameIcon name={found.name} category={found.category ?? "other"} size={32} />
        <span className={s.text}>
          <span className={s.name} title={several ? undefined : found.name}>
            {several ? `${many.count} of ${many.total} files are already there` : found.name}
          </span>
          <span className={s.line} title={found.folder}>
            {several && many.count === 1 ? `${found.name} is in ${found.folder}.` : `Already in ${found.folder}.`}
          </span>
        </span>
      </div>
      <RadioGroup className={s.options} value={choice} onChange={(_, d) => setChoice(d.value as ExistsChoice)} aria-label="What to do">
        {several && many.count > 1 ? (
          <>
            <Radio value="rename" label={`Rename the new files (like ${shortName(found.renamed)})`} />
            <Radio value="overwrite" label="Overwrite the old files" />
            <Radio value="skip" label="Skip these files" />
          </>
        ) : (
          <>
            <Radio value="rename" label={`Rename the new file (${shortName(found.renamed)})`} />
            <Radio value="overwrite" label="Overwrite the old file" />
            <Radio value="skip" label={several ? "Skip this file" : "Skip this download"} />
          </>
        )}
      </RadioGroup>
      <WindowFooter>
        <Checkbox label="Remember my choice" checked={remember} onChange={(_, d) => setRemember(!!d.checked)} />
        <Grow />
        <Button look="subtle" className={quiet} onClick={() => onAnswer(null)}>
          Cancel
        </Button>
        <Button
          look="primary"
          onClick={async () => {
            if (remember) await api.setSettings({ ...settings, onFileExists: choice }).catch(() => {});
            onAnswer(choice);
          }}
        >
          Continue
        </Button>
      </WindowFooter>
    </WindowBody>
  );
}

/** For a start window: `check` looks at the name and resolves with what to do (asking first when Settings says
 *  "Ask"), or null for Cancel; `view` is the question to show instead of the window's body while it waits. */
export function useExistsCheck(settings: Settings) {
  const [asking, setAsking] = useState<{ found: Existing; answer: (c: ExistsChoice | null) => void } | null>(null);
  const check = async (a: { url: string; fileName?: string; directory?: string; except?: string }): Promise<ExistsChoice | null> =>
    decide(await api.fileExists(a.url, a.fileName, a.directory, a.except).catch(() => null));
  /** The same for a file found another way (a video's name, `api.videoTarget`). */
  const decide = async (found: Existing | null | undefined): Promise<ExistsChoice | null> => {
    if (!found) return "rename"; // the name is free: nothing to decide
    const saved = settings.onFileExists;
    // 6.15: Settings says Skip, so the window closes without a question: the main window says why.
    if (saved === "skip") emit("windm-skipped", found.name).catch(() => {});
    if (saved === "rename" || saved === "overwrite" || saved === "skip") return saved;
    return new Promise((answer) => setAsking({ found, answer }));
  };
  const view = asking && (
    <ExistsView
      found={asking.found}
      settings={settings}
      onAnswer={(choice) => {
        asking.answer(choice);
        setAsking(null);
      }}
    />
  );
  return { check, decide, view };
}

/** Several files at once (a playlist, songs of an album, a page's files or SVGs; owner, 2026-11-28 late): one
 *  question for all the files that already exist. `decide(found, total)` resolves with what to do for those files
 *  ("rename" when none exists), or null for Cancel; `view` replaces a start window's body while it asks, `dialog` is
 *  the same question as a dialog for the main window's pages. Settings › "When a file already exists" other than Ask
 *  is followed without asking. */
export function useExistsMany(settings?: Settings) {
  const [asking, setAsking] = useState<{ found: Existing[]; total: number; settings: Settings; answer: (c: ExistsChoice | null) => void } | null>(null);
  const ask = async (found: Existing[], total: number): Promise<ExistsChoice | null> => {
    if (found.length === 0) return "rename";
    // Pages without the settings at hand (SVG grabber) read them now.
    const st = settings ?? (await api.getState()).settings;
    const saved = st.onFileExists;
    if (saved === "rename" || saved === "overwrite" || saved === "skip") return saved;
    return new Promise((answer) => setAsking({ found, total, settings: st, answer }));
  };
  const decide = async (found: Existing[], total: number): Promise<ExistsChoice | null> => {
    const choice = await ask(found, total);
    // 5.17: every file is already there and is skipped: nothing happens, so the main window says why (6.15's words).
    if (choice === "skip" && found.length > 0 && found.length >= total) {
      if (total === 1) emit("windm-skipped", found[0].name).catch(() => {});
      else emit("windm-skipped-many", total).catch(() => {});
    }
    return choice;
  };
  const question = asking && (
    <ExistsView
      found={asking.found[0]}
      settings={asking.settings}
      many={{ count: asking.found.length, total: asking.total }}
      onAnswer={(choice) => {
        asking.answer(choice);
        setAsking(null);
      }}
    />
  );
  const dialog = (
    <DialogRoot open={!!asking} onOpenChange={(o) => !o && asking && (asking.answer(null), setAsking(null))}>
      <DialogShell className="gap-0 p-0 sm:max-w-none" style={{ width: "min(500px, calc(100vw - 48px))", maxWidth: "none" }} aria-label="File already exists" showCloseButton={false}>
        {/* Kept to the dialog's width, so a long folder ends in "…" instead of running past the edge. */}
        <div style={{ minWidth: 0, overflow: "hidden" }}>{question}</div>
      </DialogShell>
    </DialogRoot>
  );
  return { decide, view: question, dialog };
}

/** The window of its own, for a browser download that starts with no window (kind "exists"). */
export function ExistsWindow({ id, found, settings }: { id: string; found: Existing; settings: Settings }) {
  return (
    <ExistsView
      found={found}
      settings={settings}
      onAnswer={async (choice) => {
        await api.answerExists(id, choice ?? "skip").catch(() => {});
        getCurrentWindow().destroy();
      }}
    />
  );
}
