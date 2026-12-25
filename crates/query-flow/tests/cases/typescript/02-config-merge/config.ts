export interface Config {
  host: string;
  port: number;
  token: string;
  banner: string;
}

export const defaults: Config = {
  host: "localhost",
  port: 8080,
  token: "",
  banner: "welcome",
};

export function merge(base: Config, overrides: Partial<Config>): Config {
  return { ...base, ...overrides };
}
