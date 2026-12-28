// Starts a debug build of Everyswitch beside the screen and talks to its page, for tests and screenshots.

import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const wait = (ms) => new Promise((done) => setTimeout(done, ms));

async function until(what, work, seconds = 20) {
  const end = Date.now() + seconds * 1000;
  while (Date.now() < end) {
    const result = await work().catch(() => undefined);
    if (result) return result;
    await wait(100);
  }
  throw new Error(`waited ${seconds} s for ${what}`);
}

/** `settings` are those of core/src/settings.rs. The program gets a folder of its own for them and for `files`. */
export async function openWindow({ exe, port, settings = {}, files = {}, args = [] }) {
  const data = mkdtempSync(join(tmpdir(), "everyswitch-ui-"));
  for (const [name, text] of Object.entries({ "settings.json": JSON.stringify(settings), ...files })) writeFileSync(join(data, name), text);
  const started = Date.now();
  const child = spawn(exe, args, { env: { ...process.env, EVERYSWITCH_TEST_PORT: String(port), EVERYSWITCH_DATA: data }, stdio: "inherit" });
  const target = await until("the page", async () => {
    const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
    return targets.find((one) => one.type === "page" && one.url.startsWith("http://tauri.localhost"));
  });
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((done, failed) => {
    socket.onopen = done;
    socket.onerror = failed;
  });

  let last = 0;
  const waiting = new Map();
  const problems = [];
  socket.onmessage = ({ data }) => {
    const { id, result, error, method, params } = JSON.parse(data);
    if (id) {
      const { done, failed } = waiting.get(id);
      waiting.delete(id);
      return error ? failed(new Error(error.message)) : done(result);
    }
    if (method === "Runtime.exceptionThrown") problems.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
    // Programs without an icon answer with "not found"; the page shows a sign instead.
    if (method === "Log.entryAdded" && params.entry.level === "error" && !params.entry.url?.startsWith("http://icon.localhost")) problems.push(`${params.entry.text} ${params.entry.url ?? ""}`);
    if (method === "Runtime.consoleAPICalled" && ["error", "warning"].includes(params.type)) {
      const text = params.args.map((arg) => arg.value ?? arg.description).join(" ");
      // A new language loads the page again, and an answer to the old one may still be on its way.
      if (!/^(\[TAURI\] Couldn't find callback id|IPC custom protocol failed)/.test(text)) problems.push(text);
    }
  };
  const send = (method, params = {}) =>
    new Promise((done, failed) => {
      waiting.set(++last, { done, failed });
      socket.send(JSON.stringify({ id: last, method, params }));
    });
  for (const domain of ["Runtime", "Log", "Page"]) await send(`${domain}.enable`);
  // The page behaves as if it had the focus, although the window never gets it.
  await send("Emulation.setFocusEmulationEnabled", { enabled: true });

  /** Runs a function in the page. Its arguments have to be plain values. */
  async function run(work, ...values) {
    const { result, exceptionDetails } = await send("Runtime.evaluate", { expression: `(${work})(...${JSON.stringify(values)})`, awaitPromise: true, returnByValue: true, userGesture: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  }
  const page = {
    send,
    run,
    problems,
    pid: child.pid,
    data,
    started,
    until: (what, work, seconds, ...values) => until(what, () => run(work, ...values), seconds),
    /** Lays the page out as if the window had this size. */
    size: (width, height, scale = 1) => send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false }),
    async picture(file, format = "png") {
      const { data } = await send("Page.captureScreenshot", { format, quality: format === "webp" ? 90 : undefined });
      mkdirSync(join(file, ".."), { recursive: true });
      writeFileSync(file, Buffer.from(data, "base64"));
    },
    /** Loads the page again with made up answers. `make` runs in it, gets the real core and answers some of the calls. */
    async pretend(make) {
      const source = `{
        const { core, event } = window.__TAURI__;
        const answers = (${make})(core);
        const invoke = async (command, values) => (answers[command] ? answers[command](values) : core.invoke(command, values));
        window.__TAURI__ = { event, core: { ...core, invoke } };
      }`;
      await send("Page.addScriptToEvaluateOnNewDocument", { source });
      await send("Page.reload");
    },
    async type(text) {
      await send("Input.insertText", { text });
    },
    async press(key, { code = key, keyCode = 0, modifiers = 0 } = {}) {
      // Without its text the Enter key would not send a form.
      const text = key === "Enter" ? "\r" : undefined;
      for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key, code, text: type === "keyDown" ? text : undefined, windowsVirtualKeyCode: keyCode, modifiers });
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
      socket.close();
      child.kill();
      await new Promise((done) => (child.exitCode === null && child.signalCode === null ? child.once("exit", done) : done()));
      // The browser processes let go of their files a moment later.
      await until("the folder", async () => (rmSync(data, { recursive: true, force: true }), true), 10).catch(() => {});
    },
  };
  await page.until("the rail", () => document.querySelectorAll("#rail [data-page]").length > 0);
  return page;
}

export { wait };
