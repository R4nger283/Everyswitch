// The hardware of the computer, to turn off what isn't needed.

import { add, filter, fold, glyph, h, heading, panel, quiet, row, rows, searchBox, shield, t, toggle } from "../kit.js";
import { act, ask, call, fill } from "../program.js";

export function devices(root) {
  const place = h("div", { class: "stack" });
  let groups = [];
  let wanted = "";
  const search = (text) => {
    wanted = text;
    for (const group of groups) group.element.hidden = filter(group.rows, wanted) === 0;
  };
  add(root, heading(t("Devices"), searchBox(t("Search"), search)), quiet(t("A device that is off here stays off until you turn it on again, also after a restart.")), place);
  const read = () =>
    fill(place, () => call("read_devices"), (list) => {
      const names = [...new Set(list.map((device) => device.group))];
      groups = names.map((name) => {
        const members = list.filter((device) => device.group === name).map(deviceRow);
        return { rows: members, element: panel(name, rows(members)) };
      });
      search(wanted);
      return groups.map((group) => group.element);
    });
  read();
  return read;
}

function deviceRow({ id, name, group, enabled, problem, canDisable, needsAdmin }) {
  const control = toggle(
    name,
    enabled,
    async (on) => {
      if (!on && !(await ask(t("Turn {0} off?", name), t("It stops working until you turn it on again here."), t("Turn off"), { danger: true }))) return undefined;
      return act(call("set_device", { device: id, name, enabled: on }));
    },
    { disabled: !canDisable && enabled },
  );
  const detail = problem ?? (!canDisable && enabled ? t("Everyswitch does not turn this off, the computer would be hard to use without it") : undefined);
  const element = row({ icon: h("span", { class: "picture" }, glyph(problem ? "warning" : "devices")), name, detail }, shield(canDisable && needsAdmin), control);
  element.words = fold(`${name} ${group}`);
  return element;
}
