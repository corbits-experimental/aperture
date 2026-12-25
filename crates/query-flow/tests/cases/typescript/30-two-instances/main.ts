import { source, sink } from "./lab.ts";

class Logger {
  private lines: string[] = [];
  readonly scope: string;

  constructor(scope: string) {
    this.scope = scope;
  }

  log(message: string): this {
    this.lines.push(`${this.scope}: ${message}`);
    return this;
  }

  dump(): string {
    return this.lines.join("\n");
  }
}

const access = new Logger("access");
const security = new Logger("security");

access.log("GET /").log("GET /health");
security.log(`failed password ${source()}`);

sink("security", security.dump());
sink("access", access.dump());
sink("scope", security.scope);
