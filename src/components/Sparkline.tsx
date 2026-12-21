import { useMemo } from "react";
import type { Point } from "../stores/telemetryStore";

interface Props {
    points: Point[];
    pick: (p: Point) => number | null;
    label: string;
    unit?: string;
    digits?: number;
    /** Seconds of history to draw. */
    window: number;
    /** Higher is worse (frame time, ping, loss) — colours the line amber/red instead of teal. */
    badWhenHigh?: boolean;
}

const W = 240;
const H = 44;

export default function Sparkline({ points, pick, label, unit = "", digits = 0, window: seconds, badWhenHigh }: Props) {
    const { path, min, max, last } = useMemo(() => {
        const now = Date.now();
        const from = now - seconds * 1000;
        const shown = points.filter((p) => p.t >= from);
        const values = shown.map((p) => ({ t: p.t, v: pick(p) })).filter((p): p is { t: number; v: number } => p.v !== null);
        if (values.length < 2) return { path: "", min: null, max: null, last: values[values.length - 1]?.v ?? null };
        let lo = Math.min(...values.map((p) => p.v));
        let hi = Math.max(...values.map((p) => p.v));
        if (hi - lo < 1e-6) {
            lo -= 1;
            hi += 1;
        }
        const d = values
            .map((p, i) => {
                const x = ((p.t - from) / (seconds * 1000)) * W;
                const y = H - 3 - ((p.v - lo) / (hi - lo)) * (H - 6);
                return `${i === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`;
            })
            .join(" ");
        return { path: d, min: Math.min(...values.map((p) => p.v)), max: Math.max(...values.map((p) => p.v)), last: values[values.length - 1].v };
    }, [points, pick, seconds]);

    const fmt = (v: number | null) => (v === null ? "—" : `${v.toFixed(digits)}${unit}`);
    const stroke = badWhenHigh ? "stroke-amber-400" : "stroke-accent-light";

    return (
        <div className="rounded border border-surface-600 bg-surface-800/60 px-3 py-2">
            <div className="flex items-baseline justify-between">
                <span className="text-[10px] uppercase tracking-wider text-slate-500">{label}</span>
                <span className="text-sm tabular-nums text-slate-100">{fmt(last)}</span>
            </div>
            <svg viewBox={`0 0 ${W} ${H}`} className="mt-1 h-11 w-full" preserveAspectRatio="none">
                {path ? <path d={path} fill="none" className={stroke} strokeWidth="1.5" vectorEffect="non-scaling-stroke" /> : null}
            </svg>
            <div className="flex justify-between text-[10px] tabular-nums text-slate-600">
                <span>min {fmt(min)}</span>
                <span>max {fmt(max)}</span>
            </div>
        </div>
    );
}
