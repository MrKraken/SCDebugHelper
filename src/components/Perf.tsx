import { STREAMER_BLUR, useStreamerStore } from "../stores/streamerStore";
import type { TelemetryConnState, TelemetryDebug, TelemetrySnapshot } from "../lib/tauri";

type Light = "green" | "amber" | "red";

const LIGHT: Record<Light, string> = {
    green: "bg-green-500 shadow-[0_0_6px_rgba(34,197,94,0.75)]",
    amber: "bg-amber-400 shadow-[0_0_6px_rgba(251,191,36,0.6)]",
    red: "bg-red-500 shadow-[0_0_6px_rgba(239,68,68,0.6)]",
};

const STATE: Record<TelemetryConnState, { label: string; light: Light }> = {
    offline: { label: "Offline", light: "red" },
    connecting: { label: "Connecting", light: "amber" },
    waiting: { label: "Waiting for game", light: "amber" },
    online: { label: "Live", light: "green" },
};

export function statusLight(snapshot: TelemetrySnapshot | null): { label: string; light: Light } {
    if (!snapshot) return STATE.offline;
    if (snapshot.status === "online" && !snapshot.debug) return { label: "Connected, no debug data", light: "amber" };
    return STATE[snapshot.status];
}

/** A traffic-light dot: green live, amber connecting/waiting, red offline. The state is in the tooltip. */
export function StatusChip({ snapshot }: { snapshot: TelemetrySnapshot | null }) {
    const { label, light } = statusLight(snapshot);
    const title = snapshot?.message ? `${label}: ${snapshot.message}` : label;
    return <span role="img" aria-label={label} title={title} className={`inline-block h-2.5 w-2.5 shrink-0 rounded-full ${LIGHT[light]}`} />;
}

export const DASH = "—";

export function num(value: number | null | undefined, digits = 0, unit = ""): string {
    return value === null || value === undefined ? DASH : `${value.toFixed(digits)}${unit}`;
}

export function ms(value: number | null | undefined): string {
    return value === null || value === undefined || value <= 0 ? DASH : `${value.toFixed(1)} ms`;
}

export function Stat({ label, value, title, blur, block, ch }: { label: string; value: string; title?: string; blur?: boolean; block?: boolean; ch?: number }) {
    return (
        <span className={`flex items-baseline gap-1.5 ${block ? "w-full justify-between" : "shrink-0"}`} title={blur ? undefined : title}>
            <span className="text-[10px] uppercase tracking-wider text-slate-600">{label}</span>
            <span style={ch ? { minWidth: `${ch}ch` } : undefined} className={`text-right text-xs tabular-nums ${value === DASH ? "text-slate-600" : "text-slate-200"} ${blur ? STREAMER_BLUR : ""}`}>{value}</span>
        </span>
    );
}

export function vramRatio(d: TelemetryDebug | null | undefined): number | null {
    if (!d || d.vram_used_mb === null || !d.vram_budget_mb) return null;
    return d.vram_used_mb / d.vram_budget_mb;
}

/** Reserved value widths (in `ch`, the width of a digit) so a value gaining a digit never moves its neighbours:
 * three digits, and "999.9 ms". Digits are tabular, so a width fitting the widest value fits them all. */
const DIGITS3 = 3;
const MS = 8;

/** Every metric the micro-window can show, in display order. */
export const METRICS: { key: string; label: string }[] = [
    { key: "status", label: "Status" },
    { key: "fps", label: "FPS" },
    { key: "frame", label: "Frame time" },
    { key: "main", label: "Main thread" },
    { key: "render", label: "Render thread" },
    { key: "gpu", label: "GPU" },
    { key: "vram", label: "VRAM" },
    { key: "server_fps", label: "Server FPS" },
    { key: "ping", label: "Ping" },
    { key: "loss", label: "Packet loss" },
    { key: "hitches", label: "Hitches" },
    { key: "shard_id", label: "Shard ID" },
    { key: "shard", label: "Shard" },
];

/** One metric as a chip, or null when it has nothing to show. */
export function MetricChip({ metric, snapshot, streamer, block }: { metric: string; snapshot: TelemetrySnapshot | null; streamer: boolean; block?: boolean }) {
    const d = snapshot?.debug ?? null;
    const b = block;
    switch (metric) {
        case "status":
            return <StatusChip snapshot={snapshot} />;
        case "fps":
            return <Stat block={b} ch={DIGITS3} label="FPS" value={num(d?.fps, 0)} />;
        case "frame":
            return <Stat block={b} ch={MS} label="Frame" value={ms(d?.frame_time_ms)} />;
        case "main":
            return <Stat block={b} ch={MS} label="Main" value={ms(d?.main_thread_ms)} />;
        case "render":
            return <Stat block={b} ch={MS} label="Render" value={ms(d?.render_thread_ms)} />;
        case "gpu":
            return <Stat block={b} ch={MS} label="GPU" value={ms(d?.gpu_ms)} />;
        case "vram": {
            const r = vramRatio(d);
            return <Stat block={b} ch={4} label="VRAM" value={r === null ? DASH : `${Math.round(r * 100)}%`} title={d ? `${d.vram_used_mb} / ${d.vram_budget_mb} MB` : undefined} />;
        }
        case "server_fps":
            return <Stat block={b} ch={DIGITS3} label="SFPS" value={num(d?.server_fps, 0)} />;
        case "ping":
            return <Stat block={b} ch={6} label="Ping" value={num(d?.ping_ms, 0, " ms")} />;
        case "loss":
            return <Stat block={b} ch={6} label="Loss" value={num(d?.packet_loss_percent, 1, "%")} />;
        case "hitches":
            return <Stat block={b} ch={DIGITS3} label="Hitches" value={num(d?.hitch_count, 0)} />;
        case "shard_id":
            return <Stat block={b} label="Shard ID" value={d?.shard_id || DASH} title={d?.shard_id || undefined} blur={streamer} />;
        case "shard":
            return d?.shard_name ? <Stat block={b} label="Shard" value={d.shard_name} blur={streamer} /> : null;
        default:
            return null;
    }
}

export function useStreamer(): boolean {
    return useStreamerStore((s) => s.enabled);
}
