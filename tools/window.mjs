// Starts a debug build of Everyswitch and talks to its page, for tests and screenshots. On Windows that happens beside
// the screen. On Linux it takes the display it is given, so start it with `xvfb-run` or in a virtual machine.

import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { edge } from "./window-edge.mjs";
import { webkit } from "./window-webkit.mjs";

export const wait = (ms) => new Promise((done) => setTimeout(done, ms));

export async function until(what, work, seconds = 20) {
  const end = Date.now() + seconds * 1000;
  while (Date.now() < end) {
    const result = await work().catch(() => undefined);
    if (result) return result;
    await wait(100);
  }
  throw new Error(`waited ${seconds} s for ${what}`);
}

/** Runs in the page before its own scripts. `make` gets the real core and gives back the commands it answers instead. */
const instead = (make, given) => `{
  const { core, event } = window.__TAURI__;
  const answers = (${make})(core, ${JSON.stringify(given)});
  const invoke = async (command, values) => (answers[command] ? answers[command](values) : core.invoke(command, values));
  window.__TAURI__ = { event, core: { ...core, invoke } };
}`;

/**
 * `settings` are those of core/src/settings.rs. The program gets a folder of its own for them and for `files`.
 * `pretend` makes up answers, so that nothing happens to the computer. It may need something that is `given` to it.
 */
export async function openWindow({ exe, port, settings = {}, files = {}, args = [], pretend, given = null }) {
  const data = mkdtempSync(join(tmpdir(), "everyswitch-ui-"));
  const all = { "settings.json": JSON.stringify(settings), "pretend.js": pretend ? instead(pretend, given) : "", ...files };
  for (const [name, text] of Object.entries(all)) writeFileSync(join(data, name), text);
  const env = { ...process.env, EVERYSWITCH_TEST_PORT: String(port), EVERYSWITCH_DATA: data, EVERYSWITCH_TEST_SCRIPT: join(data, "pretend.js") };
  const browser = await (process.platform === "win32" ? edge : webkit)({ exe, port, args, env });

  /** Runs a function in the page. Its arguments have to be plain values. */
  const run = (work, ...values) => browser.run(String(work), values);
  const page = {
    run,
    data,
    /** The process of the program itself. */
    pid: browser.pid,
    /** What the page complained about. */
    problems: browser.problems,
    /** Presses a key like "k", "Enter" or "Escape". */
    press: browser.press,
    type: browser.type,
    /** Lays the page out as if the window had this size. */
    size: browser.size,
    until: (what, work, seconds, ...values) => until(what, () => run(work, ...values), seconds),
    async picture(file, format = "png") {
      mkdirSync(join(file, ".."), { recursive: true });
      writeFileSync(file, Buffer.from(await browser.picture(format), "base64"));
    },
    /** Clicks the button, switch, tab or summary that is called `name`. */
    async click(name, within = "body") {
      await run(
        (name, within) => {
          const nameOf = (element) => element.getAttribute("aria-label") ?? [...element.childNodes].filter((node) => !node.classList?.contains("glyph")).map((node) => node.textContent).join("").trim();
          const all = [...document.querySelectorAll(`${within} :is(button, summary)`)].filter((element) => element.offsetParent);
          const element = all.find((element) => nameOf(element) === name);
          if (!element) throw new Error(`no button "${name}" among ${all.map(nameOf).join(", ")}`);
          element.click();
        },
        name,
        within,
      );
    },
    /** Goes to a page and waits until something is on it. */
    async go(id) {
      await run((id) => document.querySelector(`#rail [data-page="${id}"]`).click(), id);
      await until(`page ${id}`, () => run((id) => document.querySelector("#page").dataset.page === id && document.querySelector("#page").childElementCount > 0, id));
    },
    async close() {
      await browser.close();
      // The browser processes let go of their files a moment later.
      await until("the folder", async () => (rmSync(data, { recursive: true, force: true }), true), 10).catch(() => {});
    },
  };
  await page.until("the rail", () => document.querySelectorAll("#rail [data-page]").length > 0);
  return page;
}
