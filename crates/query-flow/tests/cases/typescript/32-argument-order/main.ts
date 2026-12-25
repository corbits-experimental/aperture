import { source, sink } from "./lab.ts";

function transfer(from: string, to: string, memo: string) {
  const ledger = [`debit ${from}`, `credit ${to}`];
  const statement = memo.trim();
  return { ledger, statement };
}

const result = transfer("acct-001", "acct-002", ` ${source()} `);

sink("statement", result.statement);
sink("ledger", result.ledger.join(";"));

const reversed = transfer(result.statement, "acct-003", "refund");

sink("reversed-ledger", reversed.ledger[0]);
sink("reversed-memo", reversed.statement);
