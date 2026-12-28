// Takes the pictures for the README. What they show is made up, so nobody's programs or devices end up on the internet.
//
//   node tools/pictures.mjs target/debug/everyswitch.exe

import { join, resolve } from "node:path";
import { openWindow, wait } from "./window.mjs";

function madeUp(core) {
  const fader = (id, name, level, path = null) => ({ id, name, path, level: level / 100, muted: false });
  const device = (name, isDefault) => ({ id: name, name, isDefault });
  const faders = [
    fader("master", "Master volume", 62),
    fader("microphone", "Microphone", 80),

    fader("chrome", "Google Chrome", 45, "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe"),
    fader("steam", "Steam", 88, "C:\\Program Files (x86)\\Steam\\steam.exe"),
    fader("windows", "Windows sounds", 30),
  ];
  const wave = (second, ...parts) => parts.reduce((sum, [height, length, shift]) => sum + height * Math.sin((second + shift) / length), 0);
  const metrics = (second) => ({
    cpu: 24 + wave(second, [9, 6, 0], [5, 2.3, 4]),
    memoryUsed: (11.8 + wave(second, [0.3, 14, 0])) * 2 ** 30,
    memoryTotal: 31.9 * 2 ** 30,
    gpu: { name: "", load: Math.round(47 + wave(second, [14, 9, 2], [6, 3, 0])), temperature: 58, memoryUsed: 3.4 * 2 ** 30, memoryTotal: 8 * 2 ** 30, watts: 96 },
    download: Math.max(0, 2.4 + wave(second, [1.6, 7, 0], [0.7, 2.9, 1])) * 2 ** 20,
    upload: Math.max(0, 0.5 + wave(second, [0.3, 5, 2])) * 2 ** 20,
  });
  return {
    async watch_sound({ channel }) {
      await new Promise((done) => setTimeout(done, 50));
      channel.onmessage({ state: { faders, outputs: [device("Speakers", true), device("Headphones", false)], inputs: [device("Microphone", true)] } });
      channel.onmessage({ peaks: [0.42, 0.02, 0.36, 0.12, 0] });
    },
    watch_metrics({ channel }) {
      const playing = { title: "Clair de Lune", artist: "Claude Debussy", playing: true };
      let second = 0;
      const next = () => channel.onmessage({ metrics: metrics(second++), playing, schedule: null });
      for (let i = 0; i < 60; i++) next();
      setInterval(next, 1000);
    },
    monitor_controls: () => [{ device: "1", brightness: 70, contrast: 50 }],
    read_scenes: () => ["Gaming", "Night"].map((name) => ({ name, text: "" })),
    async read_tweaks() {
      const on = ["darkApps", "darkSystem", "transparency", "animations", "taskbarAlignment", "clockSeconds", "endTask"];
      return (await core.invoke("read_tweaks")).map((row) => ({ ...row, value: on.includes(row.id) ? 1 : 0 }));
    },
  };
}

const window = await openWindow({ exe: resolve(process.argv[2] ?? "target/debug/everyswitch.exe"), port: 9395, settings: { language: "en", theme: "dark", page: "desk" } });
const picture = (name) => window.picture(join(import.meta.dirname, "..", "images", `${name}.webp`), "webp");
try {
  await window.size(1160, 760, 1.5);
  await window.pretend(madeUp);
  await window.until("the made up song", () => document.querySelector(".music .title")?.textContent === "Clair de Lune");
  await wait(2500);
  await picture("desk");

  await window.press("k", { code: "KeyK", keyCode: 75, modifiers: 2 });
  await wait(1500);
  await window.type("shut down in 45 min");
  await window.until("the suggestion", () => document.querySelector("#found [role=option]"));
  await picture("command-box");
  await window.press("Escape", { keyCode: 27 });

  await window.go("windows");
  await wait(1500);
  await picture("windows-settings");
  if (window.problems.length) console.log(window.problems.join("\n"));
} finally {
  await window.close();
}
