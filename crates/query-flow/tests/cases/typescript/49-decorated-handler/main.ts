import { source, sink } from "./lab.ts";

type Handler = (body: string) => string;

const withLogging = (log: string[], name: string) => (next: Handler): Handler => (body) => {
  log.push(`${name} received ${body.length} bytes`);
  return next(body);
};

const withEnvelope = (next: Handler): Handler => (body) => `{"data":"${next(body)}"}`;

const acknowledge: Handler = () => "ok";
const reflect: Handler = (body) => body;

const log: string[] = [];
const save = withEnvelope(withLogging(log, "save")(acknowledge));
const preview = withEnvelope(withLogging(log, "preview")(reflect));

const input = source();

sink("save", save(input));
sink("preview", preview(input));
sink("log", log.join("\n"));
