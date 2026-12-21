import { useEffect, useRef, useState } from "react";
import { useSettingsStore } from "../stores/settingsStore";
import { PinIcon } from "./Icons";

/** A pin button whose dropdown pins each window separately. */
export default function PinMenu() {
    const pinned = useSettingsStore((s) => s.settings.pinned);
    const microPinned = useSettingsStore((s) => s.settings.micro_pinned);
    const update = useSettingsStore((s) => s.update);
    const [open, setOpen] = useState(false);
    const root = useRef<HTMLDivElement>(null);

    useEffect(() => {
        if (!open) return;
        const away = (e: MouseEvent) => !root.current?.contains(e.target as Node) && setOpen(false);
        const esc = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
        window.addEventListener("mousedown", away);
        window.addEventListener("keydown", esc);
        return () => {
            window.removeEventListener("mousedown", away);
            window.removeEventListener("keydown", esc);
        };
    }, [open]);

    const any = pinned || microPinned;
    return (
        <div ref={root} className="relative">
            <button
                onClick={() => setOpen(!open)}
                title="Keep windows above other applications"
                aria-expanded={open}
                className={`flex h-6 w-6 items-center justify-center rounded border ${any ? "border-gold/40 bg-gold/10 text-gold" : "border-surface-600 text-slate-500 hover:text-slate-300"}`}
            >
                <PinIcon />
            </button>
            {open && (
                <div className="absolute right-0 top-8 z-20 w-48 rounded border border-surface-600 bg-surface-800 p-2 shadow-lg">
                    <div className="mb-1 text-[10px] uppercase tracking-wider text-slate-500">Pin on top</div>
                    <label className="flex cursor-pointer items-center gap-2 py-0.5 text-xs text-slate-200">
                        <input type="checkbox" checked={pinned} onChange={(e) => void update({ pinned: e.target.checked })} className="accent-[#C49636]" />
                        Debug window
                    </label>
                    <label className="flex cursor-pointer items-center gap-2 py-0.5 text-xs text-slate-200">
                        <input type="checkbox" checked={microPinned} onChange={(e) => void update({ micro_pinned: e.target.checked })} className="accent-[#C49636]" />
                        Micro window
                    </label>
                </div>
            )}
        </div>
    );
}
