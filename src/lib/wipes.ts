import type { StatsSummary, StatsWipe } from "./statsTypes";

export type WipeFlag = "auec" | "rep" | "blueprints";

/** What the stats page needs to know to describe wipes: the player filter and whether pre-wipe rows are shown. */
export interface WipeView {
    player: string;
    includePreWipe: boolean;
}

/** Wipes that affect a backend's view of `flag` in the summary's range: recorded by the selected player(s) and on or before the range end. */
export function wipesFor(summary: StatsSummary, backend: string, flag: WipeFlag, view: WipeView): StatsWipe[] {
    return (summary.wipes ?? []).filter(
        (w) => w[flag] && w.backend === backend && w.at_ms <= summary.to_ms && (!view.player || w.player === view.player),
    );
}

/** The most recent of `wipes`, when it falls inside the range, so data before it is being left out. */
export function clampingWipe(summary: StatsSummary, wipes: StatsWipe[], view: WipeView): StatsWipe | null {
    if (view.includePreWipe) return null;
    const inRange = wipes.filter((w) => w.at_ms > summary.from_ms);
    return inRange.length === 0 ? null : inRange.reduce((a, b) => (b.at_ms > a.at_ms ? b : a));
}

/** `YYYY-MM-DDTHH:mm` (UTC) for a datetime-local input. */
export function toLocalInput(ms: number): string {
    return new Date(ms).toISOString().slice(0, 16);
}

/** Reads a datetime-local value as UTC; null when blank or invalid. */
export function fromLocalInput(value: string): number | null {
    if (!value) return null;
    const ms = Date.parse(`${value}:00Z`);
    return Number.isNaN(ms) ? null : ms;
}
