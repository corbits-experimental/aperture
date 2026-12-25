export class TtlCache<V> {
  private entries = new Map<string, { value: V; expires: number }>();
  private now: () => number;

  constructor(now: () => number) {
    this.now = now;
  }

  set(key: string, value: V, ttl: number): void {
    this.entries.set(key, { value, expires: this.now() + ttl });
  }

  get(key: string): V | undefined {
    const hit = this.entries.get(key);
    if (!hit) return undefined;
    if (hit.expires <= this.now()) {
      this.entries.delete(key);
      return undefined;
    }
    return hit.value;
  }
}
