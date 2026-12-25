import { source, sink } from "./lab.ts";
import { retry } from "./retry.ts";

const apiKey = source();
const errors: string[] = [];

const response = await retry(3, async (attempt) => {
  if (attempt < 3) {
    errors.push(`attempt ${attempt} timed out`);
    throw new Error("timeout");
  }
  return { sent: `Authorization: ${apiKey}`, code: 200 };
});

const failure = await retry(2, async () => {
  throw new Error(`rejected key ${apiKey}`);
}).catch((error: Error) => error.message);

sink("sent", response.sent);
sink("code", response.code);
sink("errors", errors.join(", "));
sink("failure", failure);
