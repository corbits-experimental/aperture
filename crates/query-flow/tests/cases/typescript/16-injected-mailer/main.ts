import { source, sink } from "./lab.ts";
import { Mailer, MemoryTransport } from "./services.ts";

const primary = new MemoryTransport();
const backup = new MemoryTransport();

const resets = new Mailer(primary);
const notices = new Mailer(backup);

const link = `https://example.com/reset?t=${source()}`;
resets.sendReset("frank@example.com", link);
notices.sendNotice("frank@example.com");

sink("primary", primary.outbox.join("\n"));
sink("backup", backup.outbox.join("\n"));
