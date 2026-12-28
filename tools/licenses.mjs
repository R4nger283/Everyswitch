// Collects the licenses of everything that is inside the program, on Windows or on Linux, into ui/licenses.txt, which
// the settings page shows.
//
//   node tools/licenses.mjs           writes the file
//   node tools/licenses.mjs --check   only tells whether it is up to date

import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const ROOT = join(import.meta.dirname, "..");
const FILE = join(ROOT, "ui", "licenses.txt");
const TARGETS = ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"];

const cargo = (...args) => execFileSync("cargo", [...args, "--offline"], { cwd: ROOT, encoding: "utf8", maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "inherit"] });
const tidy = (text) => text.replace(/^\uFEFF/, "").replace(/[ \t]*\r?\n/g, "\n").trim();

/** Where a crate offers several licenses, the first of these is taken. */
const SIGNS = [
  ["MIT", /Permission is hereby granted, free of charge/],
  ["Apache-2.0", /Apache License\s+Version 2\.0/],
  ["BSD-3-Clause", /Redistribution and use in source/],
  ["ISC", /Permission to use, copy, modify, and\/or distribute/],
  ["Zlib", /provided 'as-is', without any express or implied/],
  ["Unicode-3.0", /UNICODE LICENSE V3/i],
  ["MPL-2.0", /Mozilla Public License,? Version 2\.0/i],
];
/** These texts name no owner, so that of one crate is that of all. */
const SAME_FOR_ALL = ["Apache-2.0", "Unicode-3.0", "MPL-2.0"];
const KNOWN = [...SIGNS.map(([id]) => id), "BSD-2-Clause", "BSD-3-Clause", "0BSD", "Unlicense", "CC0-1.0", "MIT-0", "LGPL-2.1-or-later", "Apache-2.0 WITH LLVM-exception"];

/** `(MIT OR Apache-2.0) AND Unicode-3.0` becomes [["MIT", "Apache-2.0"], ["Unicode-3.0"]]: one of each is needed. */
function needed(expression) {
  const parts = expression.replaceAll("/", " OR ").split(" AND ").map((part) => part.replace(/[()]/g, "").split(" OR ").map((id) => id.trim()));
  const unknown = parts.flat().filter((id) => !KNOWN.includes(id));
  if (unknown.length) throw new Error(`a license nobody has looked at yet: ${unknown.join(", ")}`);
  return parts;
}

function crates() {
  // What runs only while building is not in the program.
  const tree = (target) => cargo("tree", "-p", "everyswitch", "--target", target, "--prefix", "none", "--format", "{p}", "--edges", "normal,no-proc-macro");
  const shipped = new Set([...TARGETS.map(tree).join("\n").matchAll(/^(\S+) v(\S+)/gm)].map(([, name, version]) => `${name} ${version}`));
  const { packages } = JSON.parse(cargo("metadata", "--format-version", "1", ...TARGETS.flatMap((target) => ["--filter-platform", target])));
  return packages
    .filter(({ name, version, source }) => source && shipped.has(`${name} ${version}`))
    .map(({ name, version, license, authors, repository, manifest_path }) => {
      const folder = dirname(manifest_path);
      const files = readdirSync(folder, { withFileTypes: true }).filter((entry) => entry.isFile() && /^(licen[cs]e|copying|unlicense)/i.test(entry.name));
      const texts = files.map((file) => tidy(readFileSync(join(folder, file.name), "utf8")));
      return { title: `${name} ${version}`, license, authors, repository, texts };
    });
}

const mit = (owner) => tidy(readFileSync(join(ROOT, "LICENSE"), "utf8")).replace(/^Copyright .*$/m, `Copyright (c) ${owner}`);

/** The texts that have to go with a crate. */
function textsOf(crate, all) {
  const textIn = (one, id) => one.texts.find((text) => SIGNS.find(([sign]) => sign === id)?.[1].test(text));
  return needed(crate.license).map((choices) => {
    for (const [id] of SIGNS) if (choices.includes(id) && textIn(crate, id)) return textIn(crate, id);
    if (choices.includes("MIT")) return mit(crate.authors.join(", ") || `the authors of ${crate.title}`);
    if (crate.texts.length) return crate.texts[0];
    // From another crate: of the same project, or any where the text names nobody.
    for (const id of choices) {
      const lender = all.find((other) => textIn(other, id) && (SAME_FOR_ALL.includes(id) || (crate.repository && other.repository === crate.repository)));
      if (lender) return textIn(lender, id);
    }
    throw new Error(`no license text: ${crate.title} (${crate.license})`);
  });
}

const all = crates();
const byText = new Map();
const remember = (text, title) => byText.set(text, [...(byText.get(text) ?? []), title]);
for (const crate of all) for (const text of new Set(textsOf(crate, all))) remember(text, crate.title);
remember(mit("The Rust Project Developers (see https://thanks.rust-lang.org)"), "Rust standard library");
remember(mit("2020 Microsoft Corporation"), "Fluent UI System Icons");
// The crate webview2-com-sys brings this library along without a word about its license. The text is from
// https://www.nuget.org/packages/Microsoft.Web.WebView2 and has to be compared again when the crate is updated.
if (!all.some(({ title }) => title === "webview2-com-sys 0.39.1")) throw new Error("webview2-com-sys is new: look at the license of its loader again");
remember(tidy(readFileSync(join(import.meta.dirname, "licenses", "webview2-loader.txt"), "utf8")), "Microsoft Edge WebView2 loader");

const blocks = [...byText].map(([text, titles]) => `${titles.sort().join(", ")}\n\n${text}`).sort();
const contents = `Everyswitch is made with the work of many others. These are their licenses.\n\n${"=".repeat(80)}\n\n${blocks.join(`\n\n${"=".repeat(80)}\n\n`)}\n`;
const old = (() => {
  try {
    return readFileSync(FILE, "utf8");
  } catch {
    return "";
  }
})();
if (process.argv.includes("--check")) {
  if (old !== contents) {
    console.log("ui/licenses.txt is old. Write it again: node tools/licenses.mjs");
    process.exit(1);
  }
} else {
  writeFileSync(FILE, contents);
}
console.log(`${all.length} crates, ${byText.size} texts, ${Math.round(contents.length / 1024)} KB`);
