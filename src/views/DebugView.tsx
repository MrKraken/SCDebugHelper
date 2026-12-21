import { useEffect, useState, type ReactNode } from "react";
import ConsoleTail from "../components/ConsoleTail";
import { DASH, ms, num, useStreamer, vramRatio } from "../components/Perf";
import Sparkline from "../components/Sparkline";
import { STREAMER_BLUR } from "../stores/streamerStore";
import { api, onProcessInfo, type ProcessInfo } from "../lib/tauri";
import { useSettingsStore } from "../stores/settingsStore";
import { useStatsStore } from "../stores/statsStore";
import { formatDuration } from "../lib/statsRange";
import { useTelemetryStore } from "../stores/telemetryStore";

function Card({ title, children }: { title: string; children: ReactNode }) {
    return (
        <section className="rounded border border-surface-600 bg-surface-800/60">
            <h3 className="border-b border-surface-600 px-3 py-1.5 text-[10px] uppercase tracking-wider text-slate-500">{title}</h3>
            <div className="space-y-1 px-3 py-2 text-xs">{children}</div>
        </section>
    );
}

function Row({ label, value, tone, blur }: { label: string; value: string; tone?: string; blur?: boolean }) {
    return (
        <div className="flex items-baseline justify-between gap-3">
            <span className="text-slate-500">{label}</span>
            <span className={`truncate text-right tabular-nums ${value === DASH ? "text-slate-600" : (tone ?? "text-slate-200")} ${blur ? STREAMER_BLUR : ""}`} title={value}>
                {value}
            </span>
        </div>
    );
}

const WINDOWS = [
    { s: 60, label: "1 min" },
    { s: 180, label: "3 min" },
    { s: 300, label: "5 min" },
];

export default function DebugView() {
    const snapshot = useTelemetryStore((s) => s.snapshot);
    const history = useTelemetryStore((s) => s.history);
    const tailVisible = useSettingsStore((s) => s.settings.tail_visible);
    const statsStatus = useStatsStore((s) => s.status);
    const streamer = useStreamer();
    const [seconds, setSeconds] = useState(180);
    const [proc, setProc] = useState<ProcessInfo | null>(null);
    const [now, setNow] = useState(Date.now());

    useEffect(() => {
        void api.getProcess().then(setProc);
        const un = onProcessInfo(setProc);
        const tick = setInterval(() => setNow(Date.now()), 1000);
        return () => {
            void un.then((f) => f());
            clearInterval(tick);
        };
    }, []);

    const d = snapshot?.debug ?? null;
    const ratio = vramRatio(d);
    const running = proc?.running ?? false;
    const recordText = !statsStatus
        ? DASH
        : statsStatus.error
            ? "Failed"
            : !statsStatus.enabled
                ? "Off"
                : statsStatus.state === "passive"
                    ? "Passive (another app is recording)"
                    : "Recording";

    return (
        <div className="h-full overflow-y-auto">
            <div className="space-y-3 p-3">
                {snapshot && snapshot.status !== "online" && snapshot.message && (
                    <p className="rounded border border-surface-600 bg-surface-800/60 px-3 py-2 text-xs text-slate-400">{snapshot.message}</p>
                )}

                <Card title="Performance">
                    <Row label="Client FPS" value={num(d?.fps, 0)} />
                    <Row label="Frame time" value={ms(d?.frame_time_ms)} />
                    <Row label="Main thread" value={ms(d?.main_thread_ms)} />
                    <Row label="Render thread" value={ms(d?.render_thread_ms)} />
                    <Row label="GPU" value={ms(d?.gpu_ms)} />
                    {ratio !== null && d && (
                        <div>
                            <div className="flex justify-between">
                                <span className="text-slate-500">VRAM</span>
                                <span className="tabular-nums text-slate-200">
                                    {d.vram_used_mb!.toLocaleString()} / {d.vram_budget_mb!.toLocaleString()} MB
                                </span>
                            </div>
                            <div className="mt-1 h-1.5 overflow-hidden rounded bg-surface-600">
                                <div className={`h-full ${ratio > 0.9 ? "bg-red-500/70" : "bg-accent/70"}`} style={{ width: `${Math.min(100, ratio * 100)}%` }} />
                            </div>
                        </div>
                    )}
                    <Row label="Server FPS" value={num(d?.server_fps, 0)} />
                    <Row label="Ping" value={num(d?.ping_ms, 0, " ms")} />
                    <Row label="Packet loss" value={num(d?.packet_loss_percent, 1, "%")} tone={(d?.packet_loss_percent ?? 0) > 1 ? "text-red-300" : undefined} />
                    <Row label="Server hitches" value={num(d?.hitch_count, 0)} />
                    <Row label="Shard ID" value={d?.shard_id || DASH} blur={streamer} />
                    {d?.shard_name && <Row label="Shard" value={d.shard_name} blur={streamer} />}
                </Card>

                <div>
                    <div className="mb-1 flex items-center justify-between">
                        <span className="text-[10px] uppercase tracking-wider text-slate-500">History</span>
                        <div className="flex gap-1">
                            {WINDOWS.map((w) => (
                                <button
                                    key={w.s}
                                    onClick={() => setSeconds(w.s)}
                                    className={`rounded px-1.5 py-0.5 text-[10px] ${seconds === w.s ? "bg-gold/10 text-gold" : "text-slate-500 hover:text-slate-300"}`}
                                >
                                    {w.label}
                                </button>
                            ))}
                        </div>
                    </div>
                    <div className="grid grid-cols-2 gap-2">
                        <Sparkline points={history} pick={(p) => p.fps} label="FPS" window={seconds} />
                        <Sparkline points={history} pick={(p) => p.frame} label="Frame time" unit=" ms" digits={1} window={seconds} badWhenHigh />
                        <Sparkline points={history} pick={(p) => p.ping} label="Ping" unit=" ms" window={seconds} badWhenHigh />
                        <Sparkline points={history} pick={(p) => p.loss} label="Packet loss" unit="%" digits={1} window={seconds} badWhenHigh />
                    </div>
                </div>

                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                    <Card title="Game process">
                        <Row label="State" value={running ? "Running" : "Not running"} tone={running ? "text-green-300" : "text-slate-500"} />
                        <Row label="Channel" value={proc?.channel ?? DASH} />
                        <Row label="Branch" value={proc?.branch ?? DASH} />
                        <Row label="P4 change" value={proc?.p4_change ?? DASH} />
                        <Row label="Seen running" value={proc?.seen_since_ms ? formatDuration(Math.max(0, now - proc.seen_since_ms)) : DASH} />
                        <Row label="Game.log" value={proc?.game_log ?? DASH} blur={streamer} />
                    </Card>
                    <Card title="Recording">
                        <Row label="State" value={recordText} tone={statsStatus?.error ? "text-red-300" : undefined} />
                        <Row label="Database" value={statsStatus?.db_path ?? DASH} blur={streamer} />
                        {statsStatus?.error && <p className={`text-[11px] text-red-300/90 ${streamer ? STREAMER_BLUR : ""}`}>{statsStatus.error}</p>}
                        <Row label="Telemetry link" value={snapshot?.passphrase_source ?? DASH} />
                    </Card>
                </div>

                {tailVisible && <ConsoleTail running={running} />}
            </div>
        </div>
    );
}
