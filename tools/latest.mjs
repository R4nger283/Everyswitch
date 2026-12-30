// Writes dist/latest.json, from which the program learns that there is a newer version. It goes on the release page
// together with the two files that release.mjs builds, one on each system.
//
//   node tools/latest.mjs

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const ROOT = join(import.meta.dirname, "..");
const { version } = JSON.parse(execFileSync("cargo", ["metadata", "--no-deps", "--format-version", "1"], { cwd: ROOT, encoding: "utf8" })).packages[0];
const fingerprint = (name) => createHash("sha256").update(readFileSync(join(ROOT, "dist", name))).digest("hex");

const latest = { version, windows: fingerprint("Everyswitch-setup.exe"), linux: fingerprint("Everyswitch-amd64.deb") };
writeFileSync(join(ROOT, "dist", "latest.json"), `${JSON.stringify(latest, null, 2)}\n`);
console.log(latest);
