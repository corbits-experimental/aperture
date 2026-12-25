import { source, sink } from "./lab.ts";
import { flags } from "./flags.ts";

const visitor = source();

let trackedName = visitor;
if (flags.anonymize) {
  trackedName = "visitor";
}

let debugName = visitor;
if (flags.verbose) {
  debugName = "(verbose)";
}

const greeting = flags.verbose ? "Hello there" : `Hello ${visitor}`;

sink("tracked", trackedName);
sink("debug", debugName);
sink("greeting", greeting);
