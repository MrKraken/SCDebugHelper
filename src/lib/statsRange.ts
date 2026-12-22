// Pure helpers for the Stats page: UTC date ranges, duration formatting and grouping.

import type { StatsLocation, StatsPlay, StatsVehicle } from "./tauri";

export const DAY_MS = 86_400_000;

export type RangePreset = "today" | "7d" | "30d" | "month" | "all" | "custom";

export interface CustomRange {
    /** Inclusive `YYYY-MM-DD` (UTC). */
    from: string;
    to: string;
}

export interface MsRange {
    from_ms: number;
    to_ms: number;
}

export function startOfUtcDay(ms: number): number {
    return Math.floor(ms / DAY_MS) * DAY_MS;
}

/** `YYYY-MM-DD` to the UTC start of that day, or null when invalid. */
export function parseUtcDate(value: string): number | null {
    const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
    if (!m) return null;
    const [y, mo, d] = [Number(m[1]), Number(m[2]), Number(m[3])];
    const ms = Date.UTC(y, mo - 1, d);
    const check = new Date(ms);
    return check.getUTCFullYear() === y && check.getUTCMonth() === mo - 1 && check.getUTCDate() === d ? ms : null;
}

export function formatUtcDate(ms: number): string {
    return new Date(ms).toISOString().slice(0, 10);
}

/** The half-open UTC range `[from_ms, to_ms)` for a preset; null when a custom range is invalid. */
export function rangeFor(preset: RangePreset, now: number, custom?: CustomRange): MsRange | null {
    const today = startOfUtcDay(now);
    switch (preset) {
        case "today":
            return { from_ms: today, to_ms: today + DAY_MS };
        case "7d":
            return { from_ms: today - 6 * DAY_MS, to_ms: today + DAY_MS };
        case "30d":
            return { from_ms: today - 29 * DAY_MS, to_ms: today + DAY_MS };
        case "month": {
            const d = new Date(now);
            return {
                from_ms: Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), 1),
                to_ms: Date.UTC(d.getUTCFullYear(), d.getUTCMonth() + 1, 1),
            };
        }
        case "all":
            return { from_ms: 0, to_ms: today + DAY_MS };
        case "custom": {
            const from = custom ? parseUtcDate(custom.from) : null;
            const to = custom ? parseUtcDate(custom.to) : null;
            if (from === null || to === null || from > to) return null;
            return { from_ms: from, to_ms: to + DAY_MS };
        }
    }
}

/**
 * The range to show in the label. "All time" queries from 0, so its start is replaced by the first recorded
 * moment (or today when nothing is recorded); other ranges are shown as queried.
 */
export function displayRange(range: MsRange, firstMs: number | null): MsRange {
    if (range.from_ms > 0) return range;
    const from = firstMs !== null && firstMs > 0 ? firstMs : startOfUtcDay(range.to_ms - 1);
    return { from_ms: Math.min(from, range.to_ms - 1), to_ms: range.to_ms };
}

/** `3725000` becomes `1h 02m`; seconds are shown below an hour. */
export function formatDuration(ms: number): string {
    const total = Math.max(0, Math.round(ms / 1000));
    const h = Math.floor(total / 3600);
    const m = Math.floor((total % 3600) / 60);
    const s = total % 60;
    if (h > 0) return `${h}h ${String(m).padStart(2, "0")}m`;
    if (m > 0) return `${m}m ${String(s).padStart(2, "0")}s`;
    return `${s}s`;
}

/** One formatter for every date and time on the page, in the viewer's locale and time zone (built once: cheap). */
const DATE_TIME = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

export function formatDateTime(ms: number): string {
    return DATE_TIME.format(ms);
}

export interface Bar {
    key: string;
    label: string;
    ms: number;
}

export interface PlaySlice {
    key: "front_end" | "loading" | "in_game" | "untracked";
    label: string;
    ms: number;
    /** Share of the total, 0–100 (unrounded). */
    pct: number;
}

export interface PlayBreakdown {
    totalMs: number;
    slices: PlaySlice[];
    loads: { count: number; avgMs: number; longestMs: number };
}

