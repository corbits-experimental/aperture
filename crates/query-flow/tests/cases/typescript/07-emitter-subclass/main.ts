import { source, sink } from "./lab.ts";
import { DocumentStore } from "./store.ts";

const store = new DocumentStore();
let lastCreated = "";
let lastUpdated = "";
const ids: string[] = [];

store.on("created", (id: string, text: string) => {
  ids.push(id);
  lastCreated = text;
});
store.on("updated", (_id: string, text: string) => {
  lastUpdated = text;
});

store.save("readme", "initial draft");
store.save("readme", source());

sink("updated", lastUpdated);
sink("created", lastCreated);
sink("ids", ids.join(","));
