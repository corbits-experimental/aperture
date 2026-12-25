import { source, sink } from "./lab.ts";
import { EventEmitter } from "node:events";

const bus = new EventEmitter();
const audit: string[] = [];
const metrics: number[] = [];
const pendingChecks: string[] = [];

bus.on("login", (user: { name: string; password: string }) => {
  audit.push(`login:${user.name}`);
});

bus.on("login", (user: { name: string; password: string }) => {
  metrics.push(user.password.length);
});

bus.on("login", ({ password }: { password: string }) => {
  pendingChecks.push(password);
});

bus.on("logout", (name: string) => {
  audit.push(`logout:${name}`);
});

bus.emit("login", { name: "carol", password: source() });
bus.emit("logout", "carol");

sink("audit", audit.join("\n"));
sink("metrics", metrics.join(","));
sink("checks", pendingChecks.join(","));
