// Stage 37.2 real-browser scenarios (run by scripts/browser_e2e.mjs). Each scenario loads the
// compiled tests/stage37_2/NAME.sal module into headless Chrome and checks the live DOM.
import { assert, selfChecked } from "../../scripts/browser_e2e.mjs";

export default {
  async dom(page) {
    await selfChecked(page, "dom: done");
    assert(await page.html("#list") === "<li>one</li>", "ul content " + await page.html("#list"));
    assert(await page.eval(`document.querySelector("#list").getAttribute("aria-label")`) === "Items", "aria-label");
    assert(await page.html("#other") === "<li>two</li>", "moved li");
    assert(await page.text("#uni") === "héllo 世界 🎉 ñ", "unicode in DOM");
    // injection strings are text: no element children, no script executed
    assert(await page.eval(`document.querySelector("#inj").children.length`) === 0, "no injected elements");
    assert(await page.eval(`document.querySelectorAll("script").length`) === 2, "no new script elements");
    const st = await page.stats();
    assert(st.value >= 3000, "live handles " + JSON.stringify(st));
    const app = await page.app();
    assert(app.status === 0 && !app.dead, "main returned 0, module alive");
  },

  async events(page) {
    await selfChecked(page, "events: ready");
    await page.click("#btn");
    await page.waitFor(`document.querySelector("#count").textContent === "1"`);
    await page.click("#btn");
    await page.waitFor(`document.querySelector("#count").textContent === "2"`);
    // the self-removing listener ran exactly once; listener B was removed by A before it ran
    assert(await page.text("#once") === "1", "once " + await page.text("#once"));
    assert(await page.text("#b") === "0", "removed listener B never ran: " + await page.text("#b"));
    // reentrancy: clicking #outer synchronously clicks #inner from Salivo
    await page.click("#outer");
    await page.waitFor(`document.querySelector("#trace").textContent.length > 0`);
    assert(await page.text("#trace") === "outer-start inner outer-end ev-restored", "nested dispatch " + await page.text("#trace"));
    // input + keydown read from the real event objects
    await page.type("#field", "héllo");
    await page.waitFor(`document.querySelector("#mirror").textContent === "héllo"`);
    await page.key("Enter");
    await page.waitFor(`document.querySelector("#lastkey").textContent === "Enter"`);
    // preventDefault on a link keeps the page
    await page.click("#link");
    await page.waitFor(`document.querySelector("#nav").textContent === "prevented"`);
    assert(!(await page.eval("location.hash")), "navigation prevented");
    // remove the counter listener from Salivo, then real clicks do nothing
    await page.click("#detach");
    await page.waitFor(`document.querySelector("#detached").textContent === "yes"`);
    await page.click("#btn");
    await page.sleep(100);
    assert(await page.text("#count") === "2", "removed listener not called");
    await selfChecked(page, "events: detached");
    const st = await page.stats();
    assert(st.listener === 7, "live listeners " + JSON.stringify(st));
  },

  async timers(page) {
    await selfChecked(page, "timers: started");
    await page.waitFor(`document.querySelector("#done").textContent === "yes"`, 5000);
    await selfChecked(page, "timers: done");
    assert(await page.text("#once") === "fired", "one-shot");
    assert(await page.text("#ticks") === "3", "repeat stopped at 3: " + await page.text("#ticks"));
    assert(await page.text("#order") === "a b c", "ordering " + await page.text("#order"));
    assert(await page.text("#never") === "", "cancelled timer never fired");
    await page.sleep(150);
    assert(await page.text("#ticks") === "3", "no tick after cancel");
    assert((await page.stats()).timer === 0, "no live timers");
  },

  async fetch(page) {
    await page.waitFor(`window.__out.includes("fetch: done")`, 8000);
    await selfChecked(page, "fetch: done");
    assert(await page.text("#ok") === "200 {\"n\":7,\"msg\":\"héllo\"} yes", "ok " + await page.text("#ok"));
    assert(await page.text("#err") === "500 http server broke", "http error " + await page.text("#err"));
    assert(await page.text("#missing") === "404 http", "404 " + await page.text("#missing"));
    assert(await page.text("#net") === "0 network", "network error " + await page.text("#net"));
    assert(await page.text("#echo") === "POST yes ping=1", "echo " + await page.text("#echo"));
    await page.sleep(600); // the cancelled /api/slow response arrives at 400 ms
    assert(await page.text("#slow") === "", "cancelled fetch never called back");
    assert((await page.stats()).fetch === 0, "no live fetches");
  },

  async trap(page) {
    await selfChecked(page, "trap: ready");
    await page.click("#boom");
    await page.waitFor("window.__app.dead === true");
    const app = await page.app();
    assert(app.status !== 0, "panic ended the program: " + JSON.stringify(app));
    const st = await page.stats();
    assert(st.listener === 0 && st.timer === 0, "everything detached after the trap " + JSON.stringify(st));
    await page.click("#count");
    await page.sleep(80);
    assert(await page.text("#count") === "0", "no callback after the program ended");
  },
};
