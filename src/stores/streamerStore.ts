import { create } from "zustand";

const STORE_KEY = "sc-streamer-mode";

/** Applied to anything that must not be shown on stream. */
export const STREAMER_BLUR = "blur-sm select-none";

interface StreamerState {
    enabled: boolean;
    toggle: () => void;
}

function loadEnabled(): boolean {
    try {
        return localStorage.getItem(STORE_KEY) === "1";
    } catch {
        return false;
    }
}

export const useStreamerStore = create<StreamerState>((set, get) => ({
    enabled: loadEnabled(),
    toggle: () => {
        const enabled = !get().enabled;
        try {
            localStorage.setItem(STORE_KEY, enabled ? "1" : "0");
        } catch {
            // Persistence is best effort; the toggle still applies for this session.
        }
        set({ enabled });
    },
}));

// The debug and micro windows are separate pages; keep them in step when either toggles.
if (typeof window !== "undefined") {
    window.addEventListener("storage", (e) => {
        if (e.key === STORE_KEY) useStreamerStore.setState({ enabled: e.newValue === "1" });
    });
}
