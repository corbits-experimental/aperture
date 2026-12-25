import { source, sink } from "./lab.ts";
import { QueryBuilder } from "./builder.ts";

const search = source();

const users = new QueryBuilder().from("users").where("email", search).build();
const audit = new QueryBuilder().from("audit").where("kind", "login").build();

sink("user-sql", users.sql);
sink("user-params", users.params.join(","));
sink("audit-params", audit.params.join(","));
