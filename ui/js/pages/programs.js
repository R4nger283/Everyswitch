// What is running: programs with their processes, and open windows.

import { add, button, byName, choice, filter, fold, glyph, h, heading, linux, number, percent, picture, quiet, row, rows, searchBox, size, t, tabs, toggle } from "../kit.js";
import { act, ask, call, every, fill, say } from "../program.js";

const KINDS = () => [
  ["window", t("With a window")],
  ["background", t("In the background")],
  ["system", t("Parts of the system")],
];

const COLUMNS = () => [
  ["name", t("Program")],
  ["cpu", t("Processor")],
  ["memory", t("Memory")],
  ["disk", t("Disk")],
];

export function programs(root, { offers }) {
  const place = h("div", { class: "stack" });
  let view;
  const search = searchBox(t("Search"), (wanted) => view.search(wanted));
  const open = (make, element) => {
    view = make(element);
    view.search(fold(search.querySelector("input").value.trim()));
  };
  const views = offers.openWindows && tabs([[t("Programs"), programList], [t("Open windows"), windowList]], place, open);
  const restart = async () => {
    const sure = await ask(t("Restart Windows Explorer?"), t("The taskbar disappears for a moment and open folders are closed. This helps when the taskbar is stuck."), t("Restart"));
    if (sure) await act(call("restart_explorer"), t("Windows Explorer was restarted"));
  };
  add(root, heading(t("Running programs"), views, search, !linux && button(t("Restart Explorer"), restart, { title: t("Helps when the taskbar is stuck") })), place);
  if (views) views.show(0);
  else open(programList, place);
}

// ---- programs --------------------------------------------------------------------------------

function programList(place) {
  let sorted = "memory";
  let wanted = "";
  let resting = false;
  let last = [];
  const entries = new Map();
  const head = h("div", { class: "program-row head" });
  const showHead = () =>
    head.replaceChildren(
      ...COLUMNS().map(([id, name]) => h("button", { type: "button", "aria-pressed": String(sorted === id), onclick: () => ((sorted = id), showHead(), show(last, true)) }, name, sorted === id && glyph("down"))),
      h("span", {}),
    );
  showHead();
  const groups = KINDS().map(([kind, name]) => {
    const count = h("span", { class: "count" });
    const list = h("div", { class: "program-list" });
    return { kind, count, list, element: h("section", {}, h("h2", {}, name, " ", count), list) };
  });
  const list = h("div", { class: "panel flat" }, head, groups.map((group) => group.element));
  // Rows must not jump away from under the pointer.
  list.addEventListener("pointerenter", () => (resting = true));
  list.addEventListener("pointerleave", () => ((resting = false), show(last)));
  place.append(list);

  const order = { name: byName, cpu: (a, b) => b.cpu - a.cpu || byName(a, b), memory: (a, b) => b.memory - a.memory, disk: (a, b) => b.disk - a.disk || byName(a, b) };
  function show(all, force = false) {
    last = all;
    const ids = new Set(all.map((program) => program.id));
    for (const [id, entry] of entries) {
      if (!ids.has(id)) {
        entry.remove();
        entries.delete(id);
      }
    }
    for (const group of groups) {
      const members = all.filter((program) => program.kind === group.kind).sort(order[sorted]);
      group.count.textContent = number(members.length);
      for (const program of members) {
        let entry = entries.get(program.id);
        if (!entry) entries.set(program.id, (entry = programEntry(program)));
        entry.show(program);
        if (entry.parentElement !== group.list || force) group.list.append(entry);
      }
      if (!resting || force) {
        // Only what is in the wrong place moves, so that the page keeps still.
        members.forEach((program, i) => {
          const entry = entries.get(program.id);
          if (group.list.children[i] !== entry) group.list.insertBefore(entry, group.list.children[i]);
        });
      }
    }
    search(wanted);
  }
  function search(text) {
    wanted = text;
    for (const group of groups) group.element.hidden = filter([...group.list.children], wanted) === 0;
  }
  every(2, list, async () => {
    try {
      show(await call("programs"));
    } catch (error) {
      say(error.message, { bad: true });
    }
  });
  return { search };
}

const disk = (bytes) => (bytes < 1024 * 100 ? "" : t("{0}/s", size(bytes)));

function programEntry(program) {
  const cells = [h("span", { class: "figure" }), h("span", { class: "figure" }), h("span", { class: "figure" })];
  const count = h("span", { class: "count" });
  const state = h("span", { class: "state" });
  const more = h("div", { class: "more", hidden: true });
  const name = h("button", { type: "button", class: "program", "aria-expanded": "false", onclick: () => expand() }, glyph("right"), picture(program.path), h("span", { class: "name" }, program.name), count, state);
  const end = button(t("End"), () => endProgram(entry.program), { kind: "small", disabled: program.critical, title: program.critical ? t("The system needs it") : undefined });
  const entry = h("div", { class: "entry" }, h("div", { class: "program-row" }, name, cells, end), more);
  entry.words = fold(`${program.name} ${program.processes.map((process) => process.name).join(" ")}`);
  entry.show = (now) => {
    entry.program = now;
    cells[0].textContent = now.cpu < 0.05 ? "" : percent(Math.max(now.cpu, 1));
    cells[1].textContent = size(now.memory);
    cells[2].textContent = disk(now.disk);
    count.textContent = now.processes.length > 1 ? `×${now.processes.length}` : "";
    state.textContent = now.suspended ? t("frozen") : "";
    if (!more.hidden) more.show?.(now);
  };
  async function expand() {
    more.hidden = !more.hidden;
    name.setAttribute("aria-expanded", String(!more.hidden));
    if (more.hidden) return;
    await fill(more, () => call("program_state", { id: program.id }), (details) => programDetails(more, entry, details));
    more.show?.(entry.program);
  }
  return entry;
}

