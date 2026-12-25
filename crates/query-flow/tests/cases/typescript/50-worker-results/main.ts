import { source, sink } from "./lab.ts";
import { fetchName } from "./tasks.ts";

const results = await Promise.allSettled([
  fetchName(0),
  fetchName(1, source()),
  fetchName(2),
]);

const names = results.map((result) =>
  result.status === "fulfilled" ? result.value : result.reason.message,
);

sink("failed", names[0]);
sink("second", names[1]);
sink("third", names[2]);
sink("joined", names.join(", "));
