// Takes the signs of the window from Fluent UI System Icons (MIT, Microsoft Corporation) into ui/js/signs.js.
// They are drawn the same on every system, while the icon font of Windows only exists there.
//
//   node tools/signs.mjs <the folder "icons" of the npm package @fluentui/svg-icons>

import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const NAMES = {
  accept: "checkmark",
  add: "add",
  apps: "apps",
  back: "chevron_left",
  bolt: "flash",
  brightness: "brightness_high",
  broom: "broom",
  cancel: "dismiss",
  delete: "delete",
  devices: "usb_plug",
  disk: "hard_drive",
  down: "chevron_down",
  faders: "options",
  file: "document",
  folder: "folder",
  gauge: "gauge",
  gears: "settings_cog_multiple",
  globe: "globe",
  history: "history",
  lock: "lock_closed",
  microphone: "mic",
  microphoneOff: "mic_off",
  minimize: "subtract",
  monitor: "desktop",
  moon: "weather_moon",
  mute: "speaker_mute",
  next: "next",
  out: "open",
  paint: "paint_brush",
  pause: "pause",
  pin: "pin",
  play: "play",
  power: "power",
  previous: "previous",
  prompt: "window_console",
  pulse: "pulse",
  restart: "arrow_clockwise",
  right: "chevron_right",
  search: "search",
  settings: "settings",
  shield: "shield",
  signOut: "sign_out",
  speaker: "speaker_box",
  stop: "stop",
  undo: "arrow_undo",
  unpin: "pin_off",
  volume: "speaker_2",
  warning: "warning",
};

const folder = process.argv[2];
const lines = Object.entries(NAMES).map(([name, file]) => {
  const svg = readFileSync(join(folder, `${file}_20_regular.svg`), "utf8");
  const paths = [...svg.matchAll(/ d="([^"]+)"/g)].map(([, path]) => path);
  if (!svg.includes('viewBox="0 0 20 20"') || !paths.length) throw new Error(`${file} looks different`);
  return `  ${name}: ${JSON.stringify(paths.join(""))},`;
});
const head = "// The signs of the window: Fluent UI System Icons, (c) Microsoft Corporation, MIT. Written by tools/signs.mjs.";
writeFileSync(join(import.meta.dirname, "..", "ui", "js", "signs.js"), `${head}\n\nexport const SIGNS = {\n${lines.join("\n")}\n};\n`);
console.log(`${lines.length} signs`);
