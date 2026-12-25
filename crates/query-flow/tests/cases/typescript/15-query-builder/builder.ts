export class QueryBuilder {
  private table = "";
  private filters: string[] = [];
  private params: string[] = [];

  from(table: string): this {
    this.table = table;
    return this;
  }

  where(column: string, value: string): this {
    this.filters.push(`${column} = ?`);
    this.params.push(value);
    return this;
  }

  build(): { sql: string; params: string[] } {
    const clause = this.filters.length ? ` WHERE ${this.filters.join(" AND ")}` : "";
    return { sql: `SELECT * FROM ${this.table}${clause}`, params: [...this.params] };
  }
}
