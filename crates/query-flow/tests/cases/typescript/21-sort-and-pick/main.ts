import { source, sink } from "./lab.ts";

interface Ticket {
  priority: number;
  summary: string;
}

const tickets: Ticket[] = [
  { priority: 2, summary: "typo on landing page" },
  { priority: 9, summary: `outage: ${source()}` },
  { priority: 5, summary: "slow dashboard" },
];

const ranked = [...tickets].sort((a, b) => b.priority - a.priority);
const [urgent, ...rest] = ranked;

sink("urgent", urgent.summary);
sink("rest", rest.map((t) => t.summary).join("; "));
sink("original-first", tickets[0].summary);
sink("filtered", tickets.filter((t) => t.priority > 4).map((t) => t.summary).join("; "));
