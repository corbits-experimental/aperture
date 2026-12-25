import { source, sink } from "./lab.ts";
import { checkPassword } from "./auth.ts";

const attempt = source();
const outcome = checkPassword(attempt, "correct-horse");

const auditRecord = {
  allowed: outcome.allowed,
  reason: outcome.reason,
  submitted: attempt,
};

sink("reason", outcome.reason);
sink("allowed", String(auditRecord.allowed));
sink("submitted", auditRecord.submitted);
