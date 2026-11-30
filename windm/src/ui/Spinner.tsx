// WinDM's loading ring (owner, 2026-11-28: Fluent's Spinner arc "gets bigger and smaller" and looked odd in the Add
// download window). One steady quarter arc turning at a constant speed, in the text color; same props as Fluent's
// Spinner where WinDM uses them (size, label, labelPosition "after", style). Windows' "Animation effects" off: still
// (global.css reduced-motion rule).
import type { CSSProperties, ReactNode } from "react";
import { makeStyles } from "@fluentui/react-components";
import { c } from "../theme";

const px = { "extra-tiny": 14, tiny: 18, small: 24, medium: 32 } as const;

const useStyles = makeStyles({
  root: { display: "flex", alignItems: "center", justifyContent: "center", gap: "8px", color: c.text2, fontSize: "13px", lineHeight: "18px" },
  ring: {
    flexShrink: 0,
    animationName: { from: { transform: "rotate(0deg)" }, to: { transform: "rotate(360deg)" } },
    animationDuration: "900ms",
    animationTimingFunction: "linear",
    animationIterationCount: "infinite",
  },
});

export function Spinner({ size = "medium", label, style }: { size?: keyof typeof px; label?: ReactNode; labelPosition?: "after"; style?: CSSProperties }) {
  const s = useStyles();
  const d = px[size];
  const r = d / 2 - 1.5;
  const len = 2 * Math.PI * r;
  return (
    <span className={s.root} style={style} role="progressbar" aria-label={typeof label === "string" ? label : "Loading"}>
      <svg className={s.ring} width={d} height={d} viewBox={`0 0 ${d} ${d}`} aria-hidden>
        <circle cx={d / 2} cy={d / 2} r={r} fill="none" stroke="currentColor" strokeOpacity={0.2} strokeWidth={2} />
        <circle cx={d / 2} cy={d / 2} r={r} fill="none" stroke="var(--windm-accent, currentColor)" strokeWidth={2} strokeLinecap="round" strokeDasharray={`${len / 4} ${len}`} />
      </svg>
      {label}
    </span>
  );
}
