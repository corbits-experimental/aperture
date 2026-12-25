export function source(): string { return "T41NT"; }
export function sink(id: string, value: unknown): void {
  const seen = new Set<unknown>();
  const has = (v: unknown): boolean => {
    if (typeof v === "string") return v.toLowerCase().includes("t41nt");
    if (v === null || typeof v !== "object" || seen.has(v)) return false;
    seen.add(v);
    if (v instanceof Error && has(v.message)) return true;
    if (v instanceof Map) return [...v.entries()].some(([a, b]) => has(a) || has(b));
    if (v instanceof Set) return [...v].some(has);
    return Object.values(v).some(has);
  };
  console.log(`${has(value) ? "YES" : "NO"} ${id}`);
}
