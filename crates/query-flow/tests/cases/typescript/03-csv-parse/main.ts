import { source, sink } from "./lab.ts";

function parseCsv(text: string): Array<Record<string, string>> {
  const [head, ...rows] = text.trim().split("\n");
  const keys = head.split(",");
  return rows.map((row) => {
    const cells = row.split(",");
    return Object.fromEntries(keys.map((k, i) => [k, cells[i]]));
  });
}

const upload = ["name,email,role", `Ada,${source()},admin`, "Linus,linus@example.org,user"].join("\n");
const records = parseCsv(upload);

sink("first-email", records[0].email);
sink("second-email", records[1].email);
sink("roles", records.map((r) => r.role).join(";"));
sink("all-rows", JSON.stringify(records));
