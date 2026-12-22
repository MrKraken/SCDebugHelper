import { useEffect, useState, type ReactNode } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { METRICS } from "../components/Perf";
import { api, type Settings } from "../lib/tauri";
import { useSettingsStore } from "../stores/settingsStore";
import { useStatsStore } from "../stores/statsStore";
import { STREAMER_BLUR, useStreamerStore } from "../stores/streamerStore";

const inputClass =
    "w-full rounded bg-surface-700 border border-surface-600 px-2 py-1 text-xs text-slate-100 focus:outline-none focus:border-gold";
const buttonClass = "rounded border border-surface-600 px-2 py-1 text-xs text-slate-300 hover:text-slate-100 hover:bg-surface-700/60";

const UI_FONTS = [
    "'Segoe UI', system-ui, sans-serif",
    "Arial, sans-serif",
    "Verdana, sans-serif",
    "'Trebuchet MS', sans-serif",
    "Calibri, sans-serif",
    "Consolas, 'Cascadia Mono', monospace",
];

const FONTS = [
    "Consolas, 'Cascadia Mono', monospace",
    "'Cascadia Code', Consolas, monospace",
    "'Courier New', monospace",
    "'Segoe UI', system-ui, sans-serif",
];

function Section({ title, children }: { title: string; children: ReactNode }) {
    return (
        <section className="rounded border border-surface-600 bg-surface-800/60">
            <h3 className="border-b border-surface-600 px-3 py-1.5 text-[10px] uppercase tracking-wider text-slate-500">{title}</h3>
            <div className="space-y-2.5 px-3 py-3">{children}</div>
        </section>
    );
}

function Toggle({ label, hint, checked, onChange }: { label: string; hint?: string; checked: boolean; onChange: (v: boolean) => void }) {
    return (
        <label className="flex cursor-pointer items-start gap-2 text-xs">
            <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} className="mt-0.5 accent-[#C49636]" />
            <span>
                <span className="text-slate-200">{label}</span>
                {hint && <span className="block text-[11px] text-slate-500">{hint}</span>}
            </span>
        </label>
    );
}

function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
    return (
        <div>
            <label className="mb-1 block text-[11px] text-slate-400">{label}</label>
            {children}
            {hint && <p className="mt-1 text-[11px] text-slate-600">{hint}</p>}
        </div>
    );
}

/** A text field that saves when it loses focus or Enter is pressed, not on every keystroke. */
function TextField({ value, onCommit, placeholder, type = "text", list, blur }: { value: string; onCommit: (v: string) => void; placeholder?: string; type?: string; list?: string; blur?: boolean }) {
    const [draft, setDraft] = useState(value);
    useEffect(() => setDraft(value), [value]);
    const commit = () => draft !== value && onCommit(draft);
    return (
        <input
            type={type}
            list={list}
            value={draft}
            placeholder={placeholder}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={commit}
            onKeyDown={(e) => e.key === "Enter" && (e.currentTarget.blur(), undefined)}
            className={`${inputClass} ${blur ? STREAMER_BLUR : ""}`}
        />
    );
}

function NumberField({ value, min, max, onCommit }: { value: number; min: number; max: number; onCommit: (v: number) => void }) {
    return (
        <TextField
            type="number"
            value={String(value)}
            onCommit={(v) => {
                const n = Math.round(Number(v));
                if (Number.isFinite(n)) onCommit(Math.min(max, Math.max(min, n)));
            }}
        />
    );
}

