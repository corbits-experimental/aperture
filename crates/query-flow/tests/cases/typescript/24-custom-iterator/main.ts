import { source, sink } from "./lab.ts";
import { History } from "./ring.ts";

const short = new History(2);
const long = new History(10);
const command = `export KEY=${source()}`;

for (const line of [command, "ls -la", "git status"]) {
  short.add(line);
  long.add(line);
}

sink("long", [...long].join("\n"));
sink("short", Array.from(short).join("\n"));
