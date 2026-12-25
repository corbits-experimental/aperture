import { source, sink } from "./lab.ts";

interface Request {
  params: Record<string, string>;
  headers: Record<string, string>;
}

function handleProfile(req: Request) {
  const { id } = req.params;
  const agent = req.headers["user-agent"] ?? "unknown";
  return {
    status: 200,
    body: `<h1>Profile ${id}</h1>`,
    location: `/users/${id}/edit`,
    log: `GET /profile agent=${agent}`,
  };
}

const res = handleProfile({
  params: { id: source() },
  headers: { "user-agent": "curl/8.0" },
});

sink("body", res.body);
sink("log", res.log);
sink("status", res.status);
sink("location", res.location);
