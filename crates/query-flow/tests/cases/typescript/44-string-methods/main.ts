import { source, sink } from "./lab.ts";

const header = `Bearer ${source()}; scope=read`;

const [credential] = header.split("; ");
const token = credential.slice("Bearer ".length);
const scheme = credential.split(" ")[0];
const firstPair = header.split("=")[0];

const display = token.toUpperCase();
const aligned = token.padStart(40, ".");

sink("token", display);
sink("scheme", scheme);
sink("first-pair", firstPair);
sink("padded", aligned);
