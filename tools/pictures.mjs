// Takes the pictures for the README and the website. What they show is made up, so nobody's programs or devices end up
// on the internet. They look like Windows, wherever they are taken.
//
//   node tools/pictures.mjs target/debug/everyswitch.exe
//   GDK_SCALE=2 xvfb-run -s "-screen 0 2800x2000x24" node tools/pictures.mjs target/debug/everyswitch   (needs cwebp)

import { execFileSync } from "node:child_process";
import { copyFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { openWindow, wait } from "./window.mjs";

function madeUp(core, { icons, onLinux }) {
  const fader = (id, name, level, path = null) => ({ id, name, path, level: level / 100, muted: false });
  const device = (name, isDefault) => ({ id: name, name, isDefault });
  const faders = [
    fader("master", "Master volume", 62),
    fader("microphone", "Microphone", 80),

    fader("chrome", "Google Chrome", 45, icons.chrome),
    fader("steam", "Steam", 88, icons.steam),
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
  const app = (name, description, recommended = true) => ({ id: name, name, description, icon: null, recommended, uninstaller: null });
  const finding = (name, detail, remedy = null) => ({ name, detail, good: !remedy, remedy });
  // Pictures come from another address on Linux.
  const { set } = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, "src");
  if (onLinux) Object.defineProperty(HTMLImageElement.prototype, "src", { set(address) { set.call(this, address.replace("http://icon.localhost", "icon://localhost")); } });
  return {
    start: async () => ({ ...(await core.invoke("start")), system: "windows" }),
    read_bloat: () => [
      app("Microsoft Bing News", "News from Microsoft, with ads"),
      app("Copilot", "Microsoft's chat assistant"),
      app("Tips", "Explains Windows"),
      app("Feedback Hub", "Sends your opinion about Windows to Microsoft"),
      app("Candy Crush Saga", "Comes with many new computers"),
      app("Clipchamp", "Video editor"),
      app("Solitaire & Casual Games", "Card games, with ads", false),
      app("Phone Link", "Shows the messages and pictures of your phone", false),
      app("Quick Assist", "Lets somebody else control this computer; scammers use it too", false),
    ],
    check_computer: () => [
      finding("Refresh rate", "Generic Monitor: 60 Hz now, 144 Hz are possible", { type: "mode", device: "", mode: { width: 2560, height: 1440, hz: 144 }, asksItself: false }),
      finding("Memory speed", "2133 MT/s now, 3200 MT/s are possible. Look for XMP or EXPO in the BIOS settings", { type: "none" }),
      finding("Power plan", "Power saver. It slows the processor down although the computer is plugged in", { type: "plan", id: "", name: "Balanced" }),
      finding("Startup", "Start by themselves: 14 of 19", { type: "page", page: "startup" }),
      finding("Temporary files", "6.2 GB can be cleaned up", { type: "page", page: "disk" }),
      finding("System drive", "An SSD"),
      finding("Room on C:", "212 GB free of 476 GB"),
      finding("Memory", "11.8 GB of 31.9 GB in use"),
      finding("Processor", "Busiest right now: Google Chrome, 4%"),
    ],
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
    read_scenes: () => [["Gaming", ""], ["Night", "23:00 – 07:00"]].map(([name, automatic]) => ({ name, text: "", when: { programs: [], hours: null }, automatic, active: false })),
    has_restore_points: () => true,
  };
}

const linux = process.platform === "linux";
const icons = linux ? { chrome: "google-chrome", steam: "steam" } : { chrome: "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", steam: "C:\\Program Files (x86)\\Steam\\steam.exe" };
const window = await openWindow({ exe: resolve(process.argv[2] ?? "target/debug/everyswitch.exe"), port: 9395, settings: { language: "en", theme: "dark", page: "desk" }, pretend: madeUp, given: { icons, onLinux: linux } });
const folder = join(import.meta.dirname, "..", "images");
async function picture(name) {
  const file = join(folder, `${name}.webp`);
  if (!linux) return window.picture(file, "webp");
  await window.picture(`${file}.png`);
  execFileSync("cwebp", ["-quiet", "-q", "92", "-resize", "1740", "1140", `${file}.png`, "-o", file]);
  rmSync(`${file}.png`);
}
try {
  await window.size(1160, 760, 1.5);
  await window.until("the made up song", () => document.querySelector(".music .title")?.textContent === "Clair de Lune");
  await wait(2500);
  await picture("desk");

  await window.press("k", { ctrl: true });
  await wait(1500);
  await window.type("shut down in 45 min");
  await window.until("the suggestion", () => document.querySelector("#found [role=option]")?.textContent.includes("45 min"));
  await wait(500);
  await picture("command-box");
  await window.press("Escape");

  for (const page of ["debloat", "optimizer"]) {
    await window.go(page);
    await window.until("the page", () => document.querySelectorAll("#page .row").length > 5);
    await wait(500);
    await picture(page);
  }
  for (const name of ["desk", "command-box"]) copyFileSync(join(folder, `${name}.webp`), join(folder, "../docs/img", `${name}.webp`));
  const problems = await window.problems();
  if (problems.length) console.log(problems.join("\n"));
} finally {
  await window.close();
}
