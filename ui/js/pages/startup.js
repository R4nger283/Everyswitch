// What starts by itself after signing in.

import { add, fold, filter, h, heading, linux, number, picture, quiet, row, rows, searchBox, shield, t, toggle } from "../kit.js";
import { act, call, fill } from "../program.js";

export function startup(root) {
  const place = h("div", { class: "stack" });
  let elements = [];
  let wanted = "";
  const search = (text) => filter(elements, (wanted = text));
  add(root, heading(t("Startup"), searchBox(t("Search"), search)), quiet(t("The fewer programs start by themselves, the sooner the computer is ready. Programs that are off here can still be opened as always.")), place);

  const sources = {
    userRegistry: t("For your account"),
    userFolder: linux ? t("For your account") : t("Startup folder"),
    machineRegistry: t("For all accounts"),
    machineRegistry32: t("For all accounts"),
    commonFolder: linux ? t("For all accounts") : t("Startup folder of all accounts"),
    store: t("Store app"),
    scheduledTask: t("Scheduled task"),
  };
  const read = () =>
    fill(place, () => call("read_startup"), (items) => {
      const names = items.map((item) => item.name);
      elements = items.map((item) => {
        // Some programs add several tasks that end up with the same name.
        const twin = names.indexOf(item.name) !== names.lastIndexOf(item.name);
        const detail = [sources[item.source], twin && item.source === "scheduledTask" && item.id.replace(/^\\/, "")].filter(Boolean).join(" · ");
        const control = toggle(item.name, item.enabled, async (enabled) => {
          const done = await act(call("set_startup", { source: item.source, id: item.id, name: item.name, enabled }));
          if (done) count();
          return done;
        });
        const element = row({ icon: picture(item.program), name: item.name, detail }, shield(item.needsAdmin), control);
        element.title = item.command;
        element.words = fold(`${item.name} ${item.command}`);
        return element;
      });
      search(wanted);
      const counter = quiet("");
      const count = () => (counter.textContent = t("Start by themselves: {0} of {1}", number(elements.filter((e) => e.querySelector("[aria-checked=true]")).length), number(elements.length)));
      count();
      return [counter, h("div", { class: "panel" }, rows(elements))];
    });
  read();
  return read;
}
