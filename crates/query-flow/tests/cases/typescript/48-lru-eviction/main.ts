import { source, sink } from "./lab.ts";
import { Lru } from "./lru.ts";

const cache = new Lru(2);
cache.put("first", source());
const before = cache.values();
cache.put("second", "beta");
cache.put("third", "gamma");

sink("before", before);
sink("after", cache.values());
sink("evicted", cache.evicted.join(","));
