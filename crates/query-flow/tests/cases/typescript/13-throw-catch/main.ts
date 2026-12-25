import { source, sink } from "./lab.ts";

function loadUser(id: string): string {
  if (!id.startsWith("usr_")) {
    throw new Error(`malformed id: ${id}`);
  }
  return id;
}

function attempt(id: string): { ok: boolean; detail: string } {
  try {
    return { ok: true, detail: loadUser(id) };
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    return { ok: false, detail: reason };
  } finally {
    console.log("attempt finished");
  }
}

const bad = attempt(source());
const good = attempt("usr_42");

sink("bad-detail", bad.detail);
sink("good-detail", good.detail);
sink("bad-ok", String(bad.ok));
