import { create } from "zustand";
import { api, onTelemetryState, type TelemetrySnapshot } from "../lib/tauri";

/** Rolling history for the sparklines: one point per snapshot, roughly 4 per second. */
export interface Point {
    t: number;
    fps: number | null;
    frame: number;
    ping: number | null;
    loss: number | null;
}

export const HISTORY_SECONDS = 300;
const MAX_POINTS = HISTORY_SECONDS * 4;

interface TelemetryState {
    snapshot: TelemetrySnapshot | null;
    history: Point[];
    /** Subscribes to snapshots and loads the current one. Safe to call repeatedly. */
    start: () => Promise<void>;
}

let started = false;

export const useTelemetryStore = create<TelemetryState>((set, get) => ({
    snapshot: null,
    history: [],

    start: async () => {
        if (started) return;
        started = true;
        await onTelemetryState((snapshot) => {
            const d = snapshot.debug;
            const live = snapshot.status === "online" && d !== null;
            const history = live
                ? [
                      ...get().history.slice(-(MAX_POINTS - 1)),
                      { t: Date.now(), fps: d.fps, frame: d.frame_time_ms, ping: d.ping_ms, loss: d.packet_loss_percent },
                  ]
                : get().history;
            set({ snapshot, history });
        });
        const initial = await api.getSnapshot();
        if (initial) set({ snapshot: initial });
    },
}));
