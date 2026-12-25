import { source, sink } from "./lab.ts";

function sanitize(input: string): string {
  return /^[a-z0-9]+$/.test(input) ? input : "invalid";
}

let comment = source();
sink("raw", comment);

let display = comment;
display = sanitize(display);
sink("display", display);

let draft = "empty";
sink("draft-before", draft);
draft = comment;
comment = "[deleted]";
sink("draft-after", draft);