export default function SettingsView() {
    const settings = useSettingsStore((s) => s.settings);
    const update = useSettingsStore((s) => s.update);
    const status = useStatsStore((s) => s.status);
    const streamer = useStreamerStore((s) => s.enabled);
    const toggleStreamer = useStreamerStore((s) => s.toggle);
    const [defaultPath, setDefaultPath] = useState("");
    const [confirmClear, setConfirmClear] = useState(false);
    const [note, setNote] = useState<string | null>(null);
    const [updateNote, setUpdateNote] = useState<string | null>(null);
    const [checking, setChecking] = useState(false);
    const set = (partial: Partial<Settings>) => void update(partial);

    const checkNow = async () => {
        setChecking(true);
        setUpdateNote(null);
        try {
            const found = await api.checkForUpdates();
            setUpdateNote(found ? `Version ${found.version} is available.` : "You are up to date.");
        } catch (e) {
            setUpdateNote(`Could not check for updates: ${String(e)}`);
        }
        setChecking(false);
    };

    useEffect(() => {
        void api.defaultDbPath().then(setDefaultPath);
    }, []);

    const pickDb = async (create: boolean) => {
        const filters = [{ name: "SQLite database", extensions: ["db", "sqlite", "sqlite3"] }];
        const picked = create
            ? await save({ title: "New statistics database", defaultPath: "stats.db", filters })
            : await open({ title: "Open statistics database", multiple: false, directory: false, filters });
        if (typeof picked === "string") set({ stats_db_path: picked });
    };

    const addRoot = async () => {
        const picked = await open({ title: "Add a game channel folder (e.g. …\\StarCitizen\\LIVE)", directory: true, multiple: false });
        if (typeof picked === "string" && !settings.search_roots.includes(picked)) set({ search_roots: [...settings.search_roots, picked] });
    };

    const clear = async () => {
        try {
            await api.clearStats();
            setNote("Recorded history cleared.");
        } catch (e) {
            setNote(`Could not clear history: ${String(e)}`);
        }
        setConfirmClear(false);
    };

    const toggleMetric = (key: string, on: boolean) => {
        const next = METRICS.map((m) => m.key).filter((k) => (k === key ? on : settings.micro_metrics.includes(k)));
        set({ micro_metrics: next });
    };

    return (
        <div className="h-full overflow-y-auto">
            <div className="space-y-3 p-3">
                <Section title="Windows and startup">
                    <Toggle label="Streamer mode" hint="Blurs the username, shard, file paths and the Game.log tail." checked={streamer} onChange={() => toggleStreamer()} />
                    <Toggle label="Start with Windows" hint="Launches hidden in the tray and begins listening straight away." checked={settings.run_at_boot} onChange={(v) => set({ run_at_boot: v })} />
                    <Toggle label="Pin the debug window above other applications" checked={settings.pinned} onChange={(v) => set({ pinned: v })} />
                    <Toggle label="Pin the micro window above other applications" checked={settings.micro_pinned} onChange={(v) => set({ micro_pinned: v })} />
                    <Toggle label="Show the micro window" checked={settings.micro_open} onChange={(v) => set({ micro_open: v })} />
                    <Toggle label="Open this window when launched at boot" hint="Otherwise a boot launch stays in the tray. The micro window reopens if it was open." checked={settings.open_main_on_launch} onChange={(v) => set({ open_main_on_launch: v })} />
                </Section>

                <Section title="Close behaviour">
                    <p className="text-[11px] text-slate-500">What the X button on this window does.</p>
                    <div className="space-y-2">
                        <label className="flex cursor-pointer items-start gap-2 text-xs">
                            <input type="radio" name="close_behaviour" checked={settings.close_behaviour === "tray"} onChange={() => set({ close_behaviour: "tray" })} className="mt-0.5 accent-[#C49636]" />
                            <span>
                                <span className="text-slate-200">Minimise to Tray</span>
                                <span className="block text-[11px] text-slate-500">The window hides; the tray runner keeps listening and recording.</span>
                            </span>
                        </label>
                        <label className="flex cursor-pointer items-start gap-2 text-xs">
                            <input type="radio" name="close_behaviour" checked={settings.close_behaviour === "quit"} onChange={() => set({ close_behaviour: "quit" })} className="mt-0.5 accent-[#C49636]" />
                            <span>
                                <span className="text-slate-200">Close App</span>
                                <span className="block text-[11px] text-amber-400/80">Warning: this closes the tray runner and stops recording data if enabled.</span>
                            </span>
                        </label>
                    </div>
                </Section>

                <Section title="Updates">
                    <Toggle
                        label="Check for updates at launch"
                        hint="Off by default. When on, the app makes one HTTPS request to api.github.com for the latest release version. Nothing else is sent, and nothing is downloaded or installed."
                        checked={settings.check_updates}
                        onChange={(v) => set({ check_updates: v })}
                    />
                    <div className="flex items-center gap-2">
                        <button className={buttonClass} disabled={checking} onClick={() => void checkNow()}>
                            {checking ? "Checking…" : "Check now"}
                        </button>
                        {updateNote && <span className="text-[11px] text-slate-500">{updateNote}</span>}
                    </div>
                </Section>

                <Section title="Micro window">
                    <Toggle label="Show a VRAM bar" hint="Adds a bar under the values. The layout itself follows the window shape: wide is a row, tall is a column." checked={!settings.micro_compact} onChange={(v) => set({ micro_compact: !v })} />
                    <div className="grid grid-cols-2 gap-x-3 gap-y-1.5">
                        {METRICS.map((m) => (
                            <Toggle key={m.key} label={m.label} checked={settings.micro_metrics.includes(m.key)} onChange={(v) => toggleMetric(m.key, v)} />
                        ))}
                    </div>
                </Section>

                <Section title="Interface text (this window)">
                    <div className="grid grid-cols-2 gap-3">
                        <Field label="Text size (%)" hint="Also the A− / A+ buttons in the header.">
                            <NumberField value={settings.ui_scale} min={60} max={200} onCommit={(v) => set({ ui_scale: v })} />
                        </Field>
                        <Field label="Font" hint="Any installed font, as a CSS font-family list.">
                            <TextField value={settings.ui_font_family} list="dh-ui-fonts" onCommit={(v) => set({ ui_font_family: v })} />
                            <datalist id="dh-ui-fonts">
                                {UI_FONTS.map((f) => (
                                    <option key={f} value={f} />
                                ))}
                            </datalist>
                        </Field>
                    </div>
                    <button className={buttonClass} onClick={() => set({ ui_scale: 100, ui_font_family: "'Segoe UI', system-ui, sans-serif" })}>Reset</button>
                </Section>

                <Section title="Console tail">
                    <Toggle label="Show the Game.log tail on the Debug tab" checked={settings.tail_visible} onChange={(v) => set({ tail_visible: v })} />
                    <div className="grid grid-cols-2 gap-3">
                        <Field label="Visible lines (initial height)">
                            <NumberField value={settings.tail_lines} min={1} max={200} onCommit={(v) => set({ tail_lines: v })} />
                        </Field>
                        <Field label="Font size (px)">
                            <NumberField value={settings.tail_font_size} min={8} max={32} onCommit={(v) => set({ tail_font_size: v })} />
                        </Field>
                    </div>
                    <Field label="Font" hint="Any installed font, as a CSS font-family list.">
                        <TextField value={settings.tail_font_family} list="dh-fonts" onCommit={(v) => set({ tail_font_family: v })} />
                        <datalist id="dh-fonts">
                            {FONTS.map((f) => (
                                <option key={f} value={f} />
                            ))}
                        </datalist>
                    </Field>
                </Section>

                <Section title="Game connection">
                    <Field label="Telemetry address" hint="The game's local gRPC server.">
                        <TextField value={settings.telemetry_address} onCommit={(v) => set({ telemetry_address: v })} />
                    </Field>
                    <Toggle label="Detect the passphrase from the game profile" checked={settings.telemetry_auto_passphrase} onChange={(v) => set({ telemetry_auto_passphrase: v })} />
                    <Field label="Passphrase" hint="Used when detection is off or finds nothing.">
                        <TextField type="password" value={settings.telemetry_passphrase} onCommit={(v) => set({ telemetry_passphrase: v })} />
                    </Field>
                    <Field label="Extra game folders" hint="Channel folders (e.g. …\StarCitizen\PTU) searched for the profile when the game isn't running.">
                        <div className="space-y-1">
                            {settings.search_roots.map((r) => (
                                <div key={r} className="flex items-center gap-2 text-xs text-slate-300">
                                    <span className={`min-w-0 flex-1 truncate ${streamer ? STREAMER_BLUR : ""}`} title={streamer ? undefined : r}>{r}</span>
                                    <button className={buttonClass} onClick={() => set({ search_roots: settings.search_roots.filter((x) => x !== r) })}>Remove</button>
                                </div>
                            ))}
                            <button className={buttonClass} onClick={() => void addRoot()}>Add folder…</button>
                        </div>
                    </Field>
                </Section>

                <Section title="Recording">
                    <Toggle label="Record statistics" hint="Stores what the game reports into a SQLite database for the Stats tab." checked={settings.stats_enabled} onChange={(v) => set({ stats_enabled: v })} />
                    <div className="space-y-2 pl-5">
                        <Toggle label="Store live telemetry (gRPC)" checked={settings.record_telemetry} onChange={(v) => set({ record_telemetry: v })} />
                        <Toggle label="Store Game.log events" checked={settings.record_game_log} onChange={(v) => set({ record_game_log: v })} />
                    </div>
                    <Field label="Database file" hint={`Empty uses the shared default${streamer ? "" : `: ${defaultPath || "…"}`}. Apps pointed at the same file take turns recording.`}>
                        <TextField blur={streamer} value={settings.stats_db_path} placeholder={defaultPath} onCommit={(v) => set({ stats_db_path: v })} />
                        <div className="mt-1.5 flex gap-2">
                            <button className={buttonClass} onClick={() => void pickDb(false)}>Browse…</button>
                            <button className={buttonClass} onClick={() => void pickDb(true)}>New file…</button>
                            <button className={buttonClass} onClick={() => set({ stats_db_path: "" })}>Use default</button>
                        </div>
                    </Field>
                    <Field label="Keep history for (days, 0 = forever)">
                        <NumberField value={settings.stats_retention_days} min={0} max={36500} onCommit={(v) => set({ stats_retention_days: v })} />
                    </Field>
                    {status?.error && <p className={`rounded border border-red-900/60 bg-red-950/30 px-2 py-1.5 text-[11px] text-red-300 ${streamer ? STREAMER_BLUR : ""}`}>{status.error}</p>}
                    <div className="flex items-center gap-2">
                        {confirmClear ? (
                            <>
                                <span className="text-xs text-slate-400">Delete all recorded history in this database?</span>
                                <button className={`${buttonClass} !text-red-300`} onClick={() => void clear()}>Delete</button>
                                <button className={buttonClass} onClick={() => setConfirmClear(false)}>Cancel</button>
                            </>
                        ) : (
                            <button className={buttonClass} onClick={() => setConfirmClear(true)}>Clear history…</button>
                        )}
                        {note && <span className="text-[11px] text-slate-500">{note}</span>}
                    </div>
                </Section>
            </div>
        </div>
    );
}
