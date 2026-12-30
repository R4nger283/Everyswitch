// The keys that work from anywhere, in the settings.

import { button, fold, h, linux, panel, quiet, row, rows, t, toggle } from "./kit.js";
import { act, call, fill, say } from "./program.js";

/** What the number of a key means. These are the keys that core/src/shortcuts.rs knows. */
function nameOf({ keyCode: code }) {
  if ((code >= 65 && code <= 90) || (code >= 48 && code <= 57)) return String.fromCharCode(code);
  if (code >= 96 && code <= 105) return `Num${code - 96}`;
  if (code >= 112 && code <= 135) return `F${code - 111}`;
  return { 19: "Pause", 32: "Space", 33: "PageUp", 34: "PageDown", 35: "End", 36: "Home", 37: "Left", 38: "Up", 39: "Right", 40: "Down", 45: "Insert", 46: "Delete" }[code];
}

const held = (event) => [event.ctrlKey && "Ctrl", event.altKey && "Alt", event.shiftKey && "Shift", event.metaKey && (linux ? "Super" : "Win")].filter(Boolean);

/** Takes the keys instead of what they would type. */
function keysField() {
  const label = t("Press the keys");
  const input = h("input", { type: "text", class: "keys", readonly: true, placeholder: label, "aria-label": label });
  let chosen = "";
  input.addEventListener("keydown", (event) => {
    const before = held(event);
    // Everybody can leave with the Tab key.
    if (event.key === "Tab" && !before.some((key) => key !== "Shift")) return;
    event.preventDefault();
    event.stopPropagation();
    const name = nameOf(event);
    if (!name) return void (input.value = [...before, "…"].join("+"));
    // The right Alt key is the same as Ctrl and Alt for Windows, and types the third letter of a key.
    const typed = event.key.length === 1 && name.length === 1 && fold(event.key) !== name.toLowerCase();
    if (!linux && event.ctrlKey && event.altKey && typed) {
      say(t("These keys type {0} on your keyboard. Take others.", event.key), { bad: true });
      input.value = chosen;
      return;
    }
    chosen = [...before, name].join("+");
    input.value = chosen;
  });
  input.addEventListener("keyup", () => (input.value = chosen));
  input.addEventListener("blur", () => (input.value = chosen));
  return {
    input,
    chosen: () => chosen,
    clear: () => (input.value = chosen = ""),
  };
}

export function shortcutsPanel(app, change) {
  const list = h("div", {});
  const what = h("select", { "aria-label": t("What to do") });
  let choices = [];
  const showChoices = async () => {
    const scenes = await call("read_scenes").catch(() => []);
    choices = [
      [t("Microphone on or off"), { type: "microphone" }],
      [t("Sound on or off"), { type: "sound" }],
      [t("Next sound output"), { type: "nextOutput" }],
      [t("Turn off the screen"), { type: "screenOff" }],
      ...scenes.map(({ name }) => [t("Scene: {0}", name), { type: "scene", name }]),
      ...app.settings.commands.map((command) => [t("Command: {0}", command), { type: "command", command }]),
    ];
    what.replaceChildren(...choices.map(([text], i) => h("option", { value: i }, text)));
  };
  const field = keysField();
  const read = () =>
    fill(list, () => call("read_shortcuts"), (all) =>
      all.length
        ? rows(all.map(({ keys, title, works }) => row({ name: title, detail: !works && t("{0} already belongs to another program", keys) }, h("kbd", {}, keys), button("", () => remove(keys), { sign: "cancel", title: t("Delete {0}", keys), kind: "round" }))))
        : [],
    );
  const remove = async (keys) => {
    if (await act(call("remove_shortcut", { keys }), t("Shortcut deleted: {0}", keys))) await read();
  };
  const add = async () => {
    const keys = field.chosen();
    if (!keys) return field.input.focus();
    if (!(await act(call("add_shortcut", { keys, does: choices[what.value][1] }), `${keys}: ${choices[what.value][0]}`))) return;
    field.clear();
    await read();
  };
  showChoices();
  read();
  const box = t("Open the command box");
  return panel(
    t("Shortcuts"),
    h("div", { class: "setting" }, h("span", {}, box, h("small", {}, "Ctrl+Alt+K")), toggle(box, app.settings.hotkey, (hotkey) => change({ hotkey }))),
    list,
    h("div", { class: "line shortcut" }, what, field.input, button(t("Add"), add)),
    quiet(t("They work from every program while Everyswitch is running. Scenes and commands you have saved can have one too.")),
  );
}
