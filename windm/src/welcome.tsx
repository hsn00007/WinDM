// Q-9 (owner, 2026-12-28, NEXT_CHANGES §23): the first-start card on the empty Downloader page of a new install.
// Connect your browser (Chrome / Edge / Brave, Firefox; "How to add it" steps), and the video tools WinDM fetches by
// itself right after install (engine: the hourly tools loop's first round), with their progress. It goes once a browser
// is connected and the tools are ready (then stays until the first download or the next start), or on "Don't show this
// again". Parts: WinDM's own Group look / Button / icons and colors; Animate UI's Accordion and Progress (radix-ui
// primitives as on https://animate-ui.com/docs/primitives/radix-ui/accordion and .../progress).
import { makeStyles } from "@fluentui/react-components";
import { Accordion, Progress } from "@animate-ui/react/primitives/radix-ui";
import { HugeiconsIcon } from "@hugeicons/react";
import { BrowserIcon, ChromeIcon } from "@hugeicons/core-free-icons";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, formatBytes, type ToolsStatus } from "./api";
import { Button } from "./ui/Button";
import { I } from "./icons";
import { c } from "./theme";
import { IS_LINUX } from "./platform";

const useStyles = makeStyles({
  wrap: { width: "100%", maxWidth: "520px", margin: "0 auto", display: "flex", flexDirection: "column", gap: "24px", textAlign: "left", color: c.text },
  head: { display: "flex", flexDirection: "column", alignItems: "center", gap: "4px", textAlign: "center" },
  title: { fontSize: "20px", lineHeight: "28px", fontWeight: 600 },
  lead: { fontSize: "13px", lineHeight: "18px", color: c.text2 },
  part: { display: "flex", flexDirection: "column", gap: "8px" },
  partTitle: { fontSize: "14px", lineHeight: "20px", fontWeight: 600, paddingLeft: "2px" },
  group: { backgroundColor: c.card, border: `1px solid ${c.strokeCard}`, borderRadius: "8px", padding: "0 16px" },
  item: { borderBottom: `1px solid ${c.divider}`, ":last-child": { borderBottomStyle: "none" } },
  row: { display: "flex", alignItems: "center", gap: "12px", padding: "12px 0 6px" },
  rowDone: { paddingBottom: "12px" },
  icon: { width: "32px", height: "32px", borderRadius: "8px", backgroundColor: c.hover, display: "grid", placeItems: "center", flexShrink: 0, color: c.text },
  text: { display: "flex", flexDirection: "column", flex: 1, minWidth: 0 },
  name: { fontSize: "13px", lineHeight: "18px" },
  desc: { fontSize: "12px", lineHeight: "16px", color: c.text2 },
  ok: { display: "inline-flex", alignItems: "center", gap: "6px", fontSize: "12px", color: c.success },
  bad: { fontSize: "12px", lineHeight: "16px", color: c.critical },
  steps: { margin: 0, padding: "0 0 14px 62px", display: "flex", flexDirection: "column", gap: "6px", fontSize: "12px", lineHeight: "16px", color: c.text2 },
  key: { color: c.text },
  howto: { color: c.text2, fontSize: "12px", "& .fui-Button__icon": { transitionProperty: "transform", transitionDuration: "200ms" }, "&[data-state='open'] .fui-Button__icon": { transform: "rotate(180deg)" } },
  ready: { padding: "14px 0", display: "flex", flexDirection: "column", gap: "10px" },
  readyTop: { display: "flex", alignItems: "center", gap: "8px", minHeight: "28px" },
  readyName: { fontSize: "13px", lineHeight: "18px", flex: 1 },
  readyLeft: { fontSize: "12px", color: c.text2 },
  tools: { display: "grid", gridTemplateColumns: "repeat(3, minmax(0, 1fr))", gap: "8px" },
  tool: { display: "flex", flexDirection: "column", gap: "2px", padding: "8px 10px", borderRadius: "6px", backgroundColor: c.hover },
  toolName: { fontSize: "12px", lineHeight: "16px", display: "flex", alignItems: "center", gap: "6px" },
  toolSize: { fontSize: "11px", lineHeight: "14px", color: c.text3 },
  foot: { display: "flex", alignItems: "center", gap: "8px", fontSize: "12px", lineHeight: "16px", color: c.text2, paddingLeft: "2px" },
});

