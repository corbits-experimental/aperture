import { source, sink } from "./lab.ts";

function fetchToken(): Promise<string> {
  return new Promise((resolve) => setTimeout(() => resolve(source()), 5));
}

function fetchRegion(): Promise<string> {
  return Promise.resolve("eu-west-1");
}

fetchToken()
  .then((token) => ({ token, issued: "today" }))
  .then(({ token, issued }) => {
    sink("token", token);
    sink("issued", issued);
  });

Promise.all([fetchRegion(), fetchToken()]).then(([region, token]) => {
  sink("region", region);
  sink("combined", `${region}/${token}`);
});
