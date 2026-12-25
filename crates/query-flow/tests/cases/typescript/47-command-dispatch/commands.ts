export type Command = (args: string[]) => string;

export const commands: Record<string, Command> = {
  echo: (args) => args.join(" "),
  count: (args) => `${args.length} argument(s)`,
  first: ([head = ""]) => head,
};
