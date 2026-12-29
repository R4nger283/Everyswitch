// Room on the disks: what can be cleaned up and what takes the most of it.

import { add, button, choice, glyph, h, heading, linux, number, panel, percent, quiet, shield, size, t, tabs } from "../kit.js";
import { act, ask, call, channel, fill, say } from "../program.js";

export function disk(root) {
  const drives = h("div", { class: "drives" });
  const place = h("div", { class: "stack" });
  let known = [];
  const readDrives = () => fill(drives, () => call("drives"), (list) => (known = list).map(driveBar));
  const first = readDrives();
  const views = tabs(
    [
      [t("Clean up"), (view) => cleanup(view, readDrives)],
      [t("What takes up space"), (view) => explore(view, known, readDrives)],
    ],
    place,
    async (open, view) => {
      // The drives are above the view and would push it down.
      await first;
      if (view.isConnected) open(view);
    },
  );
  add(root, heading(t("Disk"), views), drives, place);
  views.show(0);
}

function driveBar({ id, name, total, free }) {
  const used = (100 * (total - free)) / total;
  const kind = used > 95 ? "critical" : used > 88 ? "tight" : "";
  const bar = h("div", { class: `bar ${kind}`, role: "meter", "aria-label": t("Used on {0}", id), "aria-valuemin": 0, "aria-valuemax": 100, "aria-valuenow": Math.round(used) }, h("i"));
  bar.firstChild.style.width = `${used}%`;
  return h("div", { class: "drive panel" }, h("h2", {}, `${name} (${id})`), bar, h("span", { class: "detail" }, t("{0} free of {1}", size(free), size(total))));
}

// ---- cleaning up -----------------------------------------------------------------------------

function cleanup(place, readDrives) {
  let lines = [];
  const total = h("strong", {});
  const start = button(t("Clean up"), () => clean(), { kind: "main", disabled: true });
  const chosen = () => lines.filter((line) => line.box.checked);
  const count = () => {
    const bytes = chosen().reduce((sum, line) => sum + (line.bytes ?? 0), 0);
    total.textContent = size(bytes);
    start.disabled = bytes === 0;
  };
  async function measure() {
    count();
    for (const line of lines) {
      if (!line.element.isConnected) return;
      try {
        line.bytes = (await call("measure", { kind: line.id })).bytes;
        line.amount.textContent = line.bytes ? size(line.bytes) : t("nothing");
      } catch (error) {
        line.bytes = 0;
        line.amount.textContent = error.message;
      }
      count();
    }
  }
  async function clean() {
    const kinds = chosen().filter((line) => line.bytes);
    const names = kinds.map((line) => line.name).join(", ");
    if (!(await ask(t("Delete {0}?", total.textContent), linux ? t("{0}. This does not go to the trash.", names) : t("{0}. This does not go to the Recycle Bin.", names), t("Delete"), { danger: true }))) return;
    const freed = await act(call("clean", { kinds: kinds.map((line) => line.id) }));
    if (freed !== undefined) say(t("{0} freed", size(freed)));
    readDrives();
    await measure();
  }
  fill(place, () => call("cleanup_kinds"), (kinds) => {
    lines = kinds.map(({ id, name, description, needsAdmin, recommended }) => {
      const box = h("input", { type: "checkbox", checked: recommended, onchange: count });
      const amount = h("span", { class: "figure" }, t("measuring…"));
      const element = h("label", { class: "row" }, box, h("span", { class: "about" }, h("span", { class: "name" }, name), h("span", { class: "detail" }, description)), h("span", { class: "controls" }, shield(needsAdmin), amount));
      return { id, name, box, amount, element };
    });
    queueMicrotask(measure);
    return panel("", h("div", { class: "rows" }, lines.map((line) => line.element)), h("div", { class: "line end" }, h("span", {}, t("Chosen:"), " ", total), start));
  });
}

// ---- what takes up space ---------------------------------------------------------------------

function explore(place, drives, readDrives) {
  const result = h("div", { class: "stack" });
  const drive = choice(t("Drive"), drives.map(({ id, name, root }) => [root, `${name} (${id})`]), drives[0]?.root);
  const look = async () => {
    const progress = quiet(t("Counting…"));
    const heard = channel(({ files, place }) => (progress.textContent = t("Files so far: {0}, now in {1}", number(files), place)));
    result.replaceChildren(h("div", { class: "line" }, button(t("Stop"), () => call("stop_job", { name: "analyze" })), progress));
    try {
      show(await call("analyze", { path: drive.value, channel: heard }));
    } catch (error) {
      result.replaceChildren(quiet(error.message));
    }
  };
  const open = async (path) => {
    const folder = await act(call("folder", { path }));
    if (folder) show(folder);
  };

  function show({ folder, above, items }) {
    const crumbs = [...above.map(({ name, path }) => h("button", { type: "button", class: "crumb", onclick: () => open(path) }, h("bdi", {}, name), glyph("right"))), h("strong", { dir: "auto" }, folder.name)];
    const largest = items[0]?.size ?? 1;
    // Files below 5 MB are only counted, see core/src/disk.rs. Nobody frees space with those.
    const shown = items.slice(0, 100);
    const rest = folder.size - shown.reduce((sum, item) => sum + item.size, 0);
    result.replaceChildren(
      panel(
        "",
        h("div", { class: "crumbs" }, crumbs, h("span", { class: "detail" }, t("{0}, files: {1}", size(folder.size), number(folder.files)))),
        h("div", { class: "rows sizes" }, shown.map((item) => sizeRow(item, folder, largest))),
        rest > 0 && quiet(t("{0} in small files", size(rest))),
      ),
    );
  }

  function sizeRow(item, folder, largest) {
    const bar = h("span", { class: "bar" }, h("i"));
    bar.firstChild.style.width = `${(100 * item.size) / largest}%`;
    const shared = item.shared > item.size / 20 && t("{0} of it is also in another folder", size(item.shared));
    const about = h("span", { class: "about" }, h("span", { class: "name" }, item.name), shared && h("span", { class: "detail" }, shared));
    const what = item.folder ? h("button", { type: "button", class: "what", onclick: () => open(item.path) }, glyph("folder"), about) : h("span", { class: "what" }, glyph("file"), about);
    return h(
      "div",
      { class: "size-row" },
      what,
      bar,
      h("span", { class: "figure" }, size(item.size)),
      h("span", { class: "figure dim" }, percent((100 * item.size) / Math.max(folder.size, 1))),
      button("", () => act(call("show_in_folder", { path: item.path })), { sign: "folder", title: t("Show in folder"), kind: "round" }),
      button("", () => recycle(item), { sign: "delete", title: item.protected ?? (linux ? t("Move to the trash") : t("Move to the Recycle Bin")), kind: "round", disabled: Boolean(item.protected) }),
    );
  }

  async function recycle(item) {
    const room = item.shared ? t("Only {0} becomes free, because the rest is also in another folder.", size(item.size - item.shared)) : "";
    if (!(await ask(linux ? t("Move {0} to the trash?", item.name) : t("Move {0} to the Recycle Bin?", item.name), `${t("{0}. You can get it back from there.", size(item.size))} ${room}`, t("Move"), { danger: true }))) return;
    const folder = await act(call("recycle", { path: item.path }), linux ? t("Moved to the trash: {0}", item.name) : t("Moved to the Recycle Bin: {0}", item.name));
    if (folder?.folder) show(folder);
    readDrives();
  }

  add(place, h("div", { class: "line" }, drive, button(t("Look"), look, { kind: "main" }), quiet(t("Lists the largest folders and files first."))), result);
}
