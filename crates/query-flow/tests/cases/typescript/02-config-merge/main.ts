import { source, sink } from "./lab.ts";
import { defaults, merge } from "./config.ts";

const fromEnv = { token: source(), host: "api.internal" };
const config = merge(defaults, fromEnv);

function connectionString(c: typeof config): string {
  return `https://${c.host}:${c.port}`;
}

function authHeader(c: typeof config): string {
  return `Bearer ${c.token}`;
}

sink("auth", authHeader(config));
sink("url", connectionString(config));
sink("banner", config.banner);
sink("defaults", defaults.token);
