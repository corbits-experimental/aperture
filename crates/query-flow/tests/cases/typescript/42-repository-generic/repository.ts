export interface Entity {
  id: string;
}

export class Repository<T extends Entity> {
  protected rows = new Map<string, T>();

  save(row: T): T {
    this.rows.set(row.id, { ...row });
    return row;
  }

  find(id: string): T | undefined {
    return this.rows.get(id);
  }

  all(): T[] {
    return [...this.rows.values()];
  }
}
