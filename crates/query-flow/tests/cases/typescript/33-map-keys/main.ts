import { source, sink } from "./lab.ts";

const secrets = new Map<string, string>([
  ["db.user", "service"],
  ["db.password", source()],
  ["smtp.password", "changeme"],
]);

function lookup(section: string, name: string): string {
  return secrets.get(`${section}.${name}`) ?? "";
}

sink("db-password", lookup("db", "password"));
sink("db-user", lookup("db", "user"));
sink("smtp-password", lookup("smtp", "password"));

let dumped = "";
secrets.forEach((value, key) => {
  if (key.startsWith("db.")) dumped += `${key}=${value};`;
});
sink("db-dump", dumped);
