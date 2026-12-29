// Monitors: brightness, contrast, resolution.

import { add, button, choice, figure, h, heading, panel, quiet, slider, t } from "../kit.js";
import { act, ask, call, fill, newestOnly } from "../program.js";

export function display(root) {
  const place = h("div", { class: "stack" });
  add(root, heading(t("Display"), button(t("Turn off the screen"), () => act(call("turn_off_screen")), { sign: "moon", title: t("Moving the mouse brings it back") })), place);
  const read = () => fill(place, () => call("monitors"), (monitors) => [...monitors.map((monitor) => monitorPanel(monitor, read)), links()]);
  read();
  return read;
}

function monitorPanel(monitor, read) {
  const lights = h("div", { class: "lights" });
  fill(lights, () => call("monitor_controls"), (all) => {
    const controls = all.find((c) => c.device === monitor.device);
    const parts = [
      ["brightness", t("Brightness"), controls?.brightness],
      ["contrast", t("Contrast"), controls?.contrast],
    ].filter(([, , value]) => value !== null && value !== undefined);
    if (!parts.length) return quiet(t("This screen does not let programs change its brightness."));
    return parts.map(([control, name, value]) => {
      const send = newestOnly((percent) => call("set_control", { device: monitor.device, control, percent }));
      return h("label", { class: "setting" }, h("span", {}, name), slider(name, { value }, send));
    });
  });

  // First the resolution, then the rates that go with it.
  const key = (mode) => `${mode.width}x${mode.height}`;
  const sizes = new Map();
  for (const mode of monitor.modes) sizes.set(key(mode), [...(sizes.get(key(mode)) ?? []), mode]);
  const bySize = [...sizes.values()].sort((a, b) => b[0].width * b[0].height - a[0].width * a[0].height || b[0].width - a[0].width);
  const { current } = monitor;
  const rates = (of) => (sizes.get(of) ?? []).map((mode) => mode.hz).sort((a, b) => b - a);
  const rate = choice(t("Refresh rate"), rates(key(current)).map((hz) => [hz, figure(`${hz} Hz`)]), current.hz);
  const resolution = choice(t("Resolution"), bySize.map(([mode]) => [key(mode), figure(`${mode.width} × ${mode.height}`)]), key(current));
  const wanted = () => {
    const [width, height] = resolution.value.split("x").map(Number);
    return { width, height, hz: Number(rate.value) };
  };
  const use = button(t("Use this"), () => tryOut(monitor, wanted(), read), { kind: "main" });
  const changed = () => (use.disabled = resolution.value === key(current) && Number(rate.value) === current.hz);
  resolution.addEventListener("change", () => {
    const possible = rates(resolution.value);
    rate.show(possible.map((hz) => [hz, figure(`${hz} Hz`)]), possible.includes(Number(rate.value)) ? rate.value : possible[0]);
    changed();
  });
  rate.addEventListener("change", changed);
  changed();

  const title = monitor.main ? t("{0} (main)", monitor.name) : monitor.name;
  return panel(title, lights, h("div", { class: "setting" }, h("span", {}, t("Resolution")), h("div", { class: "line" }, resolution, rate, use)));
}

/** Shows another mode, and takes it back unless somebody says that the picture is right. */
export async function tryOut(monitor, mode, read) {
  const { width, height, hz } = mode;
  if (monitor.asksItself) {
    // The desktop shows its own question. Whatever the answer is, it takes a moment.
    if (await act(call("keep_mode", { device: monitor.device, mode }))) setTimeout(read, 1500);
    return;
  }
  if (!(await act(call("try_mode", { device: monitor.device, mode })))) return;
  // Without an answer the old picture comes back: an unreadable one can't be clicked away.
  if (await ask(t("Does the picture look right?"), t("{0} × {1} at {2} Hz", width, height, hz), t("Keep it"), { seconds: 15 })) {
    await act(call("keep_mode", { device: monitor.device, mode }));
  } else {
    await act(call("restore_mode", { device: monitor.device }), t("The old resolution is back"));
  }
  read();
}

/** What only the settings of the system have. */
function links() {
  const chips = h("div", { class: "chips" });
  const element = panel(t("In the settings of the system"), chips);
  element.hidden = true;
  call("read_system_pages")
    .then((pages) => {
      chips.append(...pages.filter((page) => page.display).map(({ name, target }) => button(name, () => act(call("open_system_page", { target })), { kind: "chip", sign: "out" })));
      element.hidden = !chips.childElementCount;
    })
    .catch(() => {});
  return element;
}
