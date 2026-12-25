type Callback<T> = (err: Error | null, result?: T) => void;

const table: Record<string, { email: string; plan: string }> = {};

export function insert(id: string, email: string, done: Callback<string>): void {
  table[id] = { email, plan: "free" };
  done(null, id);
}

export function findById(id: string, done: Callback<{ email: string; plan: string }>): void {
  const row = table[id];
  if (!row) {
    done(new Error(`no user ${id}`));
    return;
  }
  done(null, row);
}
