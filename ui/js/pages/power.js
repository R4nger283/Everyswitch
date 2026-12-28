// Turning off, sleeping, and how much power is used.

import { add, button, choice, day, clock, duration, h, heading, panel, quiet, shield, t, toggle } from "../kit.js";
import { act, ask, call, fill } from "../program.js";
import { powerButtons, timerForm } from "../timer.js";

const MINUTES = [1, 2, 3, 5, 10, 15, 20, 25, 30, 45, 60, 120, 180, 240, 300, 0];

export function power(root) {
  const place = h("div", { class: "columns" });
  add(root, heading(t("Power")), place);
  const read = () =>
    fill(place, () => call("power_state"), (state) => [
      h("div", { class: "stack" }, panel(t("Right now"), powerButtons()), panel(t("Later"), timerForm({ clockToo: true })), special(state)),
      h("div", { class: "stack" }, state.plans.length > 0 && plans(state, read), idle(state)),
    ]);
  read();
  return read;
}

function plans({ plans }, read) {
  const choose = async (plan) => {
    await act(call("choose_plan", { id: plan.id }));
    await read();
  };
  const options = plans.map((plan) => {
    const input = h("input", { type: "radio", name: "plan", checked: plan.active, onchange: () => choose(plan) });
    return h("label", { class: "option" }, input, h("span", {}, plan.name));
  });
  return panel(t("Power plan"), h("div", { class: "options", role: "radiogroup", "aria-label": t("Power plan") }, options));
}

function idle({ displayMinutes, sleepMinutes, awake }) {
  const time = (minutes) => (minutes === 0 ? t("never") : duration(minutes * 60));
  const select = (name, forDisplay, value) => {
    // Somebody may have chosen 7 minutes elsewhere.
    const possible = value === null || MINUTES.includes(value) ? MINUTES : [value, ...MINUTES].sort((a, b) => (a || Infinity) - (b || Infinity));
    const change = (minutes) => act(call("set_timeout", { display: forDisplay, minutes: Number(minutes) }));
    return h("div", { class: "setting" }, h("span", {}, name), choice(name, possible.map((minutes) => [minutes, time(minutes)]), value ?? 0, change, { disabled: value === null }));
  };
  const stay = t("Keep the computer awake");
  return panel(
    t("When nobody uses the computer"),
    select(t("Turn off the screen after"), true, displayMinutes),
    select(t("Go to sleep after"), false, sleepMinutes),
    h("div", { class: "setting" }, h("span", {}, stay, h("small", {}, t("For a long download, as long as Everyswitch is running"))), toggle(stay, awake, (on) => act(call("keep_awake", { on }), on ? t("The computer stays awake") : t("The computer may sleep again")))),
  );
}

function special({ lastBoot }) {
  const firmware = async () => {
    const sure = await ask(t("Restart into the BIOS settings?"), t("Open programs will be closed. Save your work first."), t("Restart"), { danger: true });
    if (sure) await act(call("restart_to_firmware"));
  };
  return panel(
    t("This computer"),
    quiet(t("On since {0}, {1}", `${day(lastBoot)} ${clock(lastBoot)}`, duration((Date.now() - lastBoot) / 1000))),
    h("div", { class: "line" }, button(t("Restart into the BIOS settings"), firmware, { sign: "restart" }), shield()),
  );
}