export type Tool = { id: string; name: string; what: string; done: number; total: number; state: "wait" | "get" | "done" };
export type WelcomeProps = {
  chromium: string | null;
  firefox: boolean;
  tools: Tool[];
  timeLeft: string | null;
  /** The last fetch failed ("Couldn't get the video tools" + Try again). */
  failed: boolean;
  /** Nothing is being fetched now and tools are missing: offer to get them. */
  idle: boolean;
  notes?: { chromium?: string; firefox?: string };
  onAddChromium: () => void;
  onAddFirefox: () => void;
  onGetTools: () => void;
  onHide: () => void;
};

function Browser({ icon, name, desc, connected, note, steps, value, onAdd }: { icon: unknown; name: string; desc: string; connected: string | null; note?: string; steps: ReactNode[]; value: string; onAdd: () => void }) {
  const s = useStyles();
  return (
    <Accordion.Item value={value} className={s.item}>
      <div className={connected ? `${s.row} ${s.rowDone}` : s.row}>
        <span className={s.icon}>
          <HugeiconsIcon icon={icon as never} size={18} strokeWidth={1.6} />
        </span>
        <div className={s.text}>
          <span className={s.name}>{name}</span>
          {connected ? (
            <span className={s.ok}>
              <I.Done size={14} /> {connected}
            </span>
          ) : note ? (
            <span className={s.bad}>{note}</span>
          ) : (
            <span className={s.desc}>{desc}</span>
          )}
        </div>
        {!connected && (
          <Button look="primary" onClick={onAdd}>
            Add
          </Button>
        )}
      </div>
      {!connected && (
        <>
          <Accordion.Header className="m-0 pb-2 pl-[38px]">
            <Accordion.Trigger asChild>
              <Button look="subtle" size="small" className={s.howto} icon={<I.ChevronDown size={10} />} iconPosition="after">
                How to add it
              </Button>
            </Accordion.Trigger>
          </Accordion.Header>
          <Accordion.Content className="overflow-hidden">
            <ol className={s.steps}>
              {steps.map((x, i) => (
                <li key={i}>{x}</li>
              ))}
            </ol>
          </Accordion.Content>
        </>
      )}
    </Accordion.Item>
  );
}

