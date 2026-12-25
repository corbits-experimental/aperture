export type Context = {
  headers: Record<string, string>;
  state: Record<string, string>;
  response: string;
};

export type Middleware = (ctx: Context, next: () => void) => void;

export function compose(stack: Middleware[]) {
  return (ctx: Context) => {
    const run = (index: number): void => {
      if (index < stack.length) stack[index](ctx, () => run(index + 1));
    };
    run(0);
  };
}
