import { source, sink } from "./lab.ts";
import { mkdtemp, readFile, writeFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const dir = await mkdtemp(join(tmpdir(), "case-"));
const credentials = join(dir, "credentials");
const settings = join(dir, "settings");

await writeFile(credentials, `key=${source()}\n`);
await writeFile(settings, "color=blue\n");

const loadedCredentials = await readFile(credentials, "utf8");
const loadedSettings = await readFile(settings, "utf8");

sink("credentials", loadedCredentials);
sink("settings", loadedSettings);
sink("location", credentials);

await rm(dir, { recursive: true, force: true });
