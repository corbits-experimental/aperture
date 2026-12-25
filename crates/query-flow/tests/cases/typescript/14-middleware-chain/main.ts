import { source, sink } from "./lab.ts";
import { compose, type Context, type Middleware } from "./pipeline.ts";

const authenticate: Middleware = (ctx, next) => {
  ctx.state.apiKey = ctx.headers["x-api-key"];
  ctx.state.client = "mobile";
  next();
};

const respond: Middleware = (ctx, next) => {
  ctx.response = `hello ${ctx.state.client}`;
  next();
};

const ctx: Context = { headers: { "x-api-key": source() }, state: {}, response: "" };
compose([authenticate, respond])(ctx);

sink("state-key", ctx.state.apiKey);
sink("response", ctx.response);
sink("headers", JSON.stringify(ctx.headers));
sink("state-dump", Object.values(ctx.state).join(","));
