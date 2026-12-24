import { api } from "../lib/tauri";
import { formatDuration } from "../lib/statsRange";
import type { StatsArmour, StatsWeapon } from "../lib/statsTypes";
import { Section } from "./StatsParts";
import { PagedTable } from "./StatsTable";

const EMPTY = "Nothing recorded in this range.";

const slotLabel = (slot: string) => slot.replace(/^Armor_/, "");

const itemCell = "break-all";
const timeCell = "whitespace-nowrap tabular-nums";

/** Armour by time worn and weapons by time in hand, from Game.log. */
export function GearSection() {
    return (
        <Section title="Most used gear" hint="From Game.log, in the persistent universe. Each skin counts separately.">
            <div className="grid gap-x-8 gap-y-4 lg:grid-cols-2">
                <PagedTable<StatsArmour>
                    id="gear-armour"
                    title="Armour, by time worn"
                    empty={EMPTY}
                    load={(q, limit) => api.getStatsTable<StatsArmour>(q, { table: "armour" }, limit)}
                    rowKey={(g) => `${g.slot}:${g.item}`}
                    columns={[
                        { header: "Item", cell: (g) => g.item, className: itemCell },
                        { header: "Slot", cell: (g) => slotLabel(g.slot), className: "capitalize" },
                        { header: "Worn", cell: (g) => formatDuration(g.worn_ms), className: timeCell },
                    ]}
                />
                <PagedTable<StatsWeapon>
                    id="gear-weapons"
                    title="Weapons and tools, by time in hand"
                    empty={EMPTY}
                    load={(q, limit) => api.getStatsTable<StatsWeapon>(q, { table: "weapons" }, limit)}
                    rowKey={(g) => g.item}
                    columns={[
                        { header: "Item", cell: (g) => g.item, className: itemCell },
                        { header: "In hand", cell: (g) => formatDuration(g.held_ms), className: timeCell },
                        { header: "Carried", cell: (g) => formatDuration(g.carried_ms), className: `${timeCell} text-slate-500` },
                    ]}
                />
            </div>
        </Section>
    );
}
