import { source, sink } from "./lab.ts";

type Profile = {
  contact?: { phone?: string; address?: { city?: string } };
  nickname?: string;
};

const profiles: Record<string, Profile> = {
  leo: { contact: { phone: source() } },
  mia: { nickname: "M" },
};

function phoneOf(name: string): string {
  return profiles[name]?.contact?.phone ?? "n/a";
}

function cityOf(name: string): string {
  return profiles[name]?.contact?.address?.city ?? "unknown";
}

sink("leo-phone", phoneOf("leo"));
sink("mia-phone", phoneOf("mia"));
sink("leo-city", cityOf("leo"));
sink("export", JSON.stringify(profiles));
