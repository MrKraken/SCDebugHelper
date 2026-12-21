import { useEffect, useRef, useState, type MouseEvent } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Menu, MenuItem } from "@tauri-apps/api/menu";
import { MetricChip, useStreamer, vramRatio } from "../components/Perf";
import { api } from "../lib/tauri";
import { useSettingsStore } from "../stores/settingsStore";
import { useTelemetryStore } from "../stores/telemetryStore";

/** Wider than tall lays the values out in a row (wrapping when there is room); taller than wide stacks them. */
function useShape() {
    const ref = useRef<HTMLDivElement>(null);
    const [size, setSize] = useState({ w: 600, h: 34 });
    useEffect(() => {
        const el = ref.current;
        if (!el) return;
        const ro = new ResizeObserver(([entry]) => setSize({ w: entry.contentRect.width, h: entry.contentRect.height }));
        ro.observe(el);
        return () => ro.disconnect();
    }, []);
    return { ref, vertical: size.h > size.w };
}

/** The frameless always-on-top strip: the performance numbers in the style of the main app's top bar. */
export default function MicroView() {
    const settings = useSettingsStore((s) => s.settings);
    const snapshot = useTelemetryStore((s) => s.snapshot);
    const streamer = useStreamer();
    const { ref, vertical } = useShape();

    useEffect(() => {
        void useSettingsStore.getState().load();
        void useTelemetryStore.getState().start();
    }, []);

    const showMenu = async (e: MouseEvent) => {
        e.preventDefault();
        const { settings: s, update } = useSettingsStore.getState();
        const menu = await Menu.new({
            items: [
                await MenuItem.new({
                    text: s.micro_pinned ? "Unpin from top" : "Pin on top",
                    action: () => void update({ micro_pinned: !useSettingsStore.getState().settings.micro_pinned }),
                }),
                await MenuItem.new({ text: "Open debug window", action: () => void api.openMain("debug") }),
                await MenuItem.new({ text: "Hide micro window", action: () => void update({ micro_open: false }) }),
            ],
        });
        await menu.popup();
    };

    const ratio = vramRatio(snapshot?.debug);
    const showBar = !settings.micro_compact && ratio !== null;

    return (
        <div
            ref={ref}
            data-tauri-drag-region
            onDoubleClick={() => void api.openMain("debug")}
            onContextMenu={(e) => void showMenu(e)}
            className={`group relative h-full w-full overflow-hidden rounded-md border bg-surface-800/85 backdrop-blur-sm select-none ${
                settings.micro_pinned ? "border-surface-600" : "border-dashed border-surface-500"
            } ${vertical ? "flex flex-col gap-1.5 px-2.5 py-2" : "flex flex-wrap content-center items-center gap-x-4 gap-y-1 px-3 py-1"}`}
            title="Drag to move · double-click to open the debug window · right-click for pin options"
        >
            {settings.micro_metrics.map((m) => (
                <span key={m} data-tauri-drag-region className={vertical ? "block" : "contents"}>
                    <MetricChip metric={m} snapshot={snapshot} streamer={streamer} block={vertical} />
                </span>
            ))}
            {showBar && ratio !== null && (
                <div className={`h-1 overflow-hidden rounded bg-surface-600 ${vertical ? "w-full" : "basis-full"}`} data-tauri-drag-region>
                    <div className={`h-full ${ratio > 0.9 ? "bg-red-500/70" : "bg-accent/70"}`} style={{ width: `${Math.min(100, ratio * 100)}%` }} />
                </div>
            )}
            <div
                onMouseDown={(e) => {
                    e.stopPropagation();
                    void getCurrentWindow().startResizeDragging("SouthEast");
                }}
                className="absolute bottom-0 right-0 hidden h-3 w-3 cursor-se-resize group-hover:block"
                style={{ background: "linear-gradient(135deg, transparent 50%, rgba(148,163,184,0.5) 50%)" }}
                title="Resize"
            />
        </div>
    );
}
