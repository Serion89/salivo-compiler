// Smoke scenarios for examples/browser and examples/ui (scripts/browser_e2e.mjs): every example
// compiles, loads in the browser, reaches its ready line and does what its comment says.
import { assert, selfChecked } from "../scripts/browser_e2e.mjs";

export default {
  async hello_browser(page) {
    await selfChecked(page, "hello_browser: ready");
    assert(await page.text("h1") === "Hello from Salivo 👋", "heading");
  },
  async dom_example(page) {
    await selfChecked(page, "dom_example: ready");
    assert((await page.stdout()).includes("Fruits: 2 items"), "query result");
    assert(await page.html("#fruits") === "<li>fig</li><li>apple</li>", "list " + await page.html("#fruits"));
  },
  async events_example(page) {
    await selfChecked(page, "events_example: ready");
    await page.click("#btn");
    await page.click("#btn");
    await page.waitFor(`document.querySelector("#app p").textContent === "clicked 2 times"`);
    await page.type("input", "hi");
    await page.waitFor(`document.querySelectorAll("#app p")[1].textContent === "hi"`);
  },
  async fetch_example(page) {
    await selfChecked(page, "fetch_example: done");
    assert((await page.text("#app")).startsWith("200: "), "fetched " + await page.text("#app"));
  },
  async timer_example(page) {
    await page.waitFor(`window.__out.includes("timer_example: done")`, 3000);
    assert(await page.text("#app") === "lift off", "countdown");
    assert((await page.stats()).timer === 0, "timer cancelled");
  },
  async hello_ui(page) {
    await selfChecked(page, "hello_ui: ready");
    assert(await page.text(".greeting") === "Hello, world!", "greeting");
  },
  async counter(page) {
    await selfChecked(page, "counter: ready");
    for (let i = 0; i < 10; i++) await page.click("#inc");
    await page.waitFor(`document.querySelector("#count").textContent === "10"`);
    await page.waitFor(`!!document.querySelector("#big")`);
    await page.waitFor(`document.querySelector("#status").textContent === "server answered 200"`, 3000);
  },
  async todo_list(page) {
    await selfChecked(page, "todo_list: ready");
    for (const t of ["milk", "eggs", "bread"]) { await page.type("#new", t); await page.click("#add"); }
    await page.waitFor(`document.querySelectorAll(".todo").length === 3`);
    await page.eval(`window.__keep = document.querySelectorAll(".todo")[2]`);
    await page.click(".todo:nth-child(2) .remove");
    await page.waitFor(`document.querySelectorAll(".todo").length === 2`);
    assert(await page.eval(`[...document.querySelectorAll(".todo")].map((li) => li.firstChild.textContent).join(",")`) === "milk,bread", "removed eggs");
    assert(await page.eval(`document.querySelectorAll(".todo")[1] === window.__keep`), "bread kept its element");
    assert(await page.text("#left") === "2 left", "count");
  },
  async async_ui(page) {
    await selfChecked(page, "async_ui: done");
    assert(!(await page.eval(`document.querySelector("#loading")`)), "loading gone");
    assert((await page.text("#result")).includes("\"n\":7"), "result shown");
  },
  async component_tree(page) {
    await selfChecked(page, "component_tree: ready");
    assert(await page.eval(`document.querySelectorAll(".badge").length`) === 3, "three badges");
    await page.click("#toggle");
    await page.waitFor(`!document.querySelector("#cards")`);
    await page.click("#toggle");
    await page.waitFor(`document.querySelectorAll(".badge").length === 3`);
    await page.click("#close");
    await page.waitFor(`window.__out.some((l) => l.startsWith("component_tree: closed"))`);
    assert((await page.stdout()).includes("component_tree: closed, 0 components alive"), "tree disposed");
    assert(await page.text("#app") === "", "panel removed");
    assert((await page.stats()).listener === 0, "listeners removed");
  },
};
