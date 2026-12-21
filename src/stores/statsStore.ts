import { create } from "zustand";
import { api, onSettingsChanged, type StatsStatus } from "../lib/tauri";

interface StatsState {
    status: StatsStatus | null;
    refreshStatus: () => Promise<void>;
}

let listening = false;

export const useStatsStore = create<StatsState>((set, get) => ({
    status: null,
    refreshStatus: async () => {
        if (!listening) {
            listening = true;
            // The recorder is (re)started when settings change, so refresh the status after each change.
            await onSettingsChanged(() => setTimeout(() => void get().refreshStatus(), 300));
        }
        try {
            set({ status: await api.getStatsStatus() });
        } catch {
            /* keep the previous status */
        }
    },
}));
