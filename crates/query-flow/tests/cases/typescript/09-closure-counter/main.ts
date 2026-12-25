import { source, sink } from "./lab.ts";

function createSession(user: string, key: string) {
  let hits = 0;
  return {
    touch() {
      hits += 1;
      return hits;
    },
    describe: () => `${user} (${hits} requests)`,
    sign: (path: string) => `${path}?sig=${key}`,
  };
}

const session = createSession("erin", source());
session.touch();
session.touch();

sink("signed", session.sign("/download"));
sink("described", session.describe());
sink("upload", session.sign("/upload").toUpperCase());
