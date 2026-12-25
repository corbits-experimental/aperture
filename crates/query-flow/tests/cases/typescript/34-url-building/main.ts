import { source, sink } from "./lab.ts";
import { URL, URLSearchParams } from "node:url";

const token = source();
const url = new URL("https://files.example.com/share/report.pdf");
url.searchParams.set("access", token);
url.searchParams.set("lang", "en");

const params = new URLSearchParams({ page: "2", q: token });

sink("href", url.href);
sink("pathname", url.pathname);
sink("params", params.toString());

url.searchParams.delete("access");
sink("cleaned", url.toString());
