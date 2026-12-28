// Talks to the window of Windows, which is WebView2, with the protocol of the developer tools.

import { spawn } from "node:child_process";
import { until } from "./window.mjs";

const KEYS = { Enter: 13, Escape: 27, ArrowUp: 38, ArrowDown: 40 };

export async function edge({ exe, port, args, env }) {
  const child = spawn(exe, args, { env, stdio: "inherit" });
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

  return {
    pid: child.pid,
    problems: async () => problems,
    async run(work, values) {
      const { result, exceptionDetails } = await send("Runtime.evaluate", { expression: `(${work})(...${JSON.stringify(values)})`, awaitPromise: true, returnByValue: true, userGesture: true });
      if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
      return result.value;
    },
    async size(width, height, scale = 1) {
      await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false });
    },
    async picture(format) {
      return (await send("Page.captureScreenshot", { format, quality: format === "webp" ? 90 : undefined })).data;
    },
    async type(text) {
      await send("Input.insertText", { text });
    },
    async press(key, { ctrl = false } = {}) {
      // Without its text the Enter key would not send a form.
      const text = key === "Enter" ? "\r" : undefined;
      const same = { key, code: key.length === 1 ? `Key${key.toUpperCase()}` : key, windowsVirtualKeyCode: KEYS[key] ?? key.toUpperCase().charCodeAt(0), modifiers: ctrl ? 2 : 0 };
      for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { ...same, type, text: type === "keyDown" ? text : undefined });
    },
    async close() {
      socket.close();
      child.kill();
      await new Promise((done) => (child.exitCode === null && child.signalCode === null ? child.once("exit", done) : done()));
    },
  };
}
