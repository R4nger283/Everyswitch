// Everything Everyswitch has changed, and the way back.

import { add, button, clock, day, h, heading, panel, quiet, row, rows, t } from "../kit.js";
import { call, fill, undo } from "../program.js";

export function history(root) {
  const place = h("div", { class: "stack" });
  add(root, heading(t("History")), quiet(t("What Everyswitch changed on this computer, the newest first. Volumes and brightness are not listed.")), place);
  const read = () =>
    fill(place, () => call("read_history"), (lines) => {
      if (!lines.length) return quiet(t("Nothing was changed yet"));
      const days = Map.groupBy(lines, (line) => new Date(line.time).toDateString());
      return [...days.values()].map((ofOneDay) => panel(day(ofOneDay[0].time), rows(ofOneDay.map((line) => lineRow(line)))));
    });
  const lineRow = ({ id, time, title, canUndo, undone }) => {
    const element = row({ icon: h("time", {}, clock(time)), name: title }, undone ? h("span", { class: "state" }, t("undone")) : canUndo && button(t("Undo"), () => undo(id), { sign: "undo", kind: "small" }));
    element.classList.toggle("undone", undone);
    return element;
  };
  read();
  return read;
}