async function endProgram(program) {
  if (program.kind === "window") {
    // A program with a window gets the chance to ask about unsaved work.
    const asked = await call("close_program", { id: program.id }).catch(() => false);
    if (asked) return say(t("Asked to close: {0}", program.name));
  }
  const text = program.kind === "system" ? t("This belongs to the system. Something may stop working until the next start.") : t("Anything not saved in it is lost.");
  if (await ask(t("End {0}?", program.name), text, t("End"), { danger: true })) await act(call("end_program", { id: program.id }));
}

function programDetails(more, entry, details) {
  const { id, name, path, critical } = entry.program;
  const priorities = [
    ["low", t("Low")],
    ["belowNormal", t("Below normal")],
    ["normal", t("Normal")],
    ["aboveNormal", t("Above normal")],
    ["high", t("High")],
  ];
  const setPriority = (priority) => act(call("set_priority", { id, priority }), t("Priority of {0}: {1}", name, priorities.find(([value]) => value === priority)[1]));
  const force = async () => {
    if (await ask(t("End {0}?", name), t("Anything not saved in it is lost."), t("End"), { danger: true })) await act(call("end_program", { id }));
  };
  const frozen = toggle(t("Frozen"), entry.program.suspended, (freeze) => act(call("freeze_program", { id, freeze }), freeze ? t("Frozen: {0}", name) : t("Running again: {0}", name)), { disabled: critical });
  const list = h("div", { class: "processes" });
  more.show = (program) => {
    frozen.show(program.suspended);
    list.replaceChildren(
      ...[...program.processes]
        .sort((a, b) => b.memory - a.memory)
        .slice(0, 40)
        .map((process) =>
          h("div", { class: "process" }, h("span", { class: "name" }, process.name), h("span", { class: "figure" }, process.pid), h("span", { class: "figure" }, size(process.memory)), button(t("End"), () => endProcess(program, process), { kind: "small", disabled: process.critical })),
        ),
    );
  };
  return h(
    "div",
    { class: "details" },
    path && h("p", { class: "path" }, path),
    h(
      "div",
      { class: "line wrap" },
      button(t("End without asking"), force, { disabled: critical }),
      path && button(t("Show in folder"), () => act(call("show_in_folder", { path })), { sign: "folder" }),
      h("label", {}, t("Priority"), choice(t("Priority"), priorities, details.priority ?? "normal", setPriority, { disabled: details.priority === null })),
      h("label", { title: t("It stops where it is and uses no processor until you wake it") }, t("Frozen"), frozen),
      path && !linux && h("label", {}, t("No internet"), toggle(t("No internet"), details.blocked, (blocked) => act(call("block_internet", { path, blocked })))),
    ),
    list,
  );
}

async function endProcess(program, process) {
  const text = t("{0} is one of {1} processes of {2}. Anything not saved in it is lost.", process.pid, program.processes.length, program.name);
  if (await ask(t("End this process?"), text, t("End"), { danger: true })) await act(call("end_process", { id: program.id, pid: process.pid }));
}

// ---- windows ---------------------------------------------------------------------------------

function windowList(place) {
  const list = rows();
  let wanted = "";
  let shown = "";
  place.append(h("div", { class: "panel" }, list));
  const search = (text) => {
    wanted = text;
    filter([...list.children].filter((element) => element.words !== undefined), wanted);
  };
  const read = async () => {
    const windows = await call("read_windows");
    // Drawn again only after a change, so that nothing moves under the pointer.
    const now = JSON.stringify(windows.map((w) => [w.handle, w.title, w.minimized, w.topmost]));
    if (now === shown) return;
    shown = now;
    const byHandle = [...windows].sort((a, b) => a.handle - b.handle);
    list.replaceChildren(...(byHandle.length ? byHandle.map(windowRow) : [h("li", {}, quiet(t("No window is open")))]));
    search(wanted);
  };
  const change = async (handle, step) => {
    const done = await act(call("change_window", { handle, step }));
    setTimeout(read, 300);
    return done;
  };
  const windowRow = ({ handle, title, path, minimized, topmost }) => {
    const pin = h("label", {}, t("Always on top"), toggle(t("Always on top"), topmost, (on) => change(handle, on ? "pin" : "unpin")));
    const element = row(
      { icon: picture(path), name: title, detail: minimized && t("Minimized") },
      pin,
      button(t("Bring to front"), () => change(handle, "front")),
      button("", () => change(handle, "minimize"), { sign: "minimize", title: t("Minimize"), kind: "round", disabled: minimized }),
      button("", () => change(handle, "close"), { sign: "cancel", title: t("Close"), kind: "round" }),
    );
    element.words = fold(title);
    return element;
  };
  every(2, list, () => read().catch((error) => say(error.message, { bad: true })));
  return { search };
}
