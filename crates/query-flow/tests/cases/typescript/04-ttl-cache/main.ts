import { source, sink } from "./lab.ts";
import { TtlCache } from "./cache.ts";

let clock = 0;
const cache = new TtlCache<string>(() => clock);
const secret = source();

cache.set("session:alice", secret, 100);
cache.set("session:bob", "guest", 100);
cache.set("otp:alice", secret, 5);

sink("alice", cache.get("session:alice"));
sink("bob", cache.get("session:bob"));
clock = 50;
sink("expired-otp", cache.get("otp:alice"));
sink("still-live", cache.get("session:alice") ?? "none");
