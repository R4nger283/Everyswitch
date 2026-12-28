// Programs without a window that work in the background, some of them part of Windows.

import { add, button, choice, filter, fold, glyph, h, heading, picture, quiet, row, rows, searchBox, shield, t, toggle } from "../kit.js";
import { act, ask, call, fill } from "../program.js";

export function services(root) {
  const place = h("div", { class: "stack" });
  let elements = [];
  let wanted = "";
  let withWindows = false;
  const nothing = quiet(t("Nothing found"));
  const search = (text) => {
    wanted = text;
    nothing.hidden = filter(elements, wanted) > 0;
    // The services of Windows show up when they are searched for by name.
    for (const element of elements) if (element.windows && !withWindows && !wanted) element.hidden = true;
  };
  const all = h("label", {}, t("Windows services too"), toggle(t("Windows services too"), false, async (on) => ((withWindows = on), search(wanted), true)));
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
    ["automatic", t("With Windows")],
    ["automaticDelayed", t("A little after Windows")],
    ["manual", t("When needed")],
    ["disabled", t("Never")],
  ];
  const step = (step, sign, title) =>
    button("", async () => {
      if (service.windows && step !== "start") {
        const sure = await ask(step === "stop" ? t("Stop {0}?", name) : t("Restart {0}?", name), t("This belongs to Windows. Something may stop working until it runs again."), step === "stop" ? t("Stop") : t("Restart"), { danger: true });
        if (!sure) return;
      }
      if (await act(call("change_service", { service: id, name, step }))) await again();
    }, { sign, title, kind: "round" });
  const again = async () => {
    const now = (await call("read_services")).find((other) => other.id === id);
    if (!now) return;
    const fresh = serviceRow(now);
    element.replaceChildren(...fresh.childNodes);
    element.dataset.lit = fresh.dataset.lit;
    Object.assign(service, now);
  };
  const running = service.state !== "stopped";
  const element = row(
    { icon: service.program ? picture(service.program, "gears") : h("span", { class: "picture" }, glyph("gears")), name, detail: service.description || id, lit: running },
    h("span", { class: "state" }, states[service.state]),
    shield(),
    running ? [step("restart", "restart", t("Restart")), step("stop", "stop", t("Stop"))] : step("start", "play", t("Start")),
    choice(t("When {0} starts", name), starts, service.startType, async (startType) => {
      if (startType === "disabled" && service.windows) {
        const sure = await ask(t("Turn {0} off?", name), t("This belongs to Windows. Something may stop working until you turn it on again."), t("Turn off"), { danger: true });
        if (!sure) return undefined;
      }
      return act(call("set_service_start", { service: id, name, startType }));
    }),
  );
  element.title = service.description;
  element.words = fold(`${name} ${id} ${service.description}`);
  element.windows = service.windows;
  return element;
}
