// Presses everything there is on every page. Only the commands that read from the computer really run. All others get
// a made up answer, so nothing is changed. In the end each of them must have been asked for by some button.

import { readFileSync } from "node:fs";
import { join } from "node:path";

/** Runs before the scripts of the page. A command that is not known as harmless here is never passed on. */
export function standIn(core) {
  const READING = "ready watch_sound stop_sound watch_metrics stop_metrics monitors monitor_controls power_state programs program_state read_windows read_apps read_installed is_installed read_startup read_services drives cleanup_kinds read_network ping connections read_devices read_tweaks check_computer read_bloat read_input read_system_pages goes_with refresh_suggestions suggest";
  const LINES = "set_autostart undo choose_audio_device keep_mode choose_plan set_timeout restart_to_firmware end_program end_process block_internet set_startup change_service set_service_start set_dns set_device set_tweak set_input remove_bloat turn_off_bloat make_restore_point";
  const [reading, lines] = [READING, LINES].map((names) => names.split(" "));
  window.harmless = reading;
  const asked = (window.asked = new Set());
  const later = (value) => new Promise((done) => setTimeout(() => done(value), 250));
  const line = (title, id = "1") => ({ id, time: Date.now(), title, canUndo: true, undone: false });
  const item = (name, folder) => ({ name, path: `Z:\\${name}`, folder, size: 6e9, files: 3, shared: folder ? 4e9 : 0, protected: null });
  // A computer without screens or programs still has to show every button.
  const orElse = (command, otherwise, isEnough = (list) => list.length) => async (values) => {
    const list = await core.invoke(command, values).catch(() => []);
    return isEnough(list) ? list : otherwise;
  };
  const mode = (hz) => ({ width: 1920, height: 1080, hz });
  const place = { folder: item("Games", true), above: [{ name: "Z:", path: "Z:\\" }], items: [item("Folder", true), item("Film.mp4", false)] };
  let settings;
  let closed = 0;
  const made = {
    async start() {
      const start = await core.invoke("start");
      window.offers = start.offers;
      settings = { ...start.settings, commands: ["Get-Date"] };
      // The answers about shortcuts are made up, so that they can be tried on every desktop.
      return { ...start, settings, offers: { ...start.offers, hotkey: true } };
    },
    change_settings: ({ change }) => (settings = { ...settings, ...change }),
    read_history: () => [line("A change"), { ...line("Another one", "2"), undone: true, canUndo: false }],
    read_scenes: () => ["Gaming", "Night"].map((name, i) => ({ name, text: "Volume 30", when: { programs: i ? [] : [{ name: "Game", file: "game.exe" }], hours: null }, automatic: i ? "" : "Game", active: !i })),
    read_shortcuts: () => [{ keys: "Ctrl+Alt+F8", title: "Microphone on or off", works: true }],
    newer_version: () => ({ version: "9.9.9", canInstall: true }),
    has_restore_points: () => true,
    schedule: ({ action, seconds }) => ({ action, time: Date.now() + seconds * 1000 }),
    cancel_schedule: () => true,
    // The first program can't be asked to close, the next one can.
    close_program: () => closed++ > 0,
    monitors: orElse("monitors", [{ device: "X", name: "A screen", main: true, current: mode(60), modes: [mode(144), mode(60)], asksItself: false }], (list) => list.some(({ modes, asksItself }) => modes.length > 1 && !asksItself)),
    monitor_controls: orElse("monitor_controls", [{ device: "X", brightness: 50, contrast: 50 }], (list) => list.some(({ brightness }) => brightness !== null)),
    async power_state() {
      const state = await core.invoke("power_state");
      return state.plans.length ? state : { ...state, plans: ["One", "Two"].map((name, i) => ({ id: name, name, active: i === 1 })) };
    },
    read_installed: orElse("read_installed", [{ id: "x", name: "A program", publisher: "Somebody", version: "1", size: 5e6, installed: "2026-01-02", icon: null, folder: "Z:\\", origin: null, ownUninstaller: false }]),
    is_installed: () => false,
    goes_with: () => ["one-more"],
    read_startup: orElse("read_startup", ["userFolder", "commonFolder"].map((source) => ({ source, id: source, name: source, command: "x", program: null, enabled: true, needsAdmin: false }))),
    read_services: orElse("read_services", ["running", "stopped"].map((state) => ({ id: state, name: `A ${state} one`, description: "", state, pid: 0, startType: "manual", program: null, system: false })), (list) => list.some(({ system }) => !system)),
    read_devices: orElse("read_devices", [true, false].map((enabled) => ({ id: String(enabled), name: "A device", group: "Things", enabled, problem: null, canDisable: true, needsAdmin: true }))),
    async read_network() {
      const network = await core.invoke("read_network");
      const adapter = { id: "x", name: "A network", model: "A card", enabled: true, connected: true, wireless: false, ip: "10.0.0.2", gateway: "10.0.0.1", dns: ["10.0.0.1"], manualDns: false, mac: "", speed: 1e9, device: "x" };
      return network.adapters.length ? network : { ...network, adapters: [adapter] };
    },
    // One of each kind. The page to look at is this one, so that the test stays here.
    check_computer: () => [
      { name: "A slow screen", detail: "60 Hz", good: false, remedy: { type: "mode", device: "X", mode: mode(144), asksItself: false } },
      { name: "A slow plan", detail: "One", good: false, remedy: { type: "plan", id: "Two", name: "Two" } },
      { name: "A switch", detail: "It is off", good: false, remedy: { type: "tweak", id: "x", value: 1 } },
      { name: "A page", detail: "There is more", good: false, remedy: { type: "page", page: "optimizer" } },
      { name: "A good thing", detail: "It is fast", good: true, remedy: null },
    ],
    read_bloat: () => ["One", "Two", "Three"].map((name, i) => ({ id: name, name, description: "Nobody asked for it", icon: null, recommended: i === 0, uninstaller: i === 2 ? "x" : null })),
    read_input: orElse("read_input", [{ name: "mouseSpeed", lowest: 1, highest: 20, value: 10 }], (list) => list.some(({ value }) => value !== null)),
    read_system_pages: orElse("read_system_pages", [{ target: "x", name: "A page", keywords: "", display: true }]),
    can_update: () => true,
    find_updates: () => later(["One", "Two", "Three"].map((name) => ({ id: name, name, current: "1.0", available: "2.0" }))),
    measure: () => ({ bytes: 5e8, files: 7 }),
    clean: () => 5e8,
    analyze: () => later(place),
    folder: () => place,
    recycle: () => place,
    async run_console({ channel }) {
      channel.onmessage([{ output: "Hello" }]);
      await later();
      channel.onmessage([{ end: 0 }]);
    },
  };
  return new Proxy(made, {
    get: (made, command) =>
      reading.includes(command) ? made[command] : (values) => {
        asked.add(command);
        return made[command]?.(values) ?? (lines.includes(command) ? line(`Did ${command}`) : null);
      },
  });
}

