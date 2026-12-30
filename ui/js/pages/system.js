// The settings of the system that people look for most, and the way to all others.

import { add, button, choice, filter, fold, h, heading, panel, quiet, row, rows, searchBox, shield, slider, t, toggle } from "../kit.js";
import { act, ask, call, fill } from "../program.js";

export function system(root) {
  const place = h("div", { class: "stack" });
  let groups = [];
  let wanted = "";
  const nothing = quiet(t("Nothing found"));
  nothing.hidden = true;
  const search = (text) => {
    wanted = text;
    for (const group of groups) group.element.hidden = filter(group.rows, wanted) === 0;
    nothing.hidden = groups.length === 0 || groups.some((group) => !group.element.hidden);
  };
  add(root, heading(t("System settings"), searchBox(t("Search"), search)), place, nothing);
  const read = () =>
    fill(place, async () => Promise.all([call("read_tweaks"), call("read_input"), call("read_system_pages")]), ([all, input, pages]) => {
      // The others are on the page about bloat.
      const tweaks = all.filter((tweak) => !tweak.bloat);
      const mouse = t("Mouse and keyboard");
      const numbers = input.filter(({ value }) => value !== null).map(inputRow);
      groups = [...new Set(tweaks.map((tweak) => tweak.group))].map((name) => {
        const members = tweaks.filter((tweak) => tweak.group === name).map((tweak) => tweakRow(tweak));
        if (name === mouse) members.unshift(...numbers);
        return { rows: members, element: panel(name, rows(members)) };
      });
      // A desktop without switches for the mouse may still have its numbers.
      if (numbers.length && !tweaks.some((tweak) => tweak.group === mouse)) groups.push({ rows: numbers, element: panel(mouse, rows(numbers)) });
      const chips = pages.map((page) => {
        const chip = button(page.name, () => act(call("open_system_page", { target: page.target })), { kind: "chip" });
        chip.words = fold(`${page.name} ${page.keywords}`);
        return chip;
      });
      if (chips.length) groups.push({ rows: chips, element: panel(t("In the settings of the system"), h("div", { class: "chips" }, chips)) });
      search(wanted);
      if (groups.length === 0) return quiet(t("So far Everyswitch only knows the settings of GNOME, KDE Plasma and Cinnamon."));
      return groups.map((group) => group.element);
    });
  read();
  return read;
}

/** `changed` is called after the switch was used. */
export function tweakRow(tweak, changed = () => {}) {
  const { id, name, description, options, keywords, needsExplorerRestart, needsRestart, needsAdmin, value } = tweak;
  const change = async (wanted) => {
    const done = await act(call("set_tweak", { id, value: Number(wanted) }));
    if (done && needsExplorerRestart) offerExplorer(name);
    if (done) changed();
    return done;
  };
  const unknown = value === null;
  const control = options.length ? choice(name, options.map((option, i) => [i, option]), value ?? 0, change, { disabled: unknown }) : toggle(name, value === 1, (on) => change(on ? 1 : 0), { disabled: unknown });
  const detail = [description, needsRestart && t("Takes effect after a restart")].filter(Boolean).join(". ");
  const element = row({ name, detail }, shield(needsAdmin), control);
  element.words = fold(`${name} ${description} ${keywords}`);
  return element;
}

async function offerExplorer(name) {
  const text = t("{0} shows after Windows Explorer is restarted. The taskbar disappears for a moment and open folders are closed.", name);
  if (await ask(t("Restart Windows Explorer?"), text, t("Restart"))) await act(call("restart_explorer"), t("Windows Explorer was restarted"));
}

function inputRow({ name, lowest, highest, value }) {
  const names = {
    mouseSpeed: [t("Pointer speed"), t("10 is the middle"), "fare hizi mouse speed imlec dpi"],
    wheelLines: [t("Lines per wheel step"), "", "tekerlek kaydirma scroll"],
    keyRepeat: [t("Key repeat rate"), t("How fast a key repeats while you hold it"), "klavye tus tekrar"],
    keyDelay: [t("Delay before a key repeats"), t("0 is the shortest"), "klavye tus gecikme"],
  };
  const [title, detail, keywords] = names[name];
  // Only the last value counts: each one is a line in the history.
  const control = slider(title, { low: lowest, high: highest, value }, (newValue, finished) => finished && act(call("set_input", { name, value: newValue })));
  const element = row({ name: title, detail }, control);
  element.words = fold(`${title} ${keywords}`);
  return element;
}
