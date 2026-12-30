// Scenes: how everything on the desk was at one moment. They come with a click, with some keys or by themselves.

import { button, clockOf, glyph, h, minutesOf, panel, quiet, t, toggle } from "./kit.js";
import { act, ask, call, fill, say } from "./program.js";

let read = () => {};
/** One of them came or went by itself. */
export const scenesChanged = () => read();

export function scenes(app) {
  const list = h("div", { class: "scenes" });
  const name = h("input", { type: "text", maxlength: 40, placeholder: t("Name"), "aria-label": t("Name of the scene") });
  read = () =>
    list.isConnected &&
    fill(list, () => call("read_scenes"), (all) => (all.length ? all.flatMap(line).filter(Boolean) : quiet(t("Remembers the volumes, brightness, theme and power plan of this moment."))));
  const line = (scene) => [
    h(
      "div",
      { class: "scene", "data-active": String(scene.active) },
      button(scene.name, () => apply(scene), { title: scene.text, kind: "wide" }),
      button("", () => chooseWhen(app, scene).then((changed) => changed && read()), { sign: "bolt", title: t("Let {0} come by itself", scene.name), kind: scene.automatic ? "round set" : "round" }),
      button("", () => remove(scene), { sign: "cancel", title: t("Delete {0}", scene.name), kind: "round" }),
    ),
    scene.automatic && h("p", { class: "automatic", title: scene.automatic }, glyph("bolt"), h("span", {}, scene.automatic)),
  ];
  const apply = async (scene) => {
    const text = await act(call("apply_scene", { name: scene.name }));
    if (typeof text === "string") say(text);
    await read();
  };
  const remove = async (scene) => {
    if (await ask(t("Delete {0}?", scene.name), scene.text, t("Delete"), { danger: true })) {
      await act(call("delete_scene", { name: scene.name }), t("Scene deleted: {0}", scene.name));
      await read();
    }
  };
  const save = async () => {
    const wanted = name.value.trim();
    if (await act(call("save_scene", { name: wanted }), t("Scene saved: {0}", wanted))) {
      name.value = "";
      await read();
    }
  };
  const form = h("form", { class: "line", onsubmit: (event) => (event.preventDefault(), save()) }, name, button(t("Save"), save));
  setTimeout(() => read());
  return panel(t("Scenes"), list, form);
}

/** Asks for the programs and the hours that bring a scene. Answers whether something changed. */
async function chooseWhen(app, { name, when }) {
  let programs = [...when.programs];
  const chips = h("div", { class: "chips" });
  const showChips = () => {
    chips.hidden = programs.length === 0;
    chips.replaceChildren(
      ...programs.map((program) => button(program.name, () => ((programs = programs.filter((other) => other !== program)), showChips()), { sign: "cancel", kind: "chip", title: t("Take {0} off the list", program.name) })),
    );
  };
  showChips();
  const running = (await call("programs").catch(() => []))
    .filter(({ kind, name, processes }) => kind === "window" && name !== "Everyswitch" && processes.length)
    .map(({ name, processes }) => ({ name, file: processes[0].name }));
  const add = h("select", { autofocus: true, "aria-label": t("Add a program") }, h("option", { value: "" }, t("Add a program")), running.map(({ name }, i) => h("option", { value: i }, name)));
  add.addEventListener("change", () => {
    const program = running[add.value];
    if (program && !programs.some(({ file }) => file === program.file)) programs.push(program);
    add.value = "";
    showChips();
  });

  let daily = Boolean(when.hours);
  const time = (label, minute) => h("input", { type: "text", class: "time", value: clockOf(minute), maxlength: 8, "aria-label": label });
  const from = time(t("From"), when.hours?.from ?? 23 * 60);
  const until = time(t("Until"), when.hours?.until ?? 7 * 60);
  const hours = h("div", { class: "line", hidden: !daily }, from, h("span", { "aria-hidden": "true" }, "–"), until);
  const everyDay = toggle(t("Every day at these hours"), daily, async (on) => ((daily = on), (hours.hidden = !on), true));

  const { settings, offers } = app;
  const stay = async (stayInTray) => {
    const now = await act(call("change_settings", { change: { stayInTray } }));
    if (now) Object.assign(settings, now);
    return now;
  };
  const setting = (text, control) => h("div", { class: "setting" }, h("span", {}, text), control);
  const content = [
    h("h3", {}, t("While one of these programs is running")),
    chips,
    add,
    quiet(t("Only programs that are open now are in the list.")),
    setting(t("Every day at these hours"), everyDay),
    hours,
    quiet(t("When it is over, everything goes back to how it was. This works as long as Everyswitch is running, also in the tray.")),
    offers.tray && !settings.stayInTray && setting(t("Keep running in the tray"), toggle(t("Keep running in the tray"), false, stay)),
  ];
  const save = async () => {
    const [start, end] = [minutesOf(from.value), minutesOf(until.value)];
    if (daily && (start === undefined || end === undefined || start === end)) return void say(t("Type a time like 23:30"), { bad: true });
    const chosen = { programs, hours: daily ? { from: start, until: end } : null };
    return act(call("set_scene_when", { name, when: chosen }), programs.length || daily ? t("{0} comes by itself now", name) : t("{0} comes only when you choose it", name));
  };
  return ask(t("Let {0} come by itself", name), content, t("Save"), { check: save });
}