/** Runs in the page. Presses every kind of control twice, and answers its question first with yes and then with no. */
async function press() {
  const page = document.querySelector("#page");
  const pause = (time) => new Promise((done) => setTimeout(done, time));
  const times = new Map();
  const faults = [];
  const nameOf = (element) => (element.getAttribute("aria-label") ?? element.textContent).trim();
  /** The same button in another line of a list is of the same kind. */
  const kindOf = (element) => {
    const around = element.closest(".process, .row, .size-row, .entry, .channel, .scene, .saved");
    const own = around?.querySelector(".name, button")?.textContent;
    const many = element.matches(".tile, .chip, .crumb, [type=radio], button.what, button.program");
    const tab = page.querySelector("[aria-selected=true]")?.textContent;
    return [tab, around?.className, element.tagName, element.type, element.className, many ? "" : nameOf(element).replace(own || "?", "…")].join(" ");
  };
  /** Waits until everything that was asked for has come. */
  const settled = async () => {
    let [before, same] = [0, 0];
    for (let i = 0; i < 150 && same < 6; i++) {
      await pause(60);
      const now = page.querySelectorAll("*").length;
      same = now === before && !/One moment…/.test(page.textContent) ? same + 1 : 0;
      before = now;
    }
  };
  const event = (element, ...names) => names.forEach((name) => element.dispatchEvent(new Event(name, { bubbles: true })));
  const use = async (element) => {
    if (element.matches("select")) {
      element.selectedIndex = (element.selectedIndex + 1) % element.options.length;
      event(element, "change");
    } else if (element.matches("[type=range]")) {
      element.value = (Number(element.min) + Number(element.max)) / 2;
      event(element, "input", "change");
    } else if (element.matches("[type=search]")) {
      for (const text of ["e", ""]) {
        element.value = text;
        event(element, "input");
        await pause(20);
      }
    } else if (element.matches(".keys")) {
      element.dispatchEvent(new KeyboardEvent("keydown", { key: "F9", keyCode: 120, ctrlKey: true, altKey: true, bubbles: true }));
    } else if (element.matches("[type=text]")) {
      element.value ||= "test";
      event(element, "input");
    } else element.click();
  };
  let rested = false;
  for (;;) {
    await pause(15);
    const controls = [...page.querySelectorAll("button, summary, input, select")]
      // Another language would load the page again.
      .filter((element) => element.checkVisibility() && !element.disabled && nameOf(element) !== "Language")
      .map((element) => ({ element, kind: kindOf(element), isTab: element.matches("[role=tab]") }))
      .filter(({ kind, isTab }) => (times.get(kind) ?? 0) < (isTab ? 1 : 2));
    // What was pressed least comes first, but the texts before everything that needs them. Another tab only when this
    // one is done.
    const rank = ({ element, kind, isTab }) => (isTab ? 10 : element.matches("[type=text]") ? -10 : 0) + (times.get(kind) ?? 0);
    const next = controls.reduce((best, one) => (!best || rank(one) < rank(best) ? one : best), undefined);
    if ((!next || next.isTab) && !rested) {
      await settled();
      rested = true;
      continue;
    }
    if (!next) return { pressed: times.size, faults };
    rested = false;
    const time = (times.get(next.kind) ?? 0) + 1;
    times.set(next.kind, time);
    await use(next.element);
    await pause(15);
    for (let dialog; (dialog = document.querySelector("dialog[open]")); await pause(20)) {
      const answers = dialog.querySelectorAll(".answers button");
      if (/undefined|NaN|\[object|\{\d\}/.test(dialog.textContent)) faults.push(`${next.kind}: ${dialog.textContent}`);
      (answers[time - 1] ?? dialog.querySelector("button")).click();
    }
    const message = document.querySelector(".message");
    if (message.matches(".bad")) faults.push(`${next.kind}: ${message.textContent}`);
    message.classList.remove("bad");
  }
}

/** The window has to be opened with `standIn`. `elsewhere` are the commands that something outside of the pages asks for. */
export async function pressEverything(window, { pages, elsewhere, check }) {
  await window.until("the page", () => window.asked && document.querySelector("#page h1"));
  // Before anything is pressed: is the stand-in really there?
  if (!(await window.run(() => window.asked?.has("start")))) throw new Error("the commands would really run");
  let pressed = 0;
  for (const page of pages) {
    await window.go(page);
    // The sound comes by itself, on a slow computer a little later than the rest.
    if (page === "desk") await window.until("the sound", () => document.querySelector("#page .channel button"), 5).catch(() => undefined);
    const result = await window.run(press);
    pressed += result.pressed;
    for (const fault of result.faults) check(`${page}: ${fault}`, false);
  }
  await window.run(() => document.querySelector("#rail button.rights")?.click());

  const source = readFileSync(join(import.meta.dirname, "..", "app", "src", "commands.rs"), "utf8");
  const list = /generate_handler!\[([^]+?)\n\s*\]/.exec(source)[1];
  // What only Windows has is marked.
  const all = list.replace(/#\[cfg\(windows\)\]\s+(\w+)/g, process.platform === "win32" ? "$1" : "").match(/\w+/g);
  // Not every desktop tells which windows are open.
  const known = await window.run(() => [...window.harmless, ...window.asked, ...(window.offers.openWindows ? [] : ["change_window", "close_program"])]);
  const missing = all.filter((command) => !known.includes(command) && !elsewhere.includes(command));
  check(`no button asked for ${missing.join(", ")}`, missing.length === 0);
  check(`only ${pressed} kinds of buttons were found`, pressed >= 110);
  return pressed;
}
