// Installed programs: opening, removing and updating them.

import { add, button, day, filter, fold, glyph, h, heading, number, picture, quiet, row, rows, searchBox, size, t, tabs } from "../kit.js";
import { act, ask, call, fill } from "../program.js";

export function installed(root) {
  const place = h("div", { class: "stack" });
  let elements = [];
  let wanted = "";
  const nothing = quiet(t("Nothing found"));
  const search = (text) => {
    wanted = text;
    nothing.hidden = filter(elements, wanted) > 0 || elements.length === 0;
  };
  const show = (newElements) => {
    elements = newElements;
    search(wanted);
  };
  const box = searchBox(t("Search"), search);
  const views = tabs(
    [
      [t("Open"), startMenu],
      [t("Remove"), programs],
      [t("Update"), updates],
    ],
    place,
    (open, view, i) => {
      show([]);
      box.hidden = i === 2;
      open(view, (elements) => view.isConnected && show(elements));
    },
  );
  add(root, heading(t("Installed programs"), views, box), place, nothing);
  views.show(0);
}

function startMenu(place, show) {
  fill(place, () => call("read_apps"), (apps) => {
    const tiles = apps.map(({ id, name }) => {
      const tile = button("", () => act(call("open_app", { id }), t("Opened: {0}", name)), { kind: "tile", title: name });
      tile.append(picture(`shell:AppsFolder\\${id}`), h("span", { class: "name" }, name));
      tile.words = fold(name);
      return tile;
    });
    show(tiles);
    return h("div", { class: "tiles" }, tiles);
  });
}

function programs(place, show) {
  const read = () =>
    fill(place, () => call("read_installed"), (list) => {
      const elements = list.map((program) => {
        const facts = [program.publisher, program.version, program.installed && when(program.installed)].filter(Boolean).join(" · ");
        const element = row(
          { icon: picture(program.icon), name: program.name, detail: facts },
          h("span", { class: "figure" }, program.size ? size(program.size) : ""),
          program.folder && button("", () => act(call("open_folder", { path: program.folder })), { sign: "folder", title: t("Open its folder"), kind: "round" }),
          button(t("Remove"), () => remove(program, read)),
        );
        element.words = fold(`${program.name} ${program.publisher}`);
        return element;
      });
      show(elements);
      const total = list.reduce((sum, program) => sum + (program.size ?? 0), 0);
      return [quiet(t("{0} programs, {1} as far as they tell", number(list.length), size(total))), h("div", { class: "panel" }, rows(elements))];
    });
  read();
}

/** From 2026-12-28 to the way the user writes it. */
const when = (date) => `${day(`${date}T12:00`)} ${date.slice(0, 4)}`;

async function remove(program, read) {
  const text = program.store ? t("It is removed right away, together with its data.") : t("Its own uninstaller opens and asks you what to do.");
  if (!(await ask(t("Remove {0}?", program.name), text, t("Remove"), { danger: true }))) return;
  if (await act(call("uninstall", { id: program.id }), t("Finished removing: {0}", program.name))) read();
}

/** Has no search box, because there are never many. */
function updates(place) {
  const search = () => {
    place.replaceChildren(h("div", { class: "line" }, quiet(t("Looking for updates. This takes about half a minute…")), button(t("Stop"), () => call("stop_job", { name: "updates" }))));
    fill(place, () => call("find_updates"), (list) => {
      if (!list.length) return quiet(t("Everything is up to date"));
      const elements = list.map((update) => {
        const element = row({ icon: h("span", { class: "picture" }, glyph("apps")), name: update.name, detail: `${update.current} → ${update.available}` }, button(t("Update"), () => install([element])));
        element.update = update;
        return element;
      });
      return [h("div", { class: "line" }, quiet(t("{0} updates", number(list.length))), button(t("Update all"), () => install(elements.filter((element) => !element.done)), { kind: "main" })), h("div", { class: "panel" }, rows(elements))];
    });
  };
  // One after another: winget can't install two programs at once.
  let queue = Promise.resolve();
  const install = (elements) => {
    const work = elements.map((element) => {
      const { id, name } = element.update;
      const controls = element.querySelector(".controls");
      controls.replaceChildren(h("span", { class: "detail" }, t("Waiting…")));
      const one = queue.then(async () => {
        controls.replaceChildren(h("span", { class: "detail" }, t("Updating…")));
        const done = await act(call("install_update", { id }), t("Updated: {0}", name));
        element.done = Boolean(done);
        controls.replaceChildren(done ? h("span", { class: "detail" }, t("Updated")) : button(t("Try again"), () => install([element])));
      });
      queue = one;
      return one;
    });
    return Promise.all(work);
  };
  fill(place, () => call("has_winget"), (has) => {
    if (!has) return quiet(t("Updates need winget, which comes with the App Installer from the Microsoft Store."));
    return h("div", { class: "stack start" }, quiet(t("Everyswitch asks winget, the package manager of Windows, for newer versions of your programs. Nothing is installed before you say so.")), h("div", {}, button(t("Look for updates"), search, { kind: "main" })));
  });
}
