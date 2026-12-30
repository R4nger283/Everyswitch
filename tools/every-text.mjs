// For a look at all texts in all languages: the answers that fill the pages with them, also with those that are only
// there on Windows. The texts themselves come from the sources of the program.

import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const core = join(import.meta.dirname, "../core");
const read = (file) => readFileSync(join(core, file), "utf8");
const textsIn = (source) => [...source.matchAll(/t!\(\s*"((?:[^"\\]|\\.)*)"/g)].map(([, text]) => JSON.parse(`"${text}"`));

/** The languages by their codes. Each has all texts by their English ones. */
export const languages = () => Object.fromEntries(readdirSync(join(core, "languages")).map((file) => [file.replace(".json", ""), JSON.parse(read(`languages/${file}`))]));

/** What Windows has texts for: switches, apps, findings, kinds of files to clean up and pages of its settings. */
export function textsOfWindows() {
  const switchesIn = (source, bloat) => {
    const read = (source) => {
      const [name] = textsIn(source);
      const [detail = ""] = textsIn(source.split(".about(")[1] ?? "");
      return { name, detail, options: textsIn(source.split(".options([")[1]?.split("])")[0] ?? ""), bloat };
    };
    return source.split(/\bnew\(/).slice(1).map(read).filter(({ name }) => name);
  };
  const [ordinary, bloat] = read("src/tweaks/windows.rs").split("fn bloat()");
  const findings = read("src/optimizer.rs") + read("src/optimizer/windows.rs");
  const names = [...findings.matchAll(/(?:finding\(\s*|name: )(t!\("[^"]*")/g)].flatMap(([, text]) => textsIn(text));
  const kinds = read("src/disk/windows.rs").split(/\bkind\(\s*(?="|BIN)/).slice(1);
  return {
    switches: [...switchesIn(ordinary, false), ...switchesIn(bloat, true)],
    apps: textsIn(read("src/debloat.rs")),
    findings: { names, details: textsIn(findings).filter((text) => !names.includes(text)) },
    cleanups: kinds.map((source) => textsIn(source).slice(0, 2)),
    pages: textsIn(read("src/system_pages/windows.rs")),
  };
}

/** Runs before the scripts of the page. Lists are short, so that every page is there at once. */
export function everyText(core, { switches, apps, findings, cleanups, pages }) {
  // What goes to the program. It gets nothing that could change the computer, whatever is pressed.
  const HARMLESS = ["start", "change_settings", "ready", "read_input", "read_network", "refresh_suggestions", "stop_sound", "stop_metrics"];
  const LONG = "A name that is longer than its place in a small window";
  const GB = 2 ** 30;
  let texts = {};
  const t = (text) => (texts[text] ?? text).replace(/\{(\d)\}/g, (place, i) => ["12", "34", "56"][i]);
  const about = (needsAdmin) => ({ keywords: "", needsExplorerRestart: false, needsRestart: false, needsAdmin, value: 1 });
  const mode = (hz, width = 2560, height = 1440) => ({ width, height, hz });
  const fader = (id, name, level) => ({ id, name, path: null, level, muted: level === 1 });
  const device = (name) => ({ id: name, name, isDefault: true });
  const adapter = (id, more) => ({ id, device: id, name: id, model: LONG, enabled: true, connected: false, wireless: false, ip: "", gateway: "", dns: [], manualDns: false, mac: "", speed: 0, ...more });
  const service = (name, state, startType) => ({ id: name, name, description: LONG, state, startType, system: false, pid: 4, program: null });
  const program = (name, kind, suspended) => {
    const processes = [12341, 12342].map((pid) => ({ pid, started: 1, parent: 1, suspended, memory: GB, name, cpu: 3, path: null, session: 1, disk: 0, critical: false }));
    return { id: name, name, kind, suspended, critical: false, cpu: 100, memory: 12.7 * GB, disk: 888 * 2 ** 20, path: `C:\\Program Files\\${name}\\${name}.exe`, processes };
  };
  const item = (name, size, shared) => ({ name, path: name, folder: shared > 0, size: size * GB, files: 213456, shared: shared * GB, protected: null });
  let pings = 0;
  const made = {
    async start() {
      const start = await core.invoke("start");
      texts = start.texts;
      return { ...start, system: "windows", offers: { hotkey: true, tray: true, openWindows: true, hibernation: true } };
    },
    read_tweaks: () => switches.map(({ name, detail, options, bloat }, i) => ({ ...about(i % 3 === 0), id: String(i), group: t("Usage data"), name: t(name), description: t(detail), options: options.map(t), bloat })),
    // As much as it gets, so that the numbers are long.
    watch_metrics: ({ channel }) => {
      const metrics = { cpu: 100, memoryUsed: 127.9 * GB, memoryTotal: 128 * GB, gpu: { load: 100, temperature: 88, memoryUsed: 23.8 * GB, memoryTotal: 24 * GB, watts: 575 }, download: 88.8 * 2 ** 20, upload: 12.4 * 2 ** 20 };
      const next = () => channel.onmessage({ metrics, playing: null, schedule: { action: "restart", time: Date.now() + 7e6 } });
      next();
      clearInterval(window.everySecond);
      window.everySecond = setInterval(next, 1000);
    },
    watch_sound: ({ channel }) => {
      const faders = [fader("master", t("Master volume"), 0.62), fader("microphone", t("Microphone"), 0.8), fader("program", LONG, 0.45), fader("windows", t("Windows sounds"), 1)];
      setTimeout(() => channel.onmessage({ state: { faders, outputs: [device(LONG)], inputs: [device(LONG)] } }));
    },
    monitors: () => [
      { device: "1", name: LONG, main: true, current: mode(60), modes: [mode(144), mode(60), mode(60, 1920, 1080)], asksItself: false },
      { device: "2", name: "2", main: false, current: mode(60), modes: [mode(60)], asksItself: false },
    ],
    monitor_controls: () => [{ device: "1", brightness: 70, contrast: 50 }],
    power_state: () => ({ displayMinutes: 5, sleepMinutes: 0, lastBoot: Date.now() - 1e8, awake: false, schedule: null, plans: ["1", "2"].map((id) => ({ id, name: t("Power plan"), active: id === "1" })) }),
    read_scenes: () => [
      { name: LONG, text: "", when: { programs: [{ name: LONG, file: "x" }, { name: "2", file: "2" }], hours: { from: 1380, until: 420 } }, automatic: `${LONG}, 23:00 – 07:00`, active: true },
      { name: "1", text: "", when: { programs: [], hours: null }, automatic: "", active: false },
    ],
    read_shortcuts: () => [true, false].map((works, i) => ({ keys: `Ctrl+Alt+Shift+F${i + 11}`, title: LONG, works })),
    newer_version: () => ({ version: "12.34.56", canInstall: true }),
    has_restore_points: () => true,
    read_history: () => [{ id: "2", undone: true, canUndo: false }, { id: "1", undone: false, canUndo: true }].map((line) => ({ time: Date.now(), title: LONG, ...line })),
    programs: () => [program("One", "window", false), program("Two", "background", true), program(LONG, "system", false)],
    program_state: () => ({ priority: "belowNormal", blocked: false }),
    read_windows: () => [true, false].map((minimized, i) => ({ handle: i, title: LONG, pid: 1, minimized, topmost: !minimized, path: null })),
    read_apps: () => [{ id: "1", name: LONG, icon: null }],
    read_installed: () => [{ id: "1", name: LONG, publisher: LONG, version: "14.44.35211.0", size: 12.7 * GB, installed: "2026-11-02", icon: null, folder: "x", origin: null, ownUninstaller: true }],
    goes_with: () => ["1"],
    can_update: () => true,
    find_updates: () => [{ id: "1", name: LONG, icon: null, current: "145.0.1", available: "146.0" }],
    read_startup: () => ["userRegistry", "machineRegistry", "commonFolder", "scheduledTask"].map((source, i) => ({ source, id: source, name: LONG, command: "x", program: null, enabled: i % 2 === 0, needsAdmin: i % 2 === 1 })),
    read_services: () => [service(LONG, "running", "automaticDelayed"), service("2", "stopped", "disabled"), service("3", "stopping", "automatic"), service("4", "paused", "manual")],
    drives: () => [{ id: "C:", root: "C:\\", name: "Windows", total: 476 * GB, free: 212 * GB }, { id: "D:", root: "D:\\", name: LONG, total: 931 * GB, free: 12 * GB }],
    cleanup_kinds: () => cleanups.map(([name, description], i) => ({ id: String(i), name: t(name), description: t(description), needsAdmin: i % 2 === 0, recommended: true })),
    measure: () => ({ bytes: 88.8 * GB, files: 7 }),
    analyze: () => ({ folder: item("C:", 264, 1), above: [], items: [item("Windows", 40, 12), item(`${LONG}.mkv`, 30, 0)] }),
    async read_network() {
      const { dnsOptions } = await core.invoke("read_network");
      const online = { connected: true, ip: "192.168.178.123", gateway: "192.168.178.1", dns: ["192.168.178.200", "192.168.178.201"], manualDns: true, mac: "D8-43-AE-12-34-56", speed: 2.5e9 };
      return { dnsOptions, dnsRedirected: true, adapters: [adapter("Ethernet", online), adapter("Wi-Fi", { wireless: true }), adapter("Bluetooth", { enabled: false })] };
    },
    ping: () => (pings++ % 2 ? null : 128),
    connections: () => [{ name: LONG, path: "x", listening: [], remote: Array.from({ length: 1234 }, () => "142.250.187.110:443") }, { name: "2", path: null, listening: [135, 139, 445, 49664, 49665, 49666, 49667, 49668], remote: [] }],
    read_devices: () => [true, false].map((canDisable, i) => ({ id: String(i), name: LONG, group: t("Network"), enabled: true, problem: null, canDisable, needsAdmin: true })),
    read_system_pages: () => pages.map((name, i) => ({ target: String(i), name: t(name), keywords: "", display: i > 3 && i < 8 })),
    read_bloat: () => apps.map((text, i) => ({ id: String(i), name: "Microsoft", description: t(text), icon: null, recommended: true, uninstaller: i ? null : "x" })),
    check_computer: () => findings.details.map((text, i) => ({ name: t(findings.names[i % findings.names.length]), detail: t(text), good: i % 2 === 1, remedy: i % 2 ? null : i % 4 ? { type: "plan", id: "x", name: t("Power plan") } : { type: "page", page: "optimizer" } })),
  };
  const other = (command) => (HARMLESS.includes(command) ? (values) => core.invoke(command, values) : () => console.error(`there is no made up answer for ${command}`));
  return new Proxy(made, { get: (made, command) => made[command] ?? other(command) });
}
