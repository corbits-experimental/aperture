import { source, sink } from "./lab.ts";
import { validateAge, ValidationError } from "./validate.ts";

async function main() {
  const form = { age: source() };
  try {
    await validateAge(form.age);
  } catch (err) {
    if (err instanceof ValidationError) {
      sink("message", err.message);
      sink("value", err.value);
      sink("field", err.field);
      sink("serialized", JSON.stringify(err));
    }
  }
}

await main();
