import { create } from "zustand";
import { api, onSettingsChanged, type Settings } from "../lib/tauri";

/** Mirrors the backend's settings. The backend owns them; every window sees changes through an event. */
interface SettingsState {
    settings: Settings;
    loaded: boolean;
    load: () => Promise<void>;
    /** Applies and saves a partial change (the backend normalizes and broadcasts the result). */
    update: (partial: Partial<Settings>) => Promise<void>;
}

const FALLBACK: Settings = {
    telemetry_address: "127.0.0.1:2942",
    telemetry_passphrase: "",
    telemetry_auto_passphrase: true,
    search_roots: [],
    stats_enabled: false,
    record_telemetry: true,
    record_game_log: true,
    stats_db_path: "",
    stats_retention_days: 0,
    run_at_boot: false,
    pinned: false,
    micro_pinned: true,
    micro_open: false,
    open_main_on_launch: false,
    close_behaviour: "tray",
    check_updates: false,
    ui_scale: 100,
    ui_font_family: "'Segoe UI', system-ui, sans-serif",
    tail_visible: true,
    tail_lines: 10,
    tail_font_family: "Consolas, 'Cascadia Mono', monospace",
    tail_font_size: 12,
    micro_metrics: ["status", "fps", "frame", "gpu", "vram", "server_fps", "ping", "loss", "shard"],
    micro_compact: true,
};

let listening = false;

export const useSettingsStore = create<SettingsState>((set, get) => ({
    settings: FALLBACK,
    loaded: false,

    load: async () => {
        if (!listening) {
            listening = true;
            await onSettingsChanged((settings) => set({ settings, loaded: true }));
        }
        set({ settings: await api.getSettings(), loaded: true });
    },

    update: async (partial) => {
        const next = { ...get().settings, ...partial };
        set({ settings: next });
        try {
            set({ settings: await api.saveSettings(next) });
        } catch (e) {
            console.error("save settings:", e);
        }
    },
}));
