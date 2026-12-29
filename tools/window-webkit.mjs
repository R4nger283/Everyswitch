// Talks to the window of Linux, which is WebKitGTK, through WebKitWebDriver (package webkit2gtk-driver).

import { spawn } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { until } from "./window.mjs";

const KEYS = { Enter: "\uE007", Escape: "\uE00C", ArrowUp: "\uE013", ArrowDown: "\uE015" };

/** Runs in the page before its own scripts, and keeps what goes wrong, also when the page is loaded again. */
function watch() {
  const keep = (text) => {
    if (!/^(\[TAURI\] Couldn't find callback id|IPC custom protocol failed)/.test(text)) sessionStorage.problems = JSON.stringify([...JSON.parse(sessionStorage.problems ?? "[]"), text]);
  };
  addEventListener("error", (event) => {
    if (event.message) keep(`${event.message} ${event.filename}:${event.lineno}`);
    // Programs without an icon answer with "not found"; the page shows a sign instead.
    else if (!/^(icon:|http:..icon[.]localhost)/.test(event.target.src)) keep(`did not load: ${event.target.outerHTML}`);
  }, true);
  addEventListener("unhandledrejection", ({ reason }) => keep(String(reason?.stack ?? reason?.message ?? reason)));
  addEventListener("securitypolicyviolation", (event) => keep(`not allowed: ${event.violatedDirective} ${event.blockedURI}`));
  for (const level of ["error", "warn"]) {
    const write = console[level];
    console[level] = (...parts) => (keep(parts.join(" ")), write.apply(console, parts));
  }
}

const parentOf = (pid) => Number(/^PPid:\s+(\d+)/m.exec(readFileSync(`/proc/${pid}/status`, "utf8"))?.[1]);

export async function webkit({ exe, port, args, env }) {
  const driver = spawn("WebKitWebDriver", [`--port=${port}`, "--host=127.0.0.1"], {
    env: { ...env, TAURI_AUTOMATION: "true", TAURI_WEBVIEW_AUTOMATION: "true", EVERYSWITCH_TEST_WATCH: `(${watch})();` },
    stdio: "inherit",
  });
  let path = "/session";
  async function send(method, command, body) {
    const answer = await fetch(`http://127.0.0.1:${port}${path}${command}`, { method, body: body && JSON.stringify(body) });
    const { value } = await answer.json();
    if (!answer.ok) throw new Error(`${value.error}: ${value.message}`);
    return value;
  }
  const session = await until("the driver", async () => {
    const answer = await fetch(`http://127.0.0.1:${port}/status`);
    return answer.ok && send("POST", "", { capabilities: { alwaysMatch: { "webkitgtk:browserOptions": { binary: exe, args } } } });
  });
  path += `/${session.sessionId}`;
  await send("POST", "/timeouts", { script: 300_000 });
  const pid = readdirSync("/proc").map(Number).find((pid) => {
    try {
      return pid && parentOf(pid) === driver.pid;
    } catch {
      return false;
    }
  });

  async function run(work, values) {
    const script = `
      const answer = arguments[arguments.length - 1];
      new Promise((done) => done((${work})(...arguments[0])))
        .then((value) => answer({ value: value ?? null }), (error) => answer({ error: String(error?.stack ? \`\${error}\\n\${error.stack}\` : error) }));`;
    const { value, error } = await send("POST", "/execute/async", { script, args: [values] });
    if (error) throw new Error(error);
    return value ?? undefined;
  }
  const press = (...keys) =>
    send("POST", "/actions", {
      actions: [{ type: "key", id: "keys", actions: [...keys.map((value) => ({ type: "keyDown", value })), ...keys.toReversed().map((value) => ({ type: "keyUp", value }))] }],
    });

  return {
    pid,
    problems: () => run("() => JSON.parse(sessionStorage.problems ?? '[]')", []),
    run,
    async size(width, height) {
      // A window that the desktop has just maximized needs to be told twice.
      await until("the size", async () => {
        await send("POST", "/window/rect", { width, height });
        return run("(width, height) => innerWidth === width && innerHeight === height", [width, height]);
      });
    },
    picture: () => send("GET", "/screenshot"),
    async type(text) {
      for (const letter of text) await press(letter);
    },
    async press(key, { ctrl = false } = {}) {
      await press(...(ctrl ? ["\uE009"] : []), KEYS[key] ?? key);
    },
    async close() {
      await send("DELETE", "").catch(() => {});
      driver.kill();
      await new Promise((done) => (driver.exitCode === null && driver.signalCode === null ? driver.once("exit", done) : done()));
    },
  };
}
