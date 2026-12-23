import { useEffect, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { EyeOffIcon, MicroIcon } from "./components/Icons";
import PinMenu from "./components/PinMenu";
import { StatusChip } from "./components/Perf";
import { STREAMER_BLUR, useStreamerStore } from "./stores/streamerStore";
import { api, onNavTab, onUpdateAvailable, type UpdateInfo } from "./lib/tauri";
import DebugView from "./views/DebugView";
import SettingsView from "./views/SettingsView";
import StatsView from "./views/StatsView";
import { useSettingsStore } from "./stores/settingsStore";
import { useStatsStore } from "./stores/statsStore";
import { useTelemetryStore } from "./stores/telemetryStore";

type Tab = "debug" | "stats" | "settings";
const TABS: { id: Tab; label: string }[] = [
    { id: "debug", label: "Debug" },
    { id: "stats", label: "Stats" },
    { id: "settings", label: "Settings" },
];

function IconButton({ on, onClick, title, children }: { on: boolean; onClick: () => void; title: string; children: React.ReactNode }) {
    return (
        <button
            onClick={onClick}
            title={title}
            aria-pressed={on}
            className={`flex h-6 w-6 items-center justify-center rounded border ${on ? "border-gold/40 bg-gold/10 text-gold" : "border-surface-600 text-slate-500 hover:text-slate-300"}`}
        >
            {children}
        </button>
    );
}

export default function App() {
    const [tab, setTab] = useState<Tab>("debug");
    const settings = useSettingsStore((s) => s.settings);
    const update = useSettingsStore((s) => s.update);
    const snapshot = useTelemetryStore((s) => s.snapshot);
    const streamer = useStreamerStore((s) => s.enabled);
    const toggleStreamer = useStreamerStore((s) => s.toggle);
    const shard = snapshot?.debug?.shard_name || null;
    const [available, setAvailable] = useState<UpdateInfo | null>(null);
    const [dismissed, setDismissed] = useState<string | null>(null);

    const scale = settings.ui_scale;
    useEffect(() => {
        void getCurrentWebview().setZoom(scale / 100).catch((e) => console.error("zoom:", e));
    }, [scale]);
    useEffect(() => {
        document.body.style.fontFamily = settings.ui_font_family;
    }, [settings.ui_font_family]);
    const step = (delta: number) => void update({ ui_scale: Math.min(200, Math.max(60, scale + delta)) });

    useEffect(() => {
        void useSettingsStore.getState().load();
        void useTelemetryStore.getState().start();
        void useStatsStore.getState().refreshStatus();
        const un = onNavTab((t) => TABS.some((x) => x.id === t) && setTab(t as Tab));
        void api.getUpdateInfo().then(setAvailable).catch(() => {});
        const unUpdate = onUpdateAvailable(setAvailable);
        return () => {
            void un.then((f) => f());
            void unUpdate.then((f) => f());
        };
    }, []);

    return (
        <div className="flex h-full flex-col">
            <header className="flex h-9 shrink-0 items-center gap-3 border-b border-surface-600 bg-surface-800/60 px-3">
                <div className="flex min-w-0 items-center gap-2 overflow-hidden">
                    <StatusChip snapshot={snapshot} />
                    {snapshot?.player_name && <span className={`truncate text-xs text-slate-300 ${streamer ? STREAMER_BLUR : ""}`}>{snapshot.player_name}</span>}
                    {shard && <span className={`truncate text-xs text-slate-500 ${streamer ? STREAMER_BLUR : ""}`}>{shard}</span>}
                    {snapshot?.game_mode && <span className="truncate text-xs text-slate-600">{snapshot.game_mode}</span>}
                </div>
                <nav className="flex items-center gap-0.5">
                    {TABS.map((t) => (
                        <button
                            key={t.id}
                            onClick={() => setTab(t.id)}
                            className={`rounded px-3 py-1 text-xs font-medium transition-colors ${
                                tab === t.id ? "border border-gold/30 bg-gold/10 text-gold" : "text-slate-500 hover:bg-surface-700/50 hover:text-slate-300"
                            }`}
                        >
                            {t.label}
                        </button>
                    ))}
                </nav>
                <div className="ml-auto flex items-center gap-1.5">
                    <div className="flex items-center overflow-hidden rounded border border-surface-600" title={`Text size ${scale}% · click the number to reset`}>
                        <button onClick={() => step(-10)} disabled={scale <= 60} className="h-6 w-6 text-[11px] text-slate-500 hover:text-slate-200 disabled:opacity-30" title="Smaller text">
                            A<span className="text-[8px]">−</span>
                        </button>
                        <button onClick={() => void update({ ui_scale: 100 })} className="px-1 text-[10px] tabular-nums text-slate-500 hover:text-slate-200">
                            {scale}%
                        </button>
                        <button onClick={() => step(10)} disabled={scale >= 200} className="h-6 w-6 text-[13px] text-slate-500 hover:text-slate-200 disabled:opacity-30" title="Larger text">
                            A<span className="text-[8px]">+</span>
                        </button>
                    </div>
                    <IconButton
                        on={streamer}
                        onClick={toggleStreamer}
                        title={streamer ? "Streamer mode on: username, shard and paths are blurred" : "Streamer mode: blur the username, shard and file paths"}
                    >
                        <EyeOffIcon />
                    </IconButton>
                    <IconButton
                        on={settings.micro_open}
                        onClick={() => void update({ micro_open: !settings.micro_open })}
                        title={settings.micro_open ? "Hide the micro window" : "Show the micro window"}
                    >
                        <MicroIcon />
                    </IconButton>
                    <PinMenu />
                </div>
            </header>
            {available && dismissed !== available.version && (
                <div className="flex shrink-0 items-center gap-2 border-b border-gold/30 bg-gold/10 px-3 py-1 text-xs text-gold">
                    <span>Version {available.version} is available.</span>
                    <button onClick={() => void api.openReleasePage()} className="rounded border border-gold/40 px-2 py-0.5 hover:bg-gold/20">
                        View release
                    </button>
                    <button onClick={() => setDismissed(available.version)} className="ml-auto text-gold/70 hover:text-gold" title="Dismiss until next launch">
                        ✕
                    </button>
                </div>
            )}
            <main className="min-h-0 flex-1">
                {tab === "debug" && <DebugView />}
                {tab === "stats" && <StatsView />}
                {tab === "settings" && <SettingsView />}
            </main>
        </div>
    );
}
