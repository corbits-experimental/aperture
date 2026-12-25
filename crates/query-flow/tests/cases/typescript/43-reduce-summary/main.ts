import { source, sink } from "./lab.ts";

type Entry = { level: "info" | "error"; text: string };

const entries: Entry[] = [
  { level: "info", text: "server started" },
  { level: "error", text: `bad credentials for ${source()}` },
  { level: "info", text: "request served" },
];

const summary = entries.reduce(
  (acc, entry) => {
    acc.counts[entry.level] += 1;
    if (entry.level === "error") acc.errors.push(entry.text);
    else acc.infos.push(entry.text);
    return acc;
  },
  { counts: { info: 0, error: 0 }, errors: [] as string[], infos: [] as string[] },
);

sink("errors", summary.errors.join("\n"));
sink("infos", summary.infos.join("\n"));
sink("counts", JSON.stringify(summary.counts));
sink("snapshot", JSON.stringify(summary));
