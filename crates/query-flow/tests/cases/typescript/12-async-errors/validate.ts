export class ValidationError extends Error {
  field: string;
  value: string;

  constructor(field: string, value: string) {
    super(`invalid ${field}`);
    this.name = "ValidationError";
    this.field = field;
    this.value = value;
  }
}

export async function validateAge(input: string): Promise<number> {
  const age = Number(input);
  if (!Number.isInteger(age) || age < 0) {
    throw new ValidationError("age", input);
  }
  return age;
}