/**
 * Splits play time into front end, loading, in game and untracked. The total is Game running, or the tracked
 * time when that is larger (states recorded without the game process being detected), so untracked never goes
 * negative and the slices always add up to 100%.
 */
export function playBreakdown(play: StatsPlay): PlayBreakdown {
    const tracked = play.front_end_ms + play.loading_ms + play.in_game_ms;
    const totalMs = Math.max(play.running_ms, tracked);
    const slice = (key: PlaySlice["key"], label: string, ms: number): PlaySlice => ({
        key,
        label,
        ms,
        pct: totalMs > 0 ? (ms / totalMs) * 100 : 0,
    });
    return {
        totalMs,
        slices: [
            slice("front_end", "Front end", play.front_end_ms),
            slice("loading", "Loading", play.loading_ms),
            slice("in_game", "In game", play.in_game_ms),
            slice("untracked", "Untracked", totalMs - tracked),
        ],
        loads: {
            count: play.loads,
            avgMs: play.loads > 0 ? play.loading_ms / play.loads : 0,
            longestMs: play.longest_load_ms,
        },
    };
}

export const ENVIRONMENTS = ["LIVE", "PTU/EPTU", "TECH-PREVIEW", "OTHER"] as const;

export type EnvKey = (typeof ENVIRONMENTS)[number];

/** Raw recorded channels behind each bucket, for filtering queries. OTHER is "everything else" (`channel_other`). */
export const ENV_CHANNELS: Record<Exclude<EnvKey, "OTHER">, string[]> = {
    LIVE: ["LIVE"],
    "PTU/EPTU": ["PTU", "EPTU"],
    "TECH-PREVIEW": ["TECH-PREVIEW"],
};

const CHANNEL_BUCKET: Record<string, EnvKey> = {
    LIVE: "LIVE",
    PTU: "PTU/EPTU",
    EPTU: "PTU/EPTU",
    "TECH-PREVIEW": "TECH-PREVIEW",
};

export interface EnvSlice {
    key: EnvKey;
    ms: number;
    /** Share of all environments, 0–100 (unrounded); 0 when there is no time. */
    pct: number;
}

/** Folds raw channel entries into the five fixed environment buckets; anything unnamed or blank is OTHER. */
export function environmentBreakdown(entries: { key: string; ms: number }[]): { totalMs: number; slices: EnvSlice[] } {
    const ms = new Map<EnvKey, number>(ENVIRONMENTS.map((e) => [e, 0]));
    for (const entry of entries) {
        const env = CHANNEL_BUCKET[entry.key.trim().toUpperCase()] ?? "OTHER";
        ms.set(env, (ms.get(env) ?? 0) + entry.ms);
    }
    const totalMs = [...ms.values()].reduce((sum, v) => sum + v, 0);
    return {
        totalMs,
        slices: ENVIRONMENTS.map((key) => ({ key, ms: ms.get(key) ?? 0, pct: totalMs > 0 ? ((ms.get(key) ?? 0) / totalMs) * 100 : 0 })),
    };
}

/** `12345` becomes `12,345`; `-400` becomes `-400`. */
export function formatCredits(n: number): string {
    return Math.round(n).toLocaleString("en-US");
}

/** `+500`, `-400`, `0`: signed credits for gains and losses. */
export function formatSignedCredits(n: number): string {
    const r = Math.round(n);
    return `${r > 0 ? "+" : ""}${r.toLocaleString("en-US")}`;
}

/** Metres as m, km (up to 1,000,000 km) or Gm. */
export function formatDistance(m: number): string {
    const abs = Math.abs(m);
    if (abs < 1_000) return `${Math.round(m)} m`;
    if (abs < 1e9) {
        const km = m / 1_000;
        return `${km.toLocaleString("en-US", { maximumFractionDigits: abs < 1e5 ? 1 : 0 })} km`;
    }
    return `${(m / 1e9).toLocaleString("en-US", { maximumFractionDigits: 2 })} Gm`;
}

export function formatSpeed(metresPerSecond: number): string {
    return `${Math.round(metresPerSecond).toLocaleString("en-US")} m/s`;
}

