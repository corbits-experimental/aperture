export class History {
  private lines: string[] = [];
  private limit: number;

  constructor(limit: number) {
    this.limit = limit;
  }

  add(line: string): void {
    this.lines.push(line);
    if (this.lines.length > this.limit) this.lines.shift();
  }

  *[Symbol.iterator]() {
    yield* this.lines;
  }
}
