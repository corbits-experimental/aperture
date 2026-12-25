import { source, sink } from "./lab.ts";
import { PlainFormatter, RedactingFormatter, type Formatter } from "./formatters.ts";

const input = `  ${source()}  `;

const plain: Formatter = new PlainFormatter();
const safe: Formatter = new RedactingFormatter();

const consoleLine = plain.format("dave", input);
const fileLine = safe.format("dave", input);
const swapped = safe.format(input, "hello");

sink("console", consoleLine);
sink("file", fileLine);
sink("swapped", swapped);
