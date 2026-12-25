import { source, sink } from "./lab.ts";

function uniqueTags(...lists: string[][]): string[] {
  return [...new Set(lists.flat().map((t) => t.toLowerCase()))].sort();
}

const userTags = ["Urgent", source()];
const systemTags = ["auto", "urgent"];

const all = uniqueTags(userTags, systemTags);
const system = uniqueTags(systemTags);
const seen = new Set(userTags);

sink("all", all.join(","));
sink("system", system.join(","));
sink("latest", [...seen].at(-1));
sink("size", `${seen.size} tags`);
