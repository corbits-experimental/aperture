import { source, sink } from "./lab.ts";

type Settings = { webhook: string; retries: number };

const live: Settings = { webhook: "https://example.com/hook", retries: 3 };
const alias = live;
const clone = { ...live };
const deep = structuredClone(live);

function updateWebhook(target: Settings, secret: string): void {
  target.webhook = `${target.webhook}?secret=${secret}`;
}

updateWebhook(alias, source());

sink("live", live.webhook);
sink("clone", clone.webhook);
sink("deep", deep.webhook);
sink("alias", alias.webhook);
