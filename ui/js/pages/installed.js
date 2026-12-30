// Installed programs: opening, removing and updating them.

import { add, button, day, figure, filter, fold, glyph, h, heading, linux, number, picture, quiet, row, rows, searchBox, size, t, tabs } from "../kit.js";
import { act, ask, call, fill, say, whenGone } from "../program.js";

export function installed(root) {
  const place = h("div", { class: "stack" });
  let elements = [];
  let wanted = "";
  const nothing = quiet(t("Nothing found"));
  nothing.hidden = true;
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
    const tiles = apps.map(({ id, name, icon }) => {
      const tile = button("", () => act(call("open_app", { id }), t("Opened: {0}", name)), { kind: "tile", title: name });
      tile.append(picture(icon), h("span", { class: "name" }, name));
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
        const facts = [program.origin, program.publisher, program.version, program.installed && when(program.installed)].filter(Boolean).join(" · ");
        const element = row(
          { icon: picture(program.icon), name: program.name, detail: facts },
          h("span", { class: "figure" }, program.size ? size(program.size) : ""),
          program.folder && button("", () => act(call("open_folder", { path: program.folder })), { sign: "folder", title: t("Open its folder"), kind: "round" }),
          button(t("Remove"), () => remove(program, element, read)),
        );
        element.words = fold(`${program.name} ${program.publisher}`);
        return element;
      });
      show(elements);
      const total = list.reduce((sum, program) => sum + (program.size ?? 0), 0);
      return [quiet(t("Programs: {0}, together {1} as far as they tell", number(list.length), size(total))), h("div", { class: "panel" }, rows(elements))];
    });
  read();
}

/** From 2026-12-28 to the way the user writes it. */
const when = (date) => `${day(`${date}T12:00`)} ${date.slice(0, 4)}`;

async function remove(program, element, read) {
  const others = await act(call("goes_with", { id: program.id }));
  if (!others) return;
  const text = program.ownUninstaller ? t("Its own uninstaller opens and asks you what to do.") : linux ? t("It is removed right away. What it saved in your home folder stays.") : t("It is removed right away, together with its data.");
  const more = others.length ? ` ${t("These go with it: {0}.", others.join(", "))}` : "";
  if (!(await ask(t("Remove {0}?", program.name), text + more, t("Remove"), { danger: true }))) return;
  const done = t("Finished removing: {0}", program.name);
  const answer = await act(call("uninstall", { id: program.id }), program.ownUninstaller ? t("The uninstaller of {0} is open", program.name) : done);
  if (!answer) return;
  if (!program.ownUninstaller) return read();
  whenGone(program.id, element, () => {
    say(done);
    read();
  });
}

const ALL_PACKAGES = "apt:*";

/** Has no search box, because there are never many. */
function updates(place) {
  const search = () => {
    place.replaceChildren(h("div", { class: "line" }, quiet(t("Looking for updates. This takes about half a minute…")), button(t("Stop"), () => call("stop_job", { name: "updates" }))));
    fill(place, () => call("find_updates"), (list) => {
      if (!list.length) return quiet(t("Everything is up to date"));
      const elements = list.map((update) => {
        const element = row({ icon: update.icon ? picture(update.icon) : h("span", { class: "picture" }, glyph("apps")), name: update.name, detail: update.current && figure(`${update.current} → ${update.available}`) }, button(t("Update"), () => install([element])));
        element.update = update;
        return element;
      });
      return [h("div", { class: "line" }, quiet(t("There is a newer version of these")), button(t("Update all"), () => install(elements.filter((element) => !element.done)), { kind: "main" })), h("div", { class: "panel" }, rows(elements))];
    });
  };
  // One after another: no package manager can install two programs at once.
  let queue = Promise.resolve();
  const finish = (element, done) => {
    element.done = done;
    element.querySelector(".controls").replaceChildren(done ? h("span", { class: "detail" }, t("Updated")) : button(t("Try again"), () => install([element])));
  };
  const install = (elements) => {
    const all = elements.some((element) => element.update.id === ALL_PACKAGES);
    const work = elements.filter(({ update: { id } }) => !all || id === ALL_PACKAGES || !id.startsWith("apt:")).map((element) => {
      const { id, name } = element.update;
      const controls = element.querySelector(".controls");
      controls.replaceChildren(h("span", { class: "detail" }, t("Waiting…")));
      const one = queue.then(async () => {
        controls.replaceChildren(h("span", { class: "detail" }, t("Updating…")));
        const done = await act(call("install_update", { id }), t("Updated: {0}", name));
        finish(element, Boolean(done));
        // One of them stands for all packages of the system.
        if (done && id === ALL_PACKAGES) for (const other of place.querySelectorAll(".row")) if (other.update.id.startsWith("apt:")) finish(other, true);
      });
      queue = one;
      return one;
    });
    return Promise.all(work);
  };
  fill(place, () => call("can_update"), (can) => {
    if (!can) return quiet(linux ? t("There is no package manager here that Everyswitch knows.") : t("Updates need winget, which comes with the App Installer from the Microsoft Store."));
    return h("div", { class: "stack start" }, quiet(t("Everyswitch asks the package manager for newer versions of your programs. Nothing is installed before you say so.")), h("div", {}, button(t("Look for updates"), search, { kind: "main" })));
  });
}
