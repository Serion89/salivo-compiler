// Stage 37.3 cross-stage scenario: browser UI (fullstack.sal) against the native Stage 36.3 server
// (server36.sal). The verifier starts the server and passes its URL in SALIVO_API.
import { assert, selfChecked } from "../../scripts/browser_e2e.mjs";

async function fullstack(page) {
  await selfChecked(page, "fullstack: ready");
  await page.click("#load");
  await page.waitFor(`document.querySelector("#loads").textContent === "1"`, 5000);
  assert(await page.text("#status") === `200 {"n":1}`, "first call " + await page.text("#status"));
  await page.click("#load");
  await page.waitFor(`document.querySelector("#loads").textContent === "2"`, 5000);
  assert(await page.text("#status") === `200 {"n":2}`, "second call " + await page.text("#status"));
  await page.click("#post");
  await page.waitFor(`document.querySelector("#loads").textContent === "3"`, 5000);
  assert(await page.text("#status") === `200 {"from":"browser"}`, "echo " + await page.text("#status"));
}
fullstack.query = () => `&api=${encodeURIComponent(process.env.SALIVO_API || "")}`;

export default { fullstack };
