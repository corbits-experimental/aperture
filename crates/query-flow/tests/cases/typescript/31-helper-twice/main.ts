import { source, sink } from "./lab.ts";
import { label, pick } from "./format.ts";

const serial = source();

const serialRow = label("serial", serial);
const modelRow = label("model", "X200");

const chosen = pick<string>(undefined, serial);
const theme = pick("light", "dark");

sink("serial-row", serialRow);
sink("model-row", modelRow);
sink("chosen", chosen);
sink("theme", theme);