/** The card itself, from plain values (also drawn by the design preview). */
export function Welcome(p: WelcomeProps) {
  const s = useStyles();
  const total = p.tools.reduce((a, t) => a + t.total, 0);
  const done = p.tools.reduce((a, t) => a + (t.state === "done" ? t.total : t.done), 0);
  const pct = total ? Math.min(100, Math.round((done / total) * 100)) : 0;
  const allDone = p.tools.every((t) => t.state === "done");
  const connected = !!(p.chromium || p.firefox);
  const getting = p.tools.find((t) => t.state === "get");
  return (
    <div className={s.wrap}>
      <div className={s.head}>
        <span className={s.title}>Welcome to WinDM</span>
        <span className={s.lead}>{allDone && connected ? "You're ready. Paste a link or download from your browser." : "Two quick steps and you're ready."}</span>
      </div>

      <div className={s.part}>
        <span className={s.partTitle}>Connect your browser</span>
        <Accordion.Root type="single" collapsible defaultValue={connected ? undefined : "chromium"} className={s.group}>
          <Browser
            value="chromium"
            icon={ChromeIcon}
            name="Chrome, Edge, Brave"
            desc="And other Chromium browsers"
            connected={p.chromium ? `Connected in ${p.chromium}` : null}
            note={p.notes?.chromium}
            onAdd={p.onAddChromium}
            steps={[
              <>Press <span className={s.key}>Add</span>. WinDM opens the add-on's folder.</>,
              <>In your browser, open <span className={s.key}>Extensions</span> and turn on <span className={s.key}>Developer mode</span>.</>,
              <>Press <span className={s.key}>Load unpacked</span> and pick that folder.</>,
            ]}
          />
          <Browser
            value="firefox"
            icon={BrowserIcon}
            name="Firefox"
            desc="One click, Firefox asks you to add it"
            connected={p.firefox ? "Connected in Firefox" : null}
            note={p.notes?.firefox}
            onAdd={p.onAddFirefox}
            steps={[
              <>Press <span className={s.key}>Add</span>. Firefox opens.</>,
              <>Firefox asks to add WinDM. Press <span className={s.key}>Add</span> there too.</>,
            ]}
          />
        </Accordion.Root>
      </div>

      <div className={s.part}>
        <span className={s.partTitle}>{allDone ? "Your PC is ready" : "Getting your PC ready"}</span>
        <div className={s.group}>
          <div className={s.ready}>
            <div className={s.readyTop}>
              <span className={s.readyName}>
                {allDone ? "Video tools installed" : p.failed ? "Couldn't get the video tools" : `Video tools · ${formatBytes(done)} of about ${formatBytes(total)}`}
              </span>
              {allDone ? (
                <span className={s.ok}>
                  <I.Done size={14} /> Done
                </span>
              ) : p.failed || p.idle ? (
                <Button onClick={p.onGetTools}>{p.failed ? "Try again" : "Get them now"}</Button>
              ) : (
                <span className={s.readyLeft}>{p.timeLeft ?? (getting ? "Starting…" : "Waiting…")}</span>
              )}
            </div>
            <Progress.Root value={pct} className="h-1 w-full overflow-hidden rounded-full bg-input">
              <Progress.Indicator className="size-full rounded-full bg-primary" style={{ transform: `translateX(-${100 - pct}%)` }} />
            </Progress.Root>
            <div className={s.tools}>
              {p.tools.map((t) => (
                <div key={t.id} className={s.tool}>
                  <span className={s.toolName}>
                    {t.state === "done" && (
                      <span style={{ color: c.success, display: "inline-flex" }}>
                        <I.Done size={12} />
                      </span>
                    )}
                    {t.name}
                  </span>
                  <span className={s.toolSize}>
                    {t.state === "done" ? t.what : t.state === "get" ? `${formatBytes(t.done)} of ${formatBytes(t.total)}` : `Waiting · about ${formatBytes(t.total)}`}
                  </span>
                </div>
              ))}
            </div>
          </div>
        </div>
        <div className={s.foot}>
          <span style={{ flex: 1 }}>{allDone ? "Videos from YouTube, Instagram, X and other sites work now." : "Normal files download right away. Videos start when this is done."}</span>
          <Button look="subtle" size="small" className={s.howto} onClick={p.onHide}>
            Don't show this again
          </Button>
        </div>
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- the live card

const MB = 1048576;
/** Each tool's download size, measured on GitHub on 2026-12-28 (yt-dlp, FFmpeg-Builds, Deno releases); used until a
 *  fetch starts and says its own size. */
const SIZE: Record<string, number> = IS_LINUX ? { "yt-dlp": 39 * MB, ffmpeg: 62 * MB, deno: 41 * MB } : { "yt-dlp": 22 * MB, ffmpeg: 198 * MB, deno: 42 * MB };
const TOOLS = [
  { id: "yt-dlp", name: "yt-dlp", what: "Videos and music", have: (t?: ToolsStatus) => !!t?.ytDlp },
  { id: "ffmpeg", name: "FFmpeg", what: "Joins video and sound", have: (t?: ToolsStatus) => !!t?.ffmpeg },
  { id: "deno", name: "Deno", what: "Helps with YouTube", have: (t?: ToolsStatus) => !!t?.deno },
];
const SEEN = "windm-welcome-browsers";
const present = (t?: ToolsStatus) => TOOLS.filter((x) => x.have(t)).map((x) => x.id);

/** "about 2 min left" from bytes left and a speed in bytes a second; null while the speed isn't known. */
export function leftText(bytes: number, speed: number) {
  if (!(speed > 0) || bytes <= 0) return null;
  const s = bytes / speed;
  return s < 60 ? "less than a minute left" : `about ${Math.round(s / 60)} min left`;
}

export function WelcomeCard({ tools, onReady, onHide }: { tools?: ToolsStatus; onReady: () => void; onHide: () => void }) {
  // Tools: present at the start, fetched while the card shows (tools-progress), or the current one with its bytes.
  const [have, setHave] = useState<Set<string>>(() => new Set(present(tools)));
  const [cur, setCur] = useState<{ id: string; done: number; total: number | null } | null>(null);
  const [failed, setFailed] = useState(false);
  const [lastEvent, setLastEvent] = useState(() => Date.now());
  const [now, setNow] = useState(() => Date.now());
  const speed = useRef<{ id: string; at: number; done: number; bps: number }>({ id: "", at: 0, done: 0, bps: 0 });
  useEffect(() => setHave((h) => new Set([...h, ...present(tools)])), [tools]);
  useEffect(() => {
    const un = listen<[string, number, number | null]>("tools-progress", (e) => {
      const [id, done, total] = e.payload;
      setLastEvent(Date.now());
      if (id === "failed") {
        setFailed(true);
        setCur(null);
        return;
      }
      setFailed(false);
      if (id === "") {
        setCur(null);
        api.getState().then((st) => setHave(new Set(present(st.tools))), () => {});
        return;
      }
      // The speed for "about N min left": bytes over the last half second or more, smoothed.
      const sp = speed.current;
      const t = Date.now();
      if (sp.id === id && t - sp.at >= 500) {
        const bps = ((done - sp.done) * 1000) / (t - sp.at);
        speed.current = { id, at: t, done, bps: sp.bps ? sp.bps * 0.7 + bps * 0.3 : bps };
      } else if (sp.id !== id) speed.current = { id, at: t, done, bps: sp.bps };
      setCur((old) => {
        if (old && old.id !== id) setHave((h) => new Set([...h, old.id]));
        return { id, done, total };
      });
    });
    return () => void un.then((f) => f());
  }, []);
  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), 2000);
    return () => window.clearInterval(t);
  }, []);

  // Browsers: the add-on says hello when pages load (Settings › Browser's "Connected in …", last 10 minutes); a
  // browser once seen connected stays ticked.
  const [seen, setSeen] = useState<{ chromium?: string; firefox?: boolean }>(() => {
    try {
      return JSON.parse(localStorage.getItem(SEEN) ?? "{}");
    } catch {
      return {};
    }
  });
  useEffect(() => {
    const check = () =>
      api.addonStatus().then(
        (a) => {
          if (!a || a[1] >= 600) return;
          setSeen((old) => {
            const next = a[0] === "Firefox" ? { ...old, firefox: true } : { ...old, chromium: a[0] };
            localStorage.setItem(SEEN, JSON.stringify(next));
            return next;
          });
        },
        () => {},
      );
    check();
    const t = window.setInterval(check, 3000);
    return () => window.clearInterval(t);
  }, []);
  const [notes, setNotes] = useState<{ chromium?: string; firefox?: string }>({});

  const list: Tool[] = TOOLS.map((t) => {
    if (have.has(t.id)) return { id: t.id, name: t.name, what: t.what, done: SIZE[t.id], total: SIZE[t.id], state: "done" };
    if (cur?.id === t.id) return { id: t.id, name: t.name, what: t.what, done: cur.done, total: cur.total ?? SIZE[t.id], state: "get" };
    return { id: t.id, name: t.name, what: t.what, done: 0, total: SIZE[t.id], state: "wait" };
  });
  const allDone = list.every((t) => t.state === "done");
  const left = list.reduce((a, t) => a + (t.state === "done" ? 0 : t.total - t.done), 0);
  const idle = !allDone && !failed && !cur && now - lastEvent > 10000;
  const connected = !!(seen.chromium || seen.firefox);
  const told = useRef(false);
  useEffect(() => {
    if (allDone && connected && !told.current) {
      told.current = true;
      onReady();
    }
  }, [allDone, connected, onReady]);

  return (
    <Welcome
      chromium={seen.chromium ?? null}
      firefox={!!seen.firefox}
      tools={list}
      timeLeft={cur ? leftText(left, speed.current.bps) : null}
      failed={failed}
      idle={idle}
      notes={notes}
      onAddChromium={() => api.openExtensionFolder().then(() => setNotes((n) => ({ ...n, chromium: undefined })), (e) => setNotes((n) => ({ ...n, chromium: String(e) })))}
      onAddFirefox={() => api.installFirefoxAddon().then(() => setNotes((n) => ({ ...n, firefox: undefined })), (e) => setNotes((n) => ({ ...n, firefox: String(e) })))}
      onGetTools={() => {
        setFailed(false);
        setLastEvent(Date.now());
        api.installTools(false).then((st) => setHave(new Set(present(st))), () => setFailed(true));
      }}
      onHide={onHide}
    />
  );
}
