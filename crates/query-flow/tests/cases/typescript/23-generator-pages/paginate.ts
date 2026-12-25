export function* paginate<T>(items: T[], size: number): Generator<T[], void, unknown> {
  for (let start = 0; start < items.length; start += size) {
    yield items.slice(start, start + size);
  }
}
