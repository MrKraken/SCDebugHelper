import { useState } from "react";
import { Trash2 } from "lucide-react";
import { api } from "../lib/tauri";
import type { StatsIdentities, StatsSummary, StatsWipe } from "../lib/tauri";
import { formatUtcDateTime } from "../lib/statsRange";
import { fromLocalInput, toLocalInput } from "../lib/wipes";
import { Empty } from "./StatsExtras";
import { Section } from "./StatsParts";

const fieldClass =
    "rounded bg-surface-700 border border-surface-600 px-2 py-1 text-xs text-slate-100 focus:outline-none focus:border-gold";

const WIPED: { key: "auec" | "rep" | "blueprints"; label: string; hint?: string }[] = [
    { key: "auec", label: "aUEC" },
    { key: "rep", label: "Reputation", hint: "Recorded now; reputation standing isn't tracked yet, so it doesn't change any numbers" },
    { key: "blueprints", label: "Blueprints" },
];

const wipedText = (w: StatsWipe) =>
    WIPED.filter((f) => w[f.key])
        .map((f) => f.label)
        .join(", ");

function WipeForm({ players, defaultPlayer, onSaved, onCancel }: {
    players: string[];
    defaultPlayer: string;
    onSaved: () => void;
    onCancel: () => void;
}) {
    const [player, setPlayer] = useState(defaultPlayer || players[0] || "");
    const [backend, setBackend] = useState<"LIVE" | "PTU">("PTU");
    const [flags, setFlags] = useState({ auec: true, rep: true, blueprints: true });
    const [when, setWhen] = useState(() => toLocalInput(Date.now()));
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState<string | null>(null);

    const at_ms = fromLocalInput(when);
    const valid = player.trim() !== "" && at_ms !== null && (flags.auec || flags.rep || flags.blueprints);

    const save = async () => {
        if (!valid || at_ms === null) return;
        setBusy(true);
        setError(null);
        try {
            await api.recordWipe({ player: player.trim(), backend, at_ms, ...flags });
            onSaved();
        } catch (e) {
            setError(String(e));
        } finally {
            setBusy(false);
        }
    };

    return (
        <div className="space-y-3 rounded border border-surface-600 bg-surface-700/30 p-3 text-xs">
            <div className="flex flex-wrap items-end gap-3">
                <label className="space-y-1">
                    <span className="block text-slate-500">Player</span>
                    {players.length > 0 ? (
                        <select value={player} onChange={(e) => setPlayer(e.target.value)} className={fieldClass}>
                            {players.map((p) => <option key={p} value={p}>{p}</option>)}
                        </select>
                    ) : (
                        <input value={player} onChange={(e) => setPlayer(e.target.value)} className={fieldClass} />
                    )}
                </label>
                <label className="space-y-1">
                    <span className="block text-slate-500">Backend</span>
                    <select value={backend} onChange={(e) => setBackend(e.target.value as "LIVE" | "PTU")} className={fieldClass}>
                        <option value="PTU">PTU</option>
                        <option value="LIVE">LIVE (includes HOTFIX)</option>
                    </select>
                </label>
                <label className="space-y-1">
                    <span className="block text-slate-500">When (UTC)</span>
                    <input type="datetime-local" value={when} onChange={(e) => setWhen(e.target.value)} className={fieldClass} />
                </label>
            </div>
            <fieldset className="flex flex-wrap items-center gap-4">
                <legend className="sr-only">What was wiped</legend>
                <span className="text-slate-500">Wiped:</span>
                {WIPED.map((f) => (
                    <label key={f.key} className="flex items-center gap-1.5 text-slate-300" title={f.hint}>
                        <input
                            type="checkbox"
                            checked={flags[f.key]}
                            onChange={(e) => setFlags((c) => ({ ...c, [f.key]: e.target.checked }))}
                        />
                        {f.label}
                    </label>
                ))}
            </fieldset>
            {error && <p role="alert" className="text-red-400">{error}</p>}
            <div className="flex gap-2">
                <button
                    onClick={() => void save()}
                    disabled={!valid || busy}
                    className="rounded border border-gold/30 bg-gold/10 px-3 py-1 text-gold hover:bg-gold/20 disabled:opacity-50"
                >
                    {busy ? "Saving…" : "Save wipe"}
                </button>
                <button onClick={onCancel} className="rounded border border-surface-600 px-3 py-1 text-slate-300 hover:bg-surface-700">
                    Cancel
                </button>
            </div>
        </div>
    );
}

/** Record account wipes (LIVE or PTU) and review them. A wipe breaks the stats of what it reset at its date. */
export function WipesSection({ summary, identities, player, onChanged }: {
    summary: StatsSummary;
    identities: StatsIdentities | null;
    player: string;
    onChanged: () => void;
}) {
    const [adding, setAdding] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const wipes = summary.wipes ?? [];

    const remove = async (w: StatsWipe) => {
        setError(null);
        try {
            await api.deleteWipe(w.id);
            onChanged();
        } catch (e) {
            setError(String(e));
        }
    };

    return (
        <Section
            title="Wipes"
            hint="LIVE can wipe aUEC or blueprints; PTU wipes when the account is recopied. Stats start again at a wipe."
        >
            {adding ? (
                <WipeForm
                    players={identities?.players ?? []}
                    defaultPlayer={player}
                    onSaved={() => {
                        setAdding(false);
                        onChanged();
                    }}
                    onCancel={() => setAdding(false)}
                />
            ) : (
                <button
                    onClick={() => setAdding(true)}
                    className="rounded border border-surface-600 px-2 py-1 text-xs text-slate-300 hover:bg-surface-700"
                >
                    Record wipe
                </button>
            )}
            {error && <p role="alert" className="text-xs text-red-400">{error}</p>}
            {wipes.length === 0 ? (
                <Empty text="No wipes recorded." />
            ) : (
                <table className="w-full text-xs">
                    <thead className="text-left text-slate-600">
                        <tr>
                            <th className="py-1 pr-2 font-normal">When</th>
                            <th className="py-1 pr-2 font-normal">Player</th>
                            <th className="py-1 pr-2 font-normal">Backend</th>
                            <th className="py-1 pr-2 font-normal">Wiped</th>
                            <th className="py-1 font-normal"><span className="sr-only">Delete</span></th>
                        </tr>
                    </thead>
                    <tbody className="text-slate-300">
                        {wipes.map((w) => (
                            <tr key={w.id} className="border-t border-surface-700">
                                <td className="py-1 pr-2 whitespace-nowrap">{formatUtcDateTime(w.at_ms)}</td>
                                <td className="py-1 pr-2">{w.player}</td>
                                <td className="py-1 pr-2">{w.backend}</td>
                                <td className="py-1 pr-2">{wipedText(w)}</td>
                                <td className="py-1 text-right">
                                    <button
                                        onClick={() => void remove(w)}
                                        className="rounded p-1 text-slate-500 hover:bg-surface-700 hover:text-red-400"
                                        title="Delete this wipe"
                                        aria-label={`Delete the ${w.backend} wipe of ${formatUtcDateTime(w.at_ms)}`}
                                    >
                                        <Trash2 size={13} />
                                    </button>
                                </td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            )}
        </Section>
    );
}
