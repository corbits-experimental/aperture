import { source, sink } from "./lab.ts";

type Account = {
  id: number;
  owner: { name: string; ssn: string };
  tags: string[];
};

const account: Account = {
  id: 7,
  owner: { name: "Grace", ssn: source() },
  tags: ["beta", "priority"],
};

const wire = JSON.stringify(account);
const copy: Account = JSON.parse(wire);

const publicView = JSON.stringify(account, (key, value) => (key === "ssn" ? undefined : value));

sink("wire", wire);
sink("copy-ssn", copy.owner.ssn);
sink("copy-name", copy.owner.name);
sink("public", publicView);
