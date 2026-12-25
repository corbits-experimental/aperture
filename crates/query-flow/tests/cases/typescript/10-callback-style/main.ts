import { source, sink } from "./lab.ts";
import { insert, findById } from "./repo.ts";

insert("u1", source(), (_err, id) => {
  sink("new-id", id);
  findById(id!, (_e, row) => {
    sink("email", row?.email);
    sink("plan", row?.plan);
    findById(row!.email, (err) => {
      sink("missing", err?.message);
    });
  });
});
