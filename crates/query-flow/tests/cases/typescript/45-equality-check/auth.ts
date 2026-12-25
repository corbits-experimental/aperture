export type Result = { allowed: boolean; reason: string };

export function checkPassword(given: string, expected: string): Result {
  if (given === expected) {
    return { allowed: true, reason: "match" };
  }
  return { allowed: false, reason: `mismatch (${given.length} characters)` };
}
