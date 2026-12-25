import { source, sink } from "./lab.ts";

const record = {
  username: "nina",
  password: source(),
  locale: "de-DE",
  theme: "dark",
};

const { password, ...safe } = record;
const { username: login, ...others } = record;

function toQuery(obj: Record<string, string>): string {
  return Object.entries(obj)
    .map(([k, v]) => `${k}=${v}`)
    .join("&");
}

sink("safe", toQuery(safe));
sink("others", toQuery(others));
sink("login", login);
sink("password-mask", "*".repeat(password.length));
