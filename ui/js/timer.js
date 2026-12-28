// Shutting down, and doing it later.

import { add, button, choice, clock, duration, glyph, h, t } from "./kit.js";
import { act, ask, call, say } from "./program.js";
import { listen } from "./vitals.js";

export const actions = () => [
  { id: "lock", name: t("Lock"), sign: "lock" },
  { id: "sleep", name: t("Sleep"), sign: "moon" },
  hibernation && { id: "hibernate", name: t("Hibernate"), sign: "disk" },
  { id: "signOut", name: t("Sign out"), sign: "signOut", ends: true },
  { id: "restart", name: t("Restart"), sign: "restart", ends: true },
  { id: "shutDown", name: t("Shut down"), sign: "power", ends: true },
].filter(Boolean);

let hibernation = false;
export const setHibernation = (possible) => (hibernation = possible);

const nameOf = (id) => actions().find((action) => action.id === id)?.name ?? id;

/** Asks first when open programs would be closed. */
export async function isSure(id) {
  const questions = { shutDown: t("Shut the computer down now?"), restart: t("Restart the computer now?"), signOut: t("Sign out now?") };
  return !questions[id] || ask(questions[id], t("Open programs will be closed. Save your work first."), nameOf(id), { danger: true });
}

const doNow = async (id) => (await isSure(id)) && act(call("power_now", { action: id }));

export const powerButtons = (ids) =>
  h(
    "div",
    { class: "power-buttons" },
    actions()
      .filter((action) => !ids || ids.includes(action.id))
      .map(({ id, name, sign }) => button(name, () => doNow(id), { sign })),
  );

/** Sets a timer. With `clockToo` also for a time of the day. */
export function timerForm({ clockToo = false } = {}) {
  const what = choice(t("What to do"), actions().map(({ id, name }) => [id, name]), "shutDown");
  const minutes = h("input", { type: "number", min: 1, max: 10080, value: 45, "aria-label": t("Minutes") });
  const time = h("input", { type: "text", class: "time", value: "23:30", maxlength: 8, "aria-label": t("Time") });
  const warning = h("p", { class: "note" }, t("When the time comes, Windows closes open programs without asking. Save your work before that."));
  const showWarning = () => (warning.hidden = !actions().find((action) => action.id === what.value)?.ends);
  what.addEventListener("change", showWarning);

  const start = async (seconds) => {
    const schedule = await act(call("schedule", { action: what.value, seconds: Math.round(seconds) }));
    if (schedule) show(schedule, true);
  };
  const inMinutes = () => {
    if (minutes.value > 0) return start(minutes.value * 60);
    say(t("Type how many minutes from now"), { bad: true });
  };
  const atTime = () => {
    const [, hour, minute = 0, half] = /^\s*(\d{1,2})(?:[:.]?(\d{2}))?\s*([ap]m)?\s*$/i.exec(time.value) ?? [];
    const hours = half ? (hour % 12) + (half.toLowerCase() === "pm" ? 12 : 0) : Number(hour);
    if (!(hours < 24 && minute < 60)) return say(t("Type a time like 23:30"), { bad: true });
    const then = new Date();
    then.setHours(hours, minute, 0, 0);
    // The minute that is running right now means tomorrow.
    if (then - Date.now() < 10_000) then.setDate(then.getDate() + 1);
    return start((then - Date.now()) / 1000);
  };
  const quick = [15, 30, 60, 120].map((amount) => button(duration(amount * 60), () => void (minutes.value = amount), { kind: "chip" }));
  const form = h("div", { class: "timer" }, what, h("div", { class: "line" }, minutes, h("span", {}, t("min from now")), button(t("Set"), inMinutes, { kind: "main" })), h("div", { class: "chips" }, quick));
  if (clockToo) add(form, h("div", { class: "line" }, time, h("span", {}, t("today or tomorrow")), button(t("Set"), atTime)));
  add(form, warning);
  return form;
}

// ---- the timer that is running, in the strip at the bottom -----------------------------------

let running = null;
export const pill = h("div", { class: "pill", hidden: true });

export function show(schedule, isNew = false) {
  const before = running;
  running = schedule;
  pill.hidden = !schedule;
  if (!schedule) return;
  if (isNew) say(t("{0} at {1}", nameOf(schedule.action), clock(schedule.time)));
  if (before?.time !== schedule.time || before?.action !== schedule.action || !pill.childElementCount) {
    const left = h("span", {});
    pill.replaceChildren(glyph("history"), left, button(t("Cancel"), cancel, { kind: "small" }));
    pill.left = left;
  }
  const seconds = Math.max(0, (schedule.time - Date.now()) / 1000);
  // Minutes are rounded up: "1 min" until the last of them has begun.
  const rest = duration(seconds > 60 ? Math.ceil(seconds / 60) * 60 : seconds);
  pill.left.textContent = t("{0} in {1}", nameOf(schedule.action), rest);
}

async function cancel() {
  if (await act(call("cancel_schedule"), t("The timer is canceled"))) show(null);
}

export const followTimer = () => listen((vitals) => show(vitals.schedule));
