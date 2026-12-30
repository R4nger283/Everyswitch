// What comes with Windows and nobody asked for: apps, ads and tracking.

import { add, button, h, heading, number, panel, picture, quiet, rows, shield, t, tabs } from "../kit.js";
import { act, ask, call, fill, say, whenGone } from "../program.js";
import { tweakRow } from "./system.js";

export function debloat(root) {
  const place = h("div", { class: "stack" });
  let read;
  const views = tabs(
    [
      [t("Apps"), apps],
      [t("Ads and tracking"), switches],
    ],
    place,
    (open, view) => (read = open(view)),
  );
  add(root, heading(t("Debloat"), views), quiet(t("What comes with Windows and nobody asked for. Everything you change here can be undone in the history.")), h("div", { class: "stack" }, panel("", restoreBox()), place));
  views.show(0);
  return () => read();
}

/** A restore point before the first change of the day. Both tabs share the answer. */
const restore = { on: undefined, wanted: true, show() {} };
const restorePointIsThere = () => {
  restore.wanted = false;
  restore.show();
};

function restoreBox() {
  const box = h("input", { type: "checkbox", onchange: () => (restore.wanted = box.checked) });
  const detail = h("span", { class: "detail" });
  const page = button(t("System protection"), () => act(call("open_system_page", { target: "SystemPropertiesProtection.exe" })), { sign: "out", kind: "small" });
  const about = h("span", { class: "about" }, h("span", { class: "name" }, t("Make a restore point first")), detail);
  const element = h("div", { class: "restore" }, h("label", {}, box, about), page, shield());
  const show = () => {
    box.disabled = !restore.on;
    box.checked = Boolean(restore.on && restore.wanted);
    page.hidden = restore.on !== false;
    detail.textContent = restore.on === false ? t("System protection is turned off in Windows") : t("Windows can go back to it if something goes wrong. It takes up to a minute.");
  };
  restore.show = show;
  show();
  // It may have been turned on in the meantime.
  if (!restore.on) call("has_restore_points").then((on) => ((restore.on = on), show()), () => {});
  return element;
}

const wantsRestorePoint = () => Boolean(restore.on && restore.wanted);

function apps(place) {
  let lines = [];
  const chosen = () => lines.filter((line) => line.box?.checked);
  const total = h("strong", {});
  const start = button(t("Remove"), () => remove(), { kind: "main" });
  const count = () => {
    total.textContent = number(chosen().length);
    start.disabled = chosen().length === 0;
  };
  // One after another, so that each of them has its own line in the history and can come back alone.
  async function remove() {
    const list = chosen();
    const names = list.map((line) => line.name).join(", ");
    if (!(await ask(t("Remove these apps?"), `${names}. ${t("They go together with their data. The history can bring back the apps as long as Microsoft offers them.")}`, t("Remove"), { danger: true }))) return;
    if (wantsRestorePoint()) {
      say(t("Making a restore point…"));
      if (!(await act(call("make_restore_point")))) return;
      restorePointIsThere();
    }
    for (const line of list) line.state.textContent = t("Waiting…");
    let removed = 0;
    for (const { id, name, box, state } of list) {
      state.textContent = t("Removing…");
      const done = await act(call("remove_bloat", { id, name }));
      state.textContent = done ? t("Removed") : "";
      box.checked = false;
      box.disabled = Boolean(done);
      removed += done ? 1 : 0;
    }
    count();
    if (removed > 1 && removed === list.length) say(t("Removed: {0}", names));
  }
  const read = () =>
    fill(place, () => call("read_bloat"), (list) => {
      lines = list.map(({ id, name, description, icon, recommended, uninstaller }) => {
        const about = [picture(icon), h("span", { class: "about" }, h("span", { class: "name" }, name), h("span", { class: "detail" }, description))];
        if (uninstaller) {
          const controls = h("span", { class: "controls" });
          const element = h("div", { class: "row" }, h("span", { class: "no-box" }), about, controls);
          const gone = () => {
            controls.replaceChildren(h("span", { class: "state" }, t("Removed")));
            say(t("Finished removing: {0}", name));
          };
          add(controls, button(t("Remove"), async () => {
            if (await act(call("uninstall", { id: uninstaller }), t("The uninstaller of {0} is open", name))) whenGone(uninstaller, element, gone);
          }));
          return { element };
        }
        const box = h("input", { type: "checkbox", checked: recommended, onchange: count });
        const state = h("span", { class: "state" });
        return { id, name, box, state, element: h("label", { class: "row" }, box, about, h("span", { class: "controls" }, state)) };
      });
      count();
      if (!lines.length) return quiet(t("Nothing left to remove"));
      return panel("", quiet(t("Chosen are the ones hardly anybody misses.")), h("div", { class: "rows" }, lines.map((line) => line.element)), h("div", { class: "line end" }, h("span", {}, t("Chosen:"), " ", total), start));
    });
  read();
  return read;
}

function switches(place) {
  const counter = quiet("");
  const all = button(t("Turn everything off"), () => turnOff(), { kind: "main" });
  let list = [];
  const count = () => {
    const on = place.querySelectorAll("[role=switch][aria-checked=true]").length;
    counter.textContent = t("Switched on: {0} of {1}", number(on), number(list.length));
    all.disabled = on === 0;
  };
  async function turnOff() {
    const restorePoint = wantsRestorePoint();
    if (restorePoint) say(t("Making a restore point…"));
    if ((await act(call("turn_off_bloat", { restorePoint }))) && restorePoint) restorePointIsThere();
    await read();
  }
  const read = async () => {
    await fill(place, () => call("read_tweaks"), (tweaks) => {
      list = tweaks.filter((tweak) => tweak.bloat);
      const groups = [...new Set(list.map((tweak) => tweak.group))];
      return [
        h("div", { class: "line" }, all, counter),
        ...groups.map((group) => panel(group, rows(list.filter((tweak) => tweak.group === group).map((tweak) => tweakRow(tweak, count))))),
        quiet(t("Some of these change only after you sign in again.")),
      ];
    });
    count();
  };
  read();
  return read;
}