/** Hull lost as a percentage of one full hull; several hulls can add up past 100%. */
export function formatHullLost(permille: number): string {
    return `${(permille / 10).toLocaleString("en-US", { maximumFractionDigits: 1 })}%`;
}

/** Credits per hour of in-game time; `null` under a minute of play, where a rate means nothing. */
export function hourlyRate(net: number, inGameMs: number): number | null {
    return inGameMs >= 60_000 ? (net / inGameMs) * 3_600_000 : null;
}

export interface LinePath {
    /** SVG `points` attribute value. */
    points: string;
    min: number;
    max: number;
}

/** Scales a balance series into a `width` x `height` box (y grows downwards); `null` without points. */
export function balanceLine(series: { at_ms: number; balance: number }[], width: number, height: number): LinePath | null {
    if (series.length === 0) return null;
    const first = series[0].at_ms;
    const span = series[series.length - 1].at_ms - first;
    const balances = series.map((p) => p.balance);
    const min = Math.min(...balances);
    const max = Math.max(...balances);
    const range = max - min;
    const points = series
        .map((p) => {
            const x = span > 0 ? ((p.at_ms - first) / span) * width : width / 2;
            const y = range > 0 ? height - ((p.balance - min) / range) * height : height / 2;
            return `${x.toFixed(1)},${y.toFixed(1)}`;
        })
        .join(" ");
    return { points, min, max };
}

/** The deepest hierarchy level present, for the depth selector. */
export function maxDepth(locations: StatsLocation[]): number {
    return locations.reduce((max, l) => Math.max(max, l.path.length), 0);
}

/** Depth value that shows only the last path segment, with no breadcrumb. */
export const LAST_ITEM_DEPTH = -1;

/** The last place of a location label, which is joined with the unit separator or " > ". */
export function lastPlace(location: string | null | undefined): string | null {
    if (!location) return null;
    const parts = location.split(/\u001f| > /);
    return parts[parts.length - 1] || null;
}

/** Groups locations by their first `depth` path segments; 0 means the full path, `LAST_ITEM_DEPTH` the last segment only. */
export function groupLocations(locations: StatsLocation[], depth: number): Bar[] {
    const merged = new Map<string, Bar>();
    for (const l of locations) {
        const path = depth === LAST_ITEM_DEPTH ? l.path.slice(-1) : depth > 0 ? l.path.slice(0, depth) : l.path;
        const label = path.join(" › ");
        const existing = merged.get(label);
        if (existing) existing.ms += l.ms;
        else merged.set(label, { key: label, label, ms: l.ms });
    }
    return [...merged.values()].sort((a, b) => b.ms - a.ms || a.label.localeCompare(b.label));
}

/** `DRAK_Clipper_932106873742` becomes `#3742`; empty when there is no numeric entity id. */
export function instanceSuffix(key: string): string {
    const m = /_(\d+)$/.exec(key);
    return m ? `#${m[1].slice(-4)}` : "";
}

/** Groups vehicle time by class, or per spawned instance. Crew roles are merged. */
export function groupVehicles(vehicles: StatsVehicle[], by: "class" | "instance"): Bar[] {
    const merged = new Map<string, Bar>();
    for (const v of vehicles) {
        const key = by === "class" ? v.class : v.key;
        const label = by === "class" ? v.label : `${v.label} ${instanceSuffix(v.key)}`.trim();
        const existing = merged.get(key);
        if (existing) existing.ms += v.ms;
        else merged.set(key, { key, label, ms: v.ms });
    }
    return [...merged.values()].sort((a, b) => b.ms - a.ms || a.label.localeCompare(b.label));
}

/** Per-role totals across all vehicles (pilot, gunner, crew). */
export function groupRoles(vehicles: StatsVehicle[]): Bar[] {
    const merged = new Map<string, Bar>();
    for (const v of vehicles) {
        const key = v.role ?? "unknown";
        const existing = merged.get(key);
        if (existing) existing.ms += v.ms;
        else merged.set(key, { key, label: key, ms: v.ms });
    }
    return [...merged.values()].sort((a, b) => b.ms - a.ms);
}
