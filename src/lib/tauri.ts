import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
    StatsIdentities,
    StatsImportResult,
    StatsMoneyTransaction,
    StatsPage,
    StatsQuery,
    StatsShipSort,
    StatsShipVehicle,
    StatsSummary,
    StatsTableRequest,
    StatsWipe,
} from "./statsTypes";

export * from "./statsTypes";

// ── Settings ──────────────────────────────────────────────────────────────────

export interface Settings {
    telemetry_address: string;
    telemetry_passphrase: string;
    telemetry_auto_passphrase: boolean;
    search_roots: string[];

    stats_enabled: boolean;
    record_telemetry: boolean;
    record_game_log: boolean;
    /** Empty = the shared %APPDATA%\StarCitizenStats\stats.db. */
    stats_db_path: string;
    /** 0 = keep everything. */
    stats_retention_days: number;

    run_at_boot: boolean;
    pinned: boolean;
    micro_pinned: boolean;
    micro_open: boolean;
    open_main_on_launch: boolean;
    /** What the main window's X does. */
    close_behaviour: "tray" | "quit";
    /** Opt-in: ask GitHub for the latest release at launch. */
    check_updates: boolean;

    /** Main-window zoom in percent (60–200). */
    ui_scale: number;
    ui_font_family: string;

    tail_visible: boolean;
    tail_lines: number;
    tail_font_family: string;
    tail_font_size: number;

    micro_metrics: string[];
    micro_compact: boolean;
}

export interface StatsStatus {
    enabled: boolean;
    /** "passive" means another app holds the writer lease on this database. */
    state: "recording" | "passive" | null;
    db_path: string;
    error: string | null;
    supported_schema: number;
}

// ── Telemetry ─────────────────────────────────────────────────────────────────

export type TelemetryConnState = "offline" | "connecting" | "waiting" | "online";

export interface TelemetryDebug {
    fps: number | null;
    frame_time_ms: number;
    main_thread_ms: number;
    render_thread_ms: number;
    gpu_ms: number;
    vram_used_mb: number | null;
    vram_budget_mb: number | null;
    server_fps: number | null;
    ping_ms: number | null;
    packet_loss_percent: number | null;
    hitch_count: number | null;
    shard_id: string;
    shard_name: string;
}

export interface TelemetrySnapshot {
    status: TelemetryConnState;
    message: string;
    address: string;
    passphrase_source: string | null;
    player_name: string | null;
    game_mode: string | null;
    debug: TelemetryDebug | null;
}

export interface ProcessInfo {
    running: boolean;
    channel: string | null;
    branch: string | null;
    p4_change: string | null;
    game_log: string | null;
    seen_since_ms: number | null;
}

export interface LogLine {
    seq: number;
    text: string;
}

export interface UpdateInfo {
    version: string;
    url: string;
}

/** Fires after every update check; null means up to date. */
export const onUpdateAvailable = (cb: (u: UpdateInfo | null) => void): Promise<UnlistenFn> =>
    listen<UpdateInfo | null>("update:available", (e) => cb(e.payload));

export const onTelemetryState = (cb: (s: TelemetrySnapshot) => void): Promise<UnlistenFn> =>
    listen<TelemetrySnapshot>("telemetry:state", (e) => cb(e.payload));
export const onSettingsChanged = (cb: (s: Settings) => void): Promise<UnlistenFn> =>
    listen<Settings>("settings:changed", (e) => cb(e.payload));
export const onProcessInfo = (cb: (p: ProcessInfo) => void): Promise<UnlistenFn> =>
    listen<ProcessInfo>("process:info", (e) => cb(e.payload));
export const onLogLines = (cb: (lines: LogLine[]) => void): Promise<UnlistenFn> =>
    listen<LogLine[]>("logtail:lines", (e) => cb(e.payload));
export const onLogReset = (cb: () => void): Promise<UnlistenFn> => listen("logtail:reset", () => cb());
export const onNavTab = (cb: (tab: string) => void): Promise<UnlistenFn> =>
    listen<string>("nav:tab", (e) => cb(e.payload));

export const api = {
    getSettings: () => invoke<Settings>("get_settings"),
    saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),
    getSnapshot: () => invoke<TelemetrySnapshot | null>("get_snapshot"),
    getProcess: () => invoke<ProcessInfo>("get_process"),
    getLogLines: () => invoke<LogLine[]>("get_log_lines"),
    setPinned: (pinned: boolean) => invoke<void>("set_pinned", { pinned }),
    setMicroOpen: (open: boolean) => invoke<void>("set_micro_open", { open }),
    openMain: (tab?: string) => invoke<void>("open_main", { tab: tab ?? null }),
    defaultDbPath: () => invoke<string>("default_db_path"),
    getPaths: () => invoke<{ settings_dir: string }>("get_paths"),

    getStatsStatus: () => invoke<StatsStatus>("get_stats_status"),
    getStatsSummary: (query: StatsQuery) => invoke<StatsSummary>("get_stats_summary", { query }),
    getStatsShipVehicles: (query: StatsQuery, sort: StatsShipSort, descending: boolean, limit: number) =>
        invoke<StatsPage<StatsShipVehicle>>("get_stats_ship_vehicles", { query, sort, descending, limit }),
    getStatsTable: <T>(query: StatsQuery, request: StatsTableRequest, limit: number) =>
        invoke<StatsPage<T>>("get_stats_table", { query, request, limit }),
    getStatsMoneyTransactions: (query: StatsQuery, backend: string | null, limit: number) =>
        invoke<StatsPage<StatsMoneyTransaction>>("get_stats_money_transactions", { query, backend, limit }),
    getStatsIdentities: () => invoke<StatsIdentities>("get_stats_identities"),
    importLogBackups: () => invoke<StatsImportResult>("import_log_backups"),
    recordWipe: (wipe: Omit<StatsWipe, "id">) => invoke<number>("record_wipe", { wipe: { id: 0, ...wipe } }),
    deleteWipe: (id: number) => invoke<void>("delete_wipe", { id }),
    clearStats: () => invoke<void>("clear_stats"),

    checkForUpdates: () => invoke<UpdateInfo | null>("check_for_updates"),
    getUpdateInfo: () => invoke<UpdateInfo | null>("get_update_info"),
    openReleasePage: () => invoke<void>("open_release_page"),
};
