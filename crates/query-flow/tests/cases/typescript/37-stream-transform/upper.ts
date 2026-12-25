import { Transform } from "node:stream";

export function upperCase(): Transform {
  return new Transform({
    transform(chunk, _encoding, callback) {
      callback(null, chunk.toString().toUpperCase());
    },
  });
}
