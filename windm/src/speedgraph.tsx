// Download / upload speed over time (Torrents panel → Speed tab). Moved from torrents.tsx in phase 5, unchanged.
import { useState } from "react";
import { Body1, Caption1, makeStyles } from "@fluentui/react-components";
import { Option, Select } from "./ui/Field";
import { formatBytes } from "./api";
import { useSpeedHistory } from "./speedstore";

export interface SpeedSample {
  t: number;
  down: number;
  up: number;
}

// Graph colors: Fluent palette tokens colorPaletteBlueBorderActive (light) and
// colorPaletteDarkOrangeBackground3 (dark); checked with the dataviz palette
// validator against both WinUI surfaces (#202020 and #F3F3F3): all checks pass.
export const DOWN_COLOR = "#0078d4";
export const UP_COLOR = "#da3b01";

const useStyles = makeStyles({
  legend: { display: "flex", gap: "16px", alignItems: "center" },
  swatch: { display: "inline-block", width: "12px", height: "2px", marginRight: "6px", verticalAlign: "middle" },
  row: { display: "flex", gap: "8px", alignItems: "center" },
});

const PERIOD_KEY = "windm-speed-period";

export function SpeedGraph() {
  const history = useSpeedHistory();
  const s = useStyles();
  // Remembered between tabs and starts (owner, 2026-12-05: picked 1 minute, it was 5 minutes again after another tab).
  const [period, setPeriodState] = useState(() => {
    const saved = Number(localStorage.getItem(PERIOD_KEY));
    return [60, 300, 1800].includes(saved) ? saved : 300;
  });
  const setPeriod = (p: number) => {
    setPeriodState(p);
    localStorage.setItem(PERIOD_KEY, String(p));
  };
  const [hover, setHover] = useState<number | null>(null);
  const W = 1000;
  const H = 170;
  const now = history.length ? history[history.length - 1].t : Date.now();
  const pts = history.filter((p) => p.t >= now - period * 1000);
  const max = Math.max(1024, ...pts.map((p) => Math.max(p.down, p.up)));
  const x = (t: number) => ((t - (now - period * 1000)) / (period * 1000)) * W;
  const y = (v: number) => H - (v / max) * H;
  const line = (key: "down" | "up") => pts.map((p, i) => `${i ? "L" : "M"}${x(p.t).toFixed(1)},${y(p[key]).toFixed(1)}`).join(" ");
  const hp = hover !== null ? pts[hover] : null;
  const periods: Record<number, string> = { 60: "1 minute", 300: "5 minutes", 1800: "30 minutes" };
  return (
    <div>
      <div style={{ display: "flex", alignItems: "center", gap: 16, marginBottom: 8, flexWrap: "wrap" }}>
        <div className={s.row}>
          <Body1>Period</Body1>
          <Select style={{ minWidth: 150 }} value={periods[period]} selectedOptions={[String(period)]} onOptionSelect={(_, d) => setPeriod(Number(d.optionValue))}>
            {Object.entries(periods).map(([v, l]) => (
              <Option key={v} value={v}>
                {l}
              </Option>
            ))}
          </Select>
        </div>
        <div className={s.legend}>
          <Caption1>
            <span className={s.swatch} style={{ background: DOWN_COLOR }} />
            Download
          </Caption1>
          <Caption1>
            <span className={s.swatch} style={{ background: UP_COLOR }} />
            Upload
          </Caption1>
        </div>
        <Caption1 style={{ color: "var(--windm-text-secondary)" }}>All torrents together</Caption1>
      </div>
      <div style={{ display: "flex", gap: 8 }}>
        <div style={{ display: "flex", flexDirection: "column", justifyContent: "space-between", height: H, textAlign: "right", minWidth: 64 }}>
          <Caption1>{formatBytes(max)}/s</Caption1>
          <Caption1>{formatBytes(max / 2)}/s</Caption1>
          <Caption1>0 B/s</Caption1>
        </div>
        <svg
          viewBox={`0 0 ${W} ${H}`}
          preserveAspectRatio="none"
          style={{ width: "100%", height: H, overflow: "visible" }}
          role="img"
          aria-label="Download and upload speed over time"
          onMouseMove={(e) => {
            if (!pts.length) return;
            const r = (e.currentTarget as SVGSVGElement).getBoundingClientRect();
            const t = now - period * 1000 + ((e.clientX - r.left) / r.width) * period * 1000;
            let best = 0;
            pts.forEach((p, i) => Math.abs(p.t - t) < Math.abs(pts[best].t - t) && (best = i));
            setHover(best);
          }}
          onMouseLeave={() => setHover(null)}
        >
          {[0, 0.5, 1].map((g) => (
            <line key={g} x1="0" x2={W} y1={H * g} y2={H * g} stroke="var(--windm-divider)" strokeWidth="1" vectorEffect="non-scaling-stroke" />
          ))}
          <path d={line("down")} fill="none" stroke={DOWN_COLOR} strokeWidth="2" vectorEffect="non-scaling-stroke" />
          <path d={line("up")} fill="none" stroke={UP_COLOR} strokeWidth="2" vectorEffect="non-scaling-stroke" />
          {hp && <line x1={x(hp.t)} x2={x(hp.t)} y1="0" y2={H} stroke="var(--windm-text-secondary)" strokeWidth="1" vectorEffect="non-scaling-stroke" />}
        </svg>
      </div>
      <Caption1 block style={{ marginTop: 6, minHeight: 16 }}>
        {hp ? `${new Date(hp.t).toLocaleTimeString(undefined, { hour12: true })} · Download ${formatBytes(hp.down)}/s · Upload ${formatBytes(hp.up)}/s` : ""}
      </Caption1>
    </div>
  );
}
