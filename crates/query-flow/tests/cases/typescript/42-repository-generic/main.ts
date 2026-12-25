import { source, sink } from "./lab.ts";
import { UserRepository } from "./users.ts";

const repo = new UserRepository();
repo.save({ id: "1", email: source(), displayName: "Pat" });
repo.save({ id: "2", email: "quinn@example.com", displayName: "Quinn" });

sink("emails", repo.emails().join(","));
sink("names", repo.displayNames().join(","));
sink("first", repo.find("1")?.email);
sink("second", repo.find("2")?.email);
