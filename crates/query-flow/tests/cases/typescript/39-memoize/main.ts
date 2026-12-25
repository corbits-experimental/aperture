import { source, sink } from "./lab.ts";
import { memoize } from "./memo.ts";

const greet = memoize((name: string) => `Hi, ${name}!`);
const measure = memoize((name: string) => name.length);

const person = source();
const personal = greet(person);
const generic = greet("stranger");

sink("personal", personal);
sink("generic", generic);
sink("cached", greet(person));
sink("measure", String(measure(person)));
