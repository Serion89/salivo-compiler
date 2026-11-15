// Stage 37.3 real-browser scenarios (run by scripts/browser_e2e.mjs) for tests/stage37_3/*.sal.
import { assert, selfChecked } from "../../scripts/browser_e2e.mjs";

async function report(page) {
  const n = (await page.stdout()).filter((l) => l.startsWith("stats ")).length;
  await page.click("#report");
  await page.waitFor(`window.__out.filter((l) => l.startsWith("stats ")).length === ${n + 1}`);
  const line = (await page.stdout()).filter((l) => l.startsWith("stats ")).pop();
  const [, runs, writes] = line.match(/runs=(\d+) writes=(\d+)/);
  return { runs: +runs, writes: +writes };
}

const scenarios = {
  async counter(page) {
    await selfChecked(page, "counter: ready");
    const html = await page.html();
    assert(await page.text("#a") === "0" && await page.text("#b") === "100", "initial values");
    assert(await page.eval(`document.querySelector("#a").title`) === "count-a", "bound attribute");
    assert(await page.eval(`document.querySelector("#counter").className`) === "box", "static attribute");
    assert(await page.eval(`document.querySelector("#inc-b").getAttribute("aria-label")`) === "increment b", "aria attribute");
    assert(await page.eval(`document.querySelector("label").htmlFor`) === "x", "keyword attribute name");
    assert(await page.eval(`document.querySelector("h1").children.length`) === 0, "template text is not HTML");
    assert(await page.text("h1") === "Counter <b>not bold</b>", "h1 text");
    assert(await page.text(".badge") === "badge 100", "nested component reads b");
    assert(!(await page.eval(`document.querySelector("#secret")`)), "conditional content absent: " + html);
    await page.eval(`window.__aText = document.querySelector("#a").firstChild; window.__bText = document.querySelector("#b").firstChild; window.__btn = document.querySelector("#inc-a")`);

    // fine-grained: a write to A re-runs only A's binding
    const s0 = await report(page);
    await page.click("#inc-a");
    await page.waitFor(`document.querySelector("#a").textContent === "1"`);
    const s1 = await report(page);
    assert(s1.runs - s0.runs === 1 && s1.writes - s0.writes === 1, `one binding ran for A: ${JSON.stringify([s0, s1])}`);
    assert(await page.text("#b") === "100" && await page.text(".badge") === "badge 100", "B untouched");
    assert(await page.eval(`document.querySelector("#a").firstChild === window.__aText && document.querySelector("#inc-a") === window.__btn`), "DOM identity preserved");

    // B has two bindings (span and badge); the handler gets the component ctx (5)
    await page.click("#inc-b");
    await page.waitFor(`document.querySelector("#b").textContent === "105"`);
    const s2 = await report(page);
    assert(s2.runs - s1.runs === 2, `two bindings ran for B: ${JSON.stringify([s1, s2])}`);
    assert(await page.text(".badge") === "badge 105" && await page.text("#a") === "1", "badge updated, A untouched");
    assert(await page.eval(`document.querySelector("#b").firstChild === window.__bText`), "B text node kept");

    // three writes in one handler: one binding run
    await page.click("#triple");
    await page.waitFor(`document.querySelector("#a").textContent === "4"`);
    const s3 = await report(page);
    assert(s3.runs - s2.runs === 1, `batched: ${JSON.stringify([s2, s3])}`);

    // conditional content: inserted at its place, removed, re-inserted (same element)
    await page.click("#toggle");
    await page.waitFor(`!!document.querySelector("#secret")`);
    assert(await page.eval(`document.querySelector("#secret").nextElementSibling.tagName`) === "LABEL", "secret before label");
    await page.eval(`window.__secret = document.querySelector("#secret")`);
    await page.click("#toggle");
    await page.waitFor(`!document.querySelector("#secret")`);
    await page.click("#toggle");
    await page.waitFor(`document.querySelector("#secret") === window.__secret`);

    // injection through a bound attribute stays an attribute value
    await page.click("#rename");
    await page.waitFor(`document.querySelector("#a").title.startsWith("renamed")`);
    assert(await page.eval(`document.querySelectorAll("img").length`) === 0, "no img injected");
    const app = await page.app();
    assert(app.status === 0 && !app.dead, "alive");
  },

  async signals(page) {
    await selfChecked(page, "signals: done");
  },

  async components(page) {
    await selfChecked(page, "components: ready");
    for (let i = 0; i < 3; i++) await page.click("#add");
    await page.waitFor(`document.querySelectorAll("#list li").length === 3`);
    const texts = () => page.eval(`[...document.querySelectorAll("#list li")].map((li) => li.childNodes[0].textContent + li.childNodes[1].textContent + li.childNodes[2].textContent).join(",")`);
    assert(await texts() === "item 1 #0,item 2 #0,item 3 #0", "three items " + await texts());
    await page.eval(`window.__lis = [...document.querySelectorAll("#list li")]`);
    // per-item state: bump the second item only
    await page.click("#list li:nth-child(2) .bump");
    await page.waitFor(`document.querySelector("#list li:nth-child(2)").textContent.includes("#1")`);
    assert(await texts() === "item 1 #0,item 2 #1,item 3 #0", "bump item 2 " + await texts());
    // reorder keeps the same elements
    await page.click("#reverse");
    await page.waitFor(`document.querySelector("#list li").firstChild.textContent === "item 3"`);
    assert(await texts() === "item 3 #0,item 2 #1,item 1 #0", "reversed " + await texts());
    assert(await page.eval(`[...document.querySelectorAll("#list li")].every((li) => window.__lis.includes(li))`), "reorder moved, not re-created");
    // keyed insert and remove
    await page.click("#insert");
    await page.waitFor(`document.querySelectorAll("#list li").length === 4`);
    assert(await texts() === "item 3 #0,item 4 #0,item 2 #1,item 1 #0", "inserted second " + await texts());
    await page.click("#remove");
    await page.waitFor(`document.querySelectorAll("#list li").length === 3`);
    assert(await texts() === "item 4 #0,item 2 #1,item 1 #0", "removed first " + await texts());
    // the removed item's listener is gone with it; remaining items still work
    await page.click("#list li:nth-child(3) .bump");
    await page.waitFor(`document.querySelector("#list li:nth-child(3)").textContent.includes("#1")`);
    // nested components and conditional content inside a component
    assert(await page.eval(`document.querySelectorAll("#root > .panel .leaf").length`) === 2, "panel leaves");
    await page.click("#show");
    await page.waitFor(`!!document.querySelector("#root > .panel b")`);
    // 300 mount/unmount cycles of a component owning every resource kind
    const mem0 = (await page.stats()).memoryBytes;
    await page.click("#churn-btn");
    await page.waitFor(`window.__out.includes("churn: ok")`, 20000);
    await selfChecked(page, "churn: ok");
    assert(await page.eval(`document.querySelector("#churn").childNodes.length`) === 0, "churn host empty");
    await page.sleep(500); // the aborted /api/slow responses would arrive now
    const out = await page.stdout();
    assert(!out.some((l) => l.startsWith("FAIL")), "no stale callbacks: " + out.filter((l) => l.startsWith("FAIL")).join("; "));
    // linear memory reaches a plateau: more churn rounds do not grow it
    const mem1 = (await page.stats()).memoryBytes;
    for (let round = 2; round <= 4; round++) {
      await page.click("#churn-btn");
      await page.waitFor(`window.__out.filter((l) => l === "churn: ok").length === ${round}`, 20000);
    }
    const mem4 = (await page.stats()).memoryBytes;
    await selfChecked(page, "churn: ok");
    assert(mem4 === mem1, `wasm memory grew across churn rounds: ${mem0} -> ${mem1} -> ${mem4}`);
  },

  async async(page) {
    await selfChecked(page, "async: started");
    assert(await page.text("#status") === "loading" && !!(await page.eval(`document.querySelector("#spinner")`)), "loading state");
    await page.waitFor(`document.querySelector("#status").textContent.startsWith("ok")`);
    assert(await page.text("#status") === `ok 200 {"n":7,"msg":"héllo"}`, "success state " + await page.text("#status"));
    assert(!(await page.eval(`document.querySelector("#spinner")`)), "spinner removed");
    await page.waitFor(`document.querySelector("#err").textContent.startsWith("error")`);
    assert(await page.text("#err") === "error 500 http", "error state " + await page.text("#err"));
    await page.waitFor(`window.__out.includes("async: done")`, 3000);
    await selfChecked(page, "async: done");
  },

  async cycle(page) {
    await selfChecked(page, "cycle: ready");
    await page.click("#start");
    await page.waitFor("window.__app.dead === true", 3000);
    const out = await page.stdout();
    assert(out.some((l) => l.includes("ui: reactive cycle")), "cycle reported: " + out.join("|"));
    assert((await page.app()).status !== 0, "nonzero status");
  },

  /// Not a pass/fail gate beyond completing: returns per-workload timings for the reports
  async bench(page) {
    await page.waitFor(`window.__out.some((l) => l.startsWith("bench: done"))`, 120000);
    await selfChecked(page, (await page.stdout()).find((l) => l.startsWith("bench: done")));
    const out = await page.stdout(), t = await page.times(), result = {};
    out.forEach((l, i) => {
      const m = l.match(/^end (\w+) (\d+)$/);
      if (!m) return;
      const b = out.indexOf(`begin ${m[1]}`);
      const ms = t[i] - t[b];
      result[m[1]] = { ops: +m[2], ms: +ms.toFixed(2), nsPerOp: +((ms * 1e6) / +m[2]).toFixed(0) };
    });
    for (const l of out) {
      const m = l.match(/^(update dom writes|invalidate effect runs) (\d+)$/);
      if (m) result[m[1].replace(/ /g, "_")] = +m[2];
      const mm = l.match(/^mem (\w+) (-?\d+)$/);
      if (mm) result[mm[1]].memoryGrowthBytes = +mm[2];
    }
    result.memoryBytes = (await page.stats()).memoryBytes;
    return result;
  },
};

// One misuse per page load: each must end the program with the kind error, never be accepted
const kinds = { 1: "textSet: an int signal is not a text signal", 2: "signalGet: a text signal is not an int signal",
  3: "signalSet: a text signal is not an int signal", 4: "textGet: an int signal is not a text signal" };
for (const [n, msg] of Object.entries(kinds)) {
  const fn = async (page) => {
    await page.waitFor("window.__app && window.__app.dead === true", 5000);
    const out = await page.stdout();
    assert(out.includes("signalkind: ready"), "matching accessors ran first");
    assert(out.some((l) => l.includes("ui: " + msg)), "expected '" + msg + "': " + out.join("|"));
    assert(!out.some((l) => l.startsWith("FAIL")), out.join("|"));
  };
  fn.module = "signalkind";
  fn.query = () => `&case=${n}`;
  scenarios[`signalkind${n}`] = fn;
}
export default scenarios;
