import { source, sink } from "./lab.ts";
import { Queue } from "./queue.ts";

type Job = { kind: string; payload: string };

const emails = new Queue<Job>();
const reports = new Queue<Job>();

emails.push({ kind: "welcome", payload: source() });
reports.push({ kind: "daily", payload: "totals" });

const pending = emails.size;
const mail = emails.shift();
const report = reports.shift();

sink("mail-payload", mail?.payload);
sink("report-payload", report?.payload);
sink("mail-job", JSON.stringify(mail));
sink("pending", `pending=${pending}`);
