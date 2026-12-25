import { source, sink } from "./lab.ts";
import { Readable, Writable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { upperCase } from "./upper.ts";

function collector(into: string[]): Writable {
  return new Writable({
    write(chunk, _encoding, callback) {
      into.push(chunk.toString());
      callback();
    },
  });
}

const messages: string[] = [];
const heartbeats: string[] = [];

await pipeline(Readable.from(["hello ", source()]), upperCase(), collector(messages));
await pipeline(Readable.from(["ping", "pong"]), upperCase(), collector(heartbeats));

sink("messages", messages.join(""));
sink("heartbeats", heartbeats.join(""));
