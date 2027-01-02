// Writes THIRD-PARTY-NOTICES.txt: the licence of every library inside the app, for Mac and Windows.
//   node scripts/notices.mjs           after a change to Cargo.lock
//   node scripts/notices.mjs --check   fails when the file is out of date
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const root = join(import.meta.dirname, "..");
const file = join(root, "THIRD-PARTY-NOTICES.txt");
const targets = ["aarch64-apple-darwin", "x86_64-apple-darwin", "x86_64-pc-windows-msvc"];
const crates = new Map();
for (const target of targets) {
  const text = execFileSync("cargo", ["metadata", "--locked", "--format-version", "1", "--filter-platform", target, ...(process.env.CI ? [] : ["--offline"])], { cwd: root, maxBuffer: 1 << 28 });
  for (const p of JSON.parse(text).packages) if (p.source) crates.set(`${p.name} ${p.version}`, p);
}

const texts = new Map();
const add = (text, who) => {
  const key = text.replace(/\r/g, "").trim();
  texts.set(key, [...(texts.get(key) ?? []), who]);
};
const bare = [];
for (const [who, p] of [...crates].sort(([a], [b]) => (a < b ? -1 : 1))) {
  const folder = dirname(p.manifest_path);
  const found = readdirSync(folder, { withFileTypes: true }).filter((f) => f.isFile() && /^(licen[cs]e|copying|copyright|notice|unlicense)/i.test(f.name) && !/\.rs$/.test(f.name));
  if (found.length) for (const { name } of found) add(readFileSync(join(folder, name), "utf8"), who);
  else bare.push(`${who} (${p.license ?? "see its page"})${p.authors.length ? `, by ${p.authors.map((a) => a.replace(/\s*<.*?>/, "")).join(", ")}` : ""}: ${p.repository ?? `https://crates.io/crates/${p.name}`}`);
}
for (const [name, who] of [["LICENSE", "xterm.js"], ["LICENSE.addon-webgl", "@xterm/addon-webgl"]]) add(readFileSync(join(root, "web", "vendor", "xterm", name), "utf8"), who);

const line = "=".repeat(80);
const out = [
  "Bellboard contains the libraries below. Each is used under its own licence.",
  "Libraries under the Mozilla Public License 2.0 are used unchanged; their source is at the address given.",
  "",
  ...[...crates].sort(([a], [b]) => (a < b ? -1 : 1)).map(([who, p]) => `- ${who}: ${p.license ?? "see its page"}${/MPL/.test(p.license ?? "") ? `, https://crates.io/crates/${p.name}/${p.version}` : ""}`),
  "- xterm.js: MIT",
  "- @xterm/addon-webgl: MIT",
  "",
  line,
  "These libraries name a licence but come without its text:",
  "",
  ...bare.map((b) => `- ${b}`),
  ...[...texts].flatMap(([text, who]) => ["", line, who.join(", "), line, "", text]),
  "",
].join("\n");

if (process.argv.includes("--check")) {
  if (!existsSync(file) || readFileSync(file, "utf8").replace(/\r/g, "") !== out) {
    console.error("THIRD-PARTY-NOTICES.txt is out of date: run node scripts/notices.mjs");
    process.exit(1);
  }
} else writeFileSync(file, out);
console.log(`${crates.size + 2} libraries, ${texts.size} licence texts, ${bare.length} without a text`);
