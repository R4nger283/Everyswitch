// What slows the computer down, and what is fine as it is.

import { add, button, glyph, h, heading, panel, quiet, row, rows, t } from "../kit.js";
import { act, call, fill } from "../program.js";
import { tryOut } from "./display.js";

export function optimizer(root, app, go) {
  const place = h("div", { class: "stack" });
  add(root, heading(t("Optimizer"), button(t("Look again"), () => read(), { sign: "restart" })), quiet(t("All of this was measured on your computer. Nothing changes until you press a button.")), place);

  const repairs = {
    tweak: { name: ({ value }) => (value ? t("Turn on") : t("Turn off")), work: ({ id, value }) => act(call("set_tweak", { id, value })) },
    plan: { name: ({ name }) => t("Use {0}", name), work: ({ id }) => act(call("choose_plan", { id })) },
    mode: { name: ({ mode }) => t("Set {0} Hz", mode.hz), work: ({ device, mode, asksItself }) => tryOut({ device, asksItself }, mode, () => {}) },
    page: { name: () => t("Have a look"), work: ({ page }) => go(page) },
  };
  const line = ({ name, detail, good, remedy }) => {
    const { name: nameOf, work } = repairs[remedy?.type] ?? {};
    const repair = async () => {
      await work(remedy);
      if (remedy.type !== "page") await read();
    };
    const element = row({ icon: h("span", { class: `picture ${good ? "fine" : "better"}` }, glyph(good ? "accept" : "warning")), name, detail }, work && button(nameOf(remedy), repair, { kind: remedy.type === "page" ? "" : "main" }));
    element.title = detail;
    return element;
  };
  const read = () =>
    fill(place, () => call("check_computer"), (findings) => {
      const [better, fine] = [false, true].map((good) => findings.filter((finding) => finding.good === good));
      return [
        better.length ? panel(t("Could be better"), rows(better.map(line))) : panel("", quiet(t("There is nothing to improve here. If something is slow, look at what is running."))),
        fine.length > 0 && panel(t("Fine as it is"), rows(fine.map(line))),
      ].filter(Boolean);
    });
  read();
  return read;
}
