import type { StatsMoneyBreakdown, StatsMoneyCategory, StatsMoneyTransaction, StatsSummary } from "../lib/tauri";
import { formatCredits, formatSignedCredits, formatUtcDateTime, lastPlace } from "../lib/statsRange";
import { Empty, KV, th } from "./StatsExtras";
import { Section } from "./StatsParts";

const CATEGORY_LABEL: Record<StatsMoneyCategory, string> = {
    contract_payout: "Contract payouts",
    purchase: "Purchases",
    sale: "Sales",
    rental: "Rentals",
    refinery: "Refinery",
    insurance_claim: "Insurance claims",
    refuel: "Refuel (likely)",
    rrr_fee_likely: "RRR fees (likely)",
    other: "Unexplained",
    unclassified: "Not yet classified",
};

/** Inferred categories are a good guess, not a log-confirmed fact. */
const LIKELY: StatsMoneyCategory[] = ["rrr_fee_likely", "refuel"];

const shipName = (v: string) => v.replace(/_\d+$/, "").replace(/_/g, " ");

function Badge({ t }: { t: StatsMoneyTransaction }) {
    const likely = t.source === "inferred";
    const confirmed = t.source === "log";
    return (
        <span
            className={`rounded px-1.5 py-0.5 text-[10px] uppercase tracking-wider ${confirmed
                ? "bg-green-500/10 text-green-400"
                : likely
                    ? "bg-amber-500/10 text-amber-400"
                    : "bg-surface-700 text-slate-500"}`}
            title={confirmed ? "Confirmed by Game.log" : likely ? "Inferred: lost while seated in a ship" : "No explanation found"}
        >
            {confirmed ? "confirmed" : likely ? "likely" : "unknown"}
        </span>
    );
}

function BreakdownBody({ b }: { b: StatsMoneyBreakdown }) {
    const rrr = b.rrr;
    return (
        <>
            <div className="grid gap-x-8 gap-y-4 md:grid-cols-3">
                <div className="space-y-1.5">
                    {b.categories.map((c) => {
                        const net = c.gained - c.spent;
                        return (
                            <KV
                                key={c.category}
                                label={`${CATEGORY_LABEL[c.category] ?? c.category} (${c.count})`}
                                value={formatSignedCredits(net)}
                                tone={LIKELY.includes(c.category) ? undefined : net > 0 ? "good" : net < 0 ? "bad" : undefined}
                                hint={c.confirmed > 0 ? `${c.confirmed} of ${c.count} confirmed by Game.log` : "Not confirmed by Game.log"}
                            />
                        );
                    })}
                </div>
                <div className="space-y-1.5">
                    <h3 className="text-[11px] uppercase tracking-wider text-slate-600">Contract payouts</h3>
                    {b.payouts.count === 0 ? (
                        <Empty text="No payouts matched to a completed mission." />
                    ) : (
                        <>
                            <KV label="Paid" value={formatSignedCredits(b.payouts.total)} tone="good" />
                            <KV label="Average" value={formatCredits(b.payouts.average)} hint={`${b.payouts.count} contracts`} />
                            <KV label="Biggest" value={formatCredits(b.payouts.biggest)} />
                        </>
                    )}
                </div>
                <div className="space-y-1.5">
                    <h3 className="text-[11px] uppercase tracking-wider text-slate-600">RRR fees (likely)</h3>
                    {rrr.count === 0 ? (
                        <Empty text="No losses while seated in a ship." />
                    ) : (
                        <>
                            <KV label="Spent" value={formatSignedCredits(-rrr.spent)} hint={`${rrr.count} charges`} />
                            {rrr.vehicles.slice(0, 6).map((v) => (
                                <KV key={v.class} label={v.label || shipName(v.class)} value={formatCredits(v.spent)} hint={`${v.count} charges`} />
                            ))}
                        </>
                    )}
                </div>
            </div>

            {b.transactions.length > 0 && (
                <table className="w-full text-xs">
                    <thead className="text-left text-slate-600">
                        <tr>
                            <th className={th}>When</th>
                            <th className={th}>Change</th>
                            <th className={th}>What</th>
                            <th className={th}>Detail</th>
                            <th className="py-1 font-normal">Where</th>
                        </tr>
                    </thead>
                    <tbody className="text-slate-300">
                        {b.transactions.map((t, i) => (
                            <tr key={`${t.at_ms}-${i}`} className="border-t border-surface-700">
                                <td className="py-1 pr-2 whitespace-nowrap">{formatUtcDateTime(t.at_ms)}</td>
                                <td className={`py-1 pr-2 tabular-nums whitespace-nowrap ${t.delta >= 0 ? "text-green-400" : "text-red-400"}`}>
                                    {formatSignedCredits(t.delta)}
                                </td>
                                <td className="py-1 pr-2 whitespace-nowrap">
                                    {CATEGORY_LABEL[t.category] ?? t.category} <Badge t={t} />
                                </td>
                                <td className="py-1 pr-2">{t.label ?? (t.vehicle ? shipName(t.vehicle) : "—")}</td>
                                <td className="py-1">{lastPlace(t.location) ?? "—"}</td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            )}
        </>
    );
}

export function MoneyBreakdownSection({ summary }: { summary: StatsSummary }) {
    const shown = (summary.economy_backends ?? []).filter((e) => e.changes > 0 && e.breakdown.categories.length > 0);
    if (shown.length === 0) return null;
    return (
        <Section
            title="aUEC breakdown"
            hint="Contract payouts and purchases are matched to Game.log; a loss while seated in a ship that nothing else explains is very likely a repair, rearm or refuel fee"
        >
            {shown.map((e) => (
                <div key={e.backend} className="space-y-3">
                    {shown.length > 1 && <h3 className="text-[11px] uppercase tracking-wider text-slate-600">{e.backend || "Unknown environment"}</h3>}
                    <BreakdownBody b={e.breakdown} />
                </div>
            ))}
        </Section>
    );
}
