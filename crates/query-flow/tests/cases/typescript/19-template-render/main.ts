import { source, sink } from "./lab.ts";
import { render } from "./render.ts";

const values = {
  name: "Heidi",
  code: source(),
  team: "platform",
};

const invite = render("Hi {{name}}, your code is {{code}}.", values);
const footer = render("Sent by the {{team}} team", values);
const subject = render("{{name}}: {{code}}", values);

sink("invite", invite);
sink("footer", footer);
sink("subject", subject);
