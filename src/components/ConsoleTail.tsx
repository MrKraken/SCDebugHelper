import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { api, onLogLines, onLogReset, type LogLine } from "../lib/tauri";
import { useSettingsStore } from "../stores/settingsStore";
import { STREAMER_BLUR, useStreamerStore } from "../stores/streamerStore";

const KEEP = 5000;
const SHOW = 1000;
const HEIGHT_KEY = "dh-tail-height";
/** The level filters. Each cycles: off (neutral) → show only (green) → hide (red) → neutral. */
const LEVELS = ["Error", "Warning", "Fatal", "Assert", "Notice", "SPAM"];
type Mode = "show" | "hide";

// `<2026-12-19T08:09:38.115Z> [Level] <Tag> text`
const HEADER = /^<[^>]*>\s*(?:\[([^\]]+)\])?\s*(?:<([^>]+)>)?/;

interface Parsed {
    line: LogLine;
    level: string | null;
    tag: string | null;
}

function parse(line: LogLine): Parsed {
    const m = HEADER.exec(line.text);
    return { line, level: m?.[1] ?? null, tag: m?.[2] ?? null };
}

function tone(p: Parsed): string {
    const level = p.level?.toLowerCase() ?? "";
    if (["error", "fatal", "assert"].includes(level) || /\b(fatal|assert(ion)? failed|exception|crash)\b/i.test(p.line.text)) return "text-red-300";
    if (level === "warning" || level === "warn") return "text-amber-300";
    if (/\berror\b/i.test(p.line.text)) return "text-red-300/80";
    return "text-slate-300";
}

function Chip({ label, count, mode, onClick }: { label: string; count: number; mode: Mode | undefined; onClick: () => void }) {
    const style =
        mode === "show"
            ? "border-green-600/60 bg-green-900/30 text-green-300"
            : mode === "hide"
                ? "border-red-600/60 bg-red-900/30 text-red-300"
                : "border-surface-600 text-slate-500 hover:text-slate-300";
    return (
        <button onClick={onClick} className={`rounded border px-1.5 py-0.5 text-[10px] ${style}`} title="Click: show only · again: hide · again: reset">
            {label}
            <span className="ml-1 opacity-60">{count}</span>
        </button>
    );
}

function initialHeight(): number | null {
    try {
        const v = Number(localStorage.getItem(HEIGHT_KEY));
        return v >= 60 ? v : null;
    } catch {
        return null;
    }
}

