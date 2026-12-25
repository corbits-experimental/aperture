import { source, sink } from "./lab.ts";
import { commands } from "./commands.ts";

function run(line: string): string {
  const [name, ...args] = line.split(" ");
  const command = commands[name];
  return command ? command(args) : "unknown command";
}

const user = source();

sink("echo", run(`echo from ${user}`));
sink("count", run(`count ${user} two`));
sink("first", run(`first ${user} admin`));
sink("unknown", run(`delete ${user}`));
