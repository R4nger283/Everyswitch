// Builds what goes on the release page: dist/Everyswitch-setup.exe
//
//   node tools/release.mjs

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const ROOT = join(import.meta.dirname, "..");
const target = process.env.CARGO_TARGET_DIR ?? join(ROOT, "target");
const cargoHome = process.env.CARGO_HOME ?? join(homedir(), ".cargo");
const { version } = JSON.parse(execFileSync("cargo", ["metadata", "--no-deps", "--format-version", "1"], { cwd: ROOT, encoding: "utf8" })).packages[0];

execFileSync("node", [join(import.meta.dirname, "licenses.mjs"), "--check"], { stdio: "inherit" });

// Messages of a crash name the file they come from, and those names would tell everybody the user name of this
// computer. They get a short name instead. The last one that fits counts.
const names = [[homedir(), "home"], [cargoHome, "cargo"], [target, "target"], [ROOT, "everyswitch"]];
const RUSTFLAGS = names.map(([folder, name]) => `--remap-path-prefix=${folder}=${name}`).join("\x1f");
execFileSync("cargo", ["tauri", "build", "--ci"], { cwd: ROOT, stdio: "inherit", env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: RUSTFLAGS } });

const program = readFileSync(join(target, "release", "everyswitch.exe"));
const user = homedir().split(/[\\/]/).at(-1);
for (const encoding of ["latin1", "utf16le"]) {
  for (const path of [`Users\\${user}`, `Users/${user}`]) {
    if (program.includes(Buffer.from(path, encoding))) throw new Error("the program contains the name of the user");
  }
}

mkdirSync(join(ROOT, "dist"), { recursive: true });
const setup = join(ROOT, "dist", "Everyswitch-setup.exe");
copyFileSync(join(target, "release", "bundle", "nsis", `Everyswitch_${version}_x64-setup.exe`), setup);
console.log(`${setup}: version ${version}, ${(statSync(setup).size / 2 ** 20).toFixed(1)} MB`);
