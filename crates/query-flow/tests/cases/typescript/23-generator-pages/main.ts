import { source, sink } from "./lab.ts";
import { paginate } from "./paginate.ts";

const comments = ["first!", "nice post", "thanks", source(), "bye"];
const pages = paginate(comments, 2);

const one = pages.next().value;
const two = pages.next().value;
const three = pages.next().value;

sink("page-one", one?.join(" / "));
sink("page-two", two?.join(" / "));
sink("page-three", three?.join(" / "));
