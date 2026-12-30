// Programs without a window that work in the background, some of them part of the system.

import { add, button, choice, filter, fold, glyph, h, heading, linux, picture, quiet, row, rows, searchBox, shield, t, toggle } from "../kit.js";
import { act, ask, call, fill } from "../program.js";

export function services(root) {
  const place = h("div", { class: "stack" });
  let elements = [];
  let wanted = "";
  let withSystem = false;
  const nothing = quiet("");
  nothing.hidden = true;
  const search = (text) => {
    wanted = text;
    filter(elements, wanted);
    // Those of the system show up when they are searched for by name.
    for (const element of elements) if (element.system && !withSystem && !wanted) element.hidden = true;
    nothing.hidden = elements.some((element) => !element.hidden);
    nothing.textContent = wanted ? t("Nothing found") : t("All services on this computer belong to the system");
    place.hidden = !nothing.hidden;
  };
  const all = h("label", {}, t("System services too"), toggle(t("System services too"), false, async (on) => ((withSystem = on), search(wanted), true)));
  add(root, heading(t("Services"), all, searchBox(t("Search"), search)), place, nothing);
  const read = () =>
    fill(place, () => call("read_services"), (list) => {
      elements = list.map(serviceRow);
      search(wanted);
      return h("div", { class: "panel" }, rows(elements));
    });
  read();
  return read;
}

function serviceRow(service) {
  const { id, name } = service;
  const states = { stopped: t("Stopped"), starting: t("Starting"), stopping: t("Stopping"), running: t("Running"), resuming: t("Starting"), pausing: t("Stopping"), paused: t("Paused") };
  const starts = [
    ["automatic", t("At startup")],
    ["automaticDelayed", t("A little later")],
    ["manual", t("When needed")],
    ["disabled", t("Never")],
  ];
  const step = (step, sign, title) =>
    button("", async () => {
      if (service.system && step !== "start") {
        const sure = await ask(step === "stop" ? t("Stop {0}?", name) : t("Restart {0}?", name), t("This belongs to the system. Something may stop working until it runs again."), step === "stop" ? t("Stop") : t("Restart"), { danger: true });
        if (!sure) return;
      }
      if (await act(call("change_service", { service: id, name, step }))) await again();
    }, { sign, title, kind: "round" });
  const again = async () => {
    const now = (await call("read_services")).find((other) => other.id === id);
    if (!now) return;
    const pressed = element.contains(document.activeElement);
    draw(now);
    if (pressed) [...element.querySelectorAll("button")].at(-1).focus();
  };
  const element = row({ icon: service.program ? picture(service.program, "gears") : h("span", { class: "picture" }, glyph("gears")), name, detail: service.description || id });
  const draw = ({ state, startType }) => {
    const running = state !== "stopped";
    element.dataset.lit = String(running);
    element.querySelector(".controls").replaceWith(
      h(
        "div",
        { class: "controls" },
        h("span", { class: "state" }, states[state]),
        shield(),
        running ? [step("restart", "restart", t("Restart")), step("stop", "stop", t("Stop"))] : step("start", "play", t("Start")),
        choice(t("When {0} starts", name), starts.filter(([kind]) => !linux || kind !== "automaticDelayed"), startType, async (startType) => {
          if (startType === "disabled" && service.system) {
            const sure = await ask(t("Turn {0} off?", name), t("This belongs to the system. Something may stop working until you turn it on again."), t("Turn off"), { danger: true });
            if (!sure) return undefined;
          }
          return act(call("set_service_start", { service: id, name, startType }));
        }),
      ),
    );
  };
  draw(service);
  element.title = service.description;
  element.words = fold(`${name} ${id} ${service.description}`);
  element.system = service.system;
  return element;
}
