import { api } from "../lib/tauri";
import { formatDuration } from "../lib/statsRange";
import type { StatsArmour, StatsWeapon, StatsWeaponSort } from "../lib/statsTypes";
import { Section } from "./StatsParts";
import { type Column, PagedTable, SortButton, usePersisted } from "./StatsTable";

const EMPTY = "Nothing recorded in this range.";

const slotLabel = (slot: string) => slot.replace(/^Armor_/, "");

const itemCell = "break-all";
const timeCell = "whitespace-nowrap tabular-nums";

type WeaponOrder = { sort: StatsWeaponSort; desc: boolean };
const isWeaponOrder = (v: unknown): v is WeaponOrder => {
    const o = v as WeaponOrder | null;
    return typeof o === "object" && o !== null && (o.sort === "held" || o.sort === "equipped") && typeof o.desc === "boolean";
};

function WeaponTable() {
    const [order, setOrder] = usePersisted<WeaponOrder>("gear-weapons:order", { sort: "held", desc: true }, isWeaponOrder);
    // A new column starts with the longest; the same column flips.
    const sortBy = (sort: StatsWeaponSort) => setOrder({ sort, desc: order.sort === sort ? !order.desc : true });
    const timeColumn = (label: string, sort: StatsWeaponSort, ms: (g: StatsWeapon) => number): Column<StatsWeapon> => ({
        header: <SortButton label={label} column={sort} order={order} onSort={sortBy} />,
        cell: (g) => formatDuration(ms(g)),
        sort: order.sort === sort ? (order.desc ? "descending" : "ascending") : undefined,
        className: `${timeCell} ${order.sort === sort ? "" : "text-slate-500"}`,
    });
    return (
        <PagedTable<StatsWeapon>
            id="gear-weapons"
            title="Weapons and tools"
            empty={EMPTY}
            load={(q, limit) =>
                api.getStatsTable<StatsWeapon>(q, { table: "weapons", sort: order.sort, descending: order.desc }, limit)
            }
            deps={[order.sort, order.desc]}
            rowKey={(g) => g.item}
            columns={[
                { header: "Item", cell: (g) => g.item, className: itemCell },
                timeColumn("In hand", "held", (g) => g.held_ms),
                timeColumn("Equipped", "equipped", (g) => g.equipped_ms),
            ]}
        />
    );
}

/** Armour by time worn, and weapons by time in hand or equipped, from Game.log. */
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
                <WeaponTable />
            </div>
        </Section>
    );
}
