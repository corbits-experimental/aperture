export function label(key: string, value: string): string {
  return `${key}: ${value}`;
}

export function pick<T>(primary: T | undefined, fallback: T): T {
  return primary ?? fallback;
}
