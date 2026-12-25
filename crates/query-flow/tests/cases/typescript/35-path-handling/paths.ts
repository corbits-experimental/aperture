import path from "node:path";

export function describeUpload(root: string, user: string, filename: string) {
  const full = path.posix.join(root, user, filename);
  return {
    full,
    dir: path.posix.dirname(full),
    base: path.posix.basename(full),
    ext: path.posix.extname(full),
  };
}
