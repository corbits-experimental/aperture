export async function fetchName(id: number, override?: string): Promise<string> {
  await new Promise((resolve) => setTimeout(resolve, 3 - id));
  if (id === 0) throw new Error("no such record");
  return override ?? `user-${id}`;
}
