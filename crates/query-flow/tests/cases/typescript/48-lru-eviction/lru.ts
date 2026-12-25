export class Lru {
  private map = new Map<string, string>();
  private capacity: number;
  evicted: string[] = [];

  constructor(capacity: number) {
    this.capacity = capacity;
  }

  put(key: string, value: string): void {
    this.map.delete(key);
    this.map.set(key, value);
    if (this.map.size > this.capacity) {
      const [oldest] = this.map.keys();
      this.evicted.push(oldest);
      this.map.delete(oldest);
    }
  }

  values(): string {
    return [...this.map.values()].join(",");
  }
}
