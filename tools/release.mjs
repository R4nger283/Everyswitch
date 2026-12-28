// Builds what goes on the release page: dist/Everyswitch-setup.exe on Windows, dist/Everyswitch-amd64.deb on Linux.
//
//   node tools/release.mjs

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

import { pack } from "./deb.mjs";

const ROOT = join(import.meta.dirname, "..");
const windows = process.platform === "win32";
const target = process.env.CARGO_TARGET_DIR ?? join(ROOT, "target");
const cargoHome = process.env.CARGO_HOME ?? join(homedir(), ".cargo");
const { version } = JSON.parse(execFileSync("cargo", ["metadata", "--no-deps", "--format-version", "1"], { cwd: ROOT, encoding: "utf8" })).packages[0];

execFileSync("node", [join(import.meta.dirname, "licenses.mjs"), "--check"], { stdio: "inherit" });

// Messages of a crash name the file they come from, and those names would tell everybody the user name of this
// computer. They get a short name instead. The last one that fits counts.
const names = [[homedir(), "home"], [cargoHome, "cargo"], [target, "target"], [ROOT, "everyswitch"]];
const RUSTFLAGS = names.map(([folder, name]) => `--remap-path-prefix=${folder}=${name}`).join("\x1f");
// Without the feature the program would look for a server of the developer. Tauri's own command sets it by itself.
const build = windows ? ["tauri", "build", "--ci"] : ["build", "--release", "-p", "everyswitch", "--features", "tauri/custom-protocol"];
execFileSync("cargo", build, { cwd: ROOT, stdio: "inherit", env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: RUSTFLAGS } });

const program = join(target, "release", windows ? "everyswitch.exe" : "everyswitch");
const contents = readFileSync(program);
const user = homedir().split(/[\\/]/).at(-1);
for (const encoding of ["latin1", "utf16le"]) {
  for (const path of [`Users\\${user}`, `Users/${user}`, `home/${user}`]) {
    if (contents.includes(Buffer.from(path, encoding))) throw new Error("the program contains the name of the user");
  }
}

mkdirSync(join(ROOT, "dist"), { recursive: true });
const file = join(ROOT, "dist", windows ? "Everyswitch-setup.exe" : "Everyswitch-amd64.deb");
if (windows) copyFileSync(join(target, "release", "bundle", "nsis", `Everyswitch_${version}_x64-setup.exe`), file);
else pack({ program, version, file });
console.log(`${file}: version ${version}, ${(statSync(file).size / 2 ** 20).toFixed(1)} MB`);