/** The tail of the running game's Game.log: auto-scrolling, resizable, with header filters, pause and copy. */
export default function ConsoleTail({ running }: { running: boolean }) {
    const family = useSettingsStore((s) => s.settings.tail_font_family);
    const size = useSettingsStore((s) => s.settings.tail_font_size);
    const rows = useSettingsStore((s) => s.settings.tail_lines);
    const streamer = useStreamerStore((s) => s.enabled);
    const [all, setAll] = useState<Parsed[]>([]);
    const [paused, setPaused] = useState(false);
    const [frozen, setFrozen] = useState<Parsed[] | null>(null);
    const [modes, setModes] = useState<Record<string, Mode>>({});
    const [text, setText] = useState("");
    const [copied, setCopied] = useState(false);
    const box = useRef<HTMLDivElement>(null);
    const stick = useRef(true);
    const maxSeq = useRef(-1);

    const add = useCallback((lines: LogLine[]) => {
        const fresh = lines.filter((l) => l.seq > maxSeq.current);
        if (!fresh.length) return;
        maxSeq.current = fresh[fresh.length - 1].seq;
        setAll((prev) => [...prev, ...fresh.map(parse)].slice(-KEEP));
    }, []);

    useEffect(() => {
        const undo: Array<() => void> = [];
        let dead = false;
        (async () => {
            const unLines = await onLogLines(add);
            const unReset = await onLogReset(() => {
                maxSeq.current = -1;
                setAll([]);
                setFrozen(null);
            });
            if (dead) {
                unLines();
                unReset();
                return;
            }
            undo.push(unLines, unReset);
            add(await api.getLogLines());
        })();
        return () => {
            dead = true;
            undo.forEach((u) => u());
        };
    }, [add]);

    const source = paused && frozen ? frozen : all;
    const counts = useMemo(() => {
        const n = new Map<string, number>();
        for (const p of all) if (p.level) n.set(p.level.toLowerCase(), (n.get(p.level.toLowerCase()) ?? 0) + 1);
        return n;
    }, [all]);

    const shown = useMemo(() => {
        const needle = text.trim().toLowerCase();
        const entries = Object.entries(modes);
        const show = entries.filter(([, m]) => m === "show").map(([k]) => k.toLowerCase());
        const hide = entries.filter(([, m]) => m === "hide").map(([k]) => k.toLowerCase());
        return source
            .filter((p) => {
                const level = p.level?.toLowerCase() ?? null;
                if (show.length && !(level && show.includes(level))) return false;
                if (level && hide.includes(level)) return false;
                return !needle || p.line.text.toLowerCase().includes(needle);
            })
            .slice(-SHOW);
    }, [source, modes, text]);

    useEffect(() => {
        const el = box.current;
        if (el && stick.current && !paused) el.scrollTop = el.scrollHeight;
    }, [shown, paused]);

    const togglePause = () => {
        setFrozen(paused ? null : all);
        setPaused(!paused);
    };
    const cycle = (k: string) =>
        setModes((prev) => {
            const next = { ...prev };
            if (!prev[k]) next[k] = "show";
            else if (prev[k] === "show") next[k] = "hide";
            else delete next[k];
            return next;
        });
    const copy = async () => {
        try {
            await writeText(shown.map((p) => p.line.text).join("\n"));
            setCopied(true);
            setTimeout(() => setCopied(false), 1200);
        } catch (e) {
            console.error("copy:", e);
        }
    };
    const saveHeight = () => {
        const h = box.current?.offsetHeight;
        if (!h) return;
        try {
            localStorage.setItem(HEIGHT_KEY, String(h));
        } catch {
            /* best effort */
        }
    };

    const lineHeight = Math.round(size * 1.4);
    const startHeight = initialHeight() ?? rows * lineHeight + 12;

    return (
        <div className="rounded border border-surface-600 bg-surface-800/60">
            <div className="flex flex-wrap items-center gap-1.5 border-b border-surface-600 px-2 py-1.5">
                <span className="mr-1 text-[10px] uppercase tracking-wider text-slate-500">Game.log</span>
                {LEVELS.map((k) => (
                    <Chip key={k} label={k} count={counts.get(k.toLowerCase()) ?? 0} mode={modes[k]} onClick={() => cycle(k)} />
                ))}
                {Object.keys(modes).length > 0 && (
                    <button onClick={() => setModes({})} className="text-[10px] text-slate-500 underline hover:text-slate-300">
                        reset
                    </button>
                )}
                <input
                    value={text}
                    onChange={(e) => setText(e.target.value)}
                    placeholder="filter text"
                    className="ml-auto w-28 rounded border border-surface-600 bg-surface-700 px-1.5 py-0.5 text-[11px] text-slate-100 focus:border-gold focus:outline-none"
                />
                <button onClick={togglePause} className={`rounded border px-1.5 py-0.5 text-[10px] ${paused ? "border-amber-600/60 text-amber-300" : "border-surface-600 text-slate-400 hover:text-slate-200"}`}>
                    {paused ? "Resume" : "Pause"}
                </button>
                <button onClick={() => void copy()} className="rounded border border-surface-600 px-1.5 py-0.5 text-[10px] text-slate-400 hover:text-slate-200">
                    {copied ? "Copied" : "Copy"}
                </button>
            </div>
            <div
                ref={box}
                onScroll={(e) => {
                    const el = e.currentTarget;
                    stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
                }}
                onMouseUp={saveHeight}
                className={`overflow-auto whitespace-pre px-2 py-1 ${streamer ? STREAMER_BLUR : ""}`}
                style={{ height: startHeight, minHeight: 60, resize: "vertical", fontFamily: family, fontSize: size, lineHeight: `${lineHeight}px` }}
            >
                {shown.length === 0 ? (
                    <span className="text-slate-600">
                        {running ? (all.length ? "No lines match the filter." : "Waiting for log output…") : "Waiting for the game. The tail follows Game.log while Star Citizen is running."}
                    </span>
                ) : (
                    shown.map((p) => (
                        <div key={p.line.seq} className={tone(p)}>
                            {p.line.text}
                        </div>
                    ))
                )}
            </div>
        </div>
    );
}
