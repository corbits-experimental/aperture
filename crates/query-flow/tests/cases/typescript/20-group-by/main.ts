import { source, sink } from "./lab.ts";

type Order = { customer: string; region: string; note: string; total: number };

const orders: Order[] = [
  { customer: "ivan", region: "north", note: "gift", total: 40 },
  { customer: "judy", region: "south", note: source(), total: 75 },
  { customer: "ken", region: "north", note: "rush", total: 12 },
];

const byRegion = new Map<string, Order[]>();
for (const order of orders) {
  const bucket = byRegion.get(order.region) ?? [];
  bucket.push(order);
  byRegion.set(order.region, bucket);
}

const notes = (region: string) => (byRegion.get(region) ?? []).map((o) => o.note).join("|");

sink("south", notes("south"));
sink("north", notes("north"));
sink("south-total", String(byRegion.get("south")?.reduce((sum, o) => sum + o.total, 0)));
sink("all-regions", JSON.stringify([...byRegion]));
