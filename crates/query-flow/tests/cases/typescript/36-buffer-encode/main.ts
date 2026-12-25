import { source, sink } from "./lab.ts";
import { Buffer } from "node:buffer";

const payload = source();
const header = Buffer.from("v1|", "utf8");
const body = Buffer.from(payload, "utf8");
const frame = Buffer.concat([header, body]);

const scratch = Buffer.alloc(64);
scratch.write(payload, "utf8");
scratch.fill(0);

sink("frame", frame.toString("utf8"));
sink("header", header.toString("utf8"));
sink("scratch", scratch.toString("utf8"));
sink("tail", frame.subarray(header.length).toString("utf8"));
