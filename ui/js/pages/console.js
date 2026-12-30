// For everything that has no button: PowerShell or, on Linux, the shell of the user, without opening a window.

import { add, button, h, heading, linux, quiet, t } from "../kit.js";
import { act, call, channel, say } from "../program.js";

// As many as core/src/console.rs passes on at once.
const MOST_LINES = 3000;

// Kept while the program runs, so that the output is still there after a look at another page.
const past = [];
const output = h("div", { class: "output", tabindex: 0, role: "log", "aria-label": t("Output") });
let running = false;
let showRunning = () => {};

export function commandLine(root, { settings }) {
  let at = past.length;
  const input = h("input", { type: "text", class: "command", placeholder: linux ? t("Type a command and press Enter") : t("Type a PowerShell command and press Enter"), "aria-label": t("Command"), spellcheck: "false", autocomplete: "off" });
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter") run(input.value);
    // Up and down bring back what was typed before, as in every command line.
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    if (!step) return;
    event.preventDefault();
    at = Math.min(Math.max(at + step, 0), past.length);
    input.value = past[at] ?? "";
  });
  const start = button(t("Run"), () => run(input.value), { kind: "main" });
  const stop = button(t("Stop"), () => call("stop_console"), { sign: "stop" });
  showRunning = () => {
    start.hidden = running;
    stop.hidden = !running;
  };
  showRunning();

  async function run(command) {
    command = command.trim();
    if (!command || running) return;
    if (past.at(-1) !== command) past.push(command);
    at = past.length;
    input.value = "";
    write(`> ${command}`, "own");
    running = true;
    showRunning();
    const heard = channel((lines) => {
      for (const line of lines) {
        if (line.output !== undefined) write(line.output);
        else if (line.error !== undefined) write(line.error, "bad");
        else {
          if (line.end) write(t("Ended with code {0}", line.end), "note");
          running = false;
          showRunning();
        }
      }
    });
    try {
      await call("run_console", { command, channel: heard });
    } catch (error) {
      write(error.message, "bad");
      running = false;
      showRunning();
    }
  }

  const saved = h("div", { class: "chips" });
  const showSaved = () =>
    saved.replaceChildren(
      ...settings.commands.map((command) => h("span", { class: "saved" }, button(command, () => run(command), { kind: "chip", title: t("Run") }), button("", () => keep(settings.commands.filter((other) => other !== command)), { sign: "cancel", title: t("Remove from the saved ones"), kind: "round" }))),
    );
  const keep = async (commands) => {
    const now = await act(call("change_settings", { change: { commands } }));
    if (now) Object.assign(settings, now);
    showSaved();
  };
  const save = () => {
    const command = input.value.trim() || past.at(-1);
    if (!command) return say(t("Type a command first"), { bad: true });
    if (!settings.commands.includes(command)) keep([...settings.commands, command]);
  };
  showSaved();

  add(
    root,
    heading(t("Command line"), button(t("Save command"), save), button(t("Clear"), () => output.replaceChildren())),
    h("div", { class: "console" }, quiet(t("Commands run with your own rights and can change anything you can change. There is no undo here.")), saved, output, h("div", { class: "line" }, input, start, stop)),
  );
  output.scrollTop = output.scrollHeight;
  input.focus();
}

let pending = [];
/** The lines of one moment are added together. While nobody can see the window that moment may be long. */
function write(text, kind = "") {
  if (pending.length === 0) requestAnimationFrame(showPending);
  pending.push([text, kind]);
  if (pending.length > 2 * MOST_LINES) pending = pending.slice(-MOST_LINES);
}

function showPending() {
  const atTheEnd = output.scrollTop + output.clientHeight > output.scrollHeight - 30;
  const lines = pending.slice(-MOST_LINES).map(([text, kind]) => h("div", { class: kind }, text || "\u00A0"));
  pending = [];
  if (lines.length === MOST_LINES) output.replaceChildren();
  output.append(...lines);
  while (output.childElementCount > MOST_LINES) output.firstChild.remove();
  if (atTheEnd) output.scrollTop = output.scrollHeight;
}
