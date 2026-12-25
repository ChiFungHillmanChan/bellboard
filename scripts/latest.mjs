// Prints latest.json: what an installed Bellboard reads to see whether there is a newer version.
//   node scripts/latest.mjs <version> <folder with notes.md and the two .sig files>
import { readFileSync } from "node:fs";
import { join } from "node:path";

const [version, folder] = process.argv.slice(2);
const read = (file) => readFileSync(join(folder, file), "utf8").trim();
const file = (name) => ({ signature: read(`${name}.sig`), url: `https://github.com/ChiFungHillmanChan/bellboard/releases/download/v${version}/${name}` });
const mac = file("Bellboard-macOS.app.tar.gz"); // one app for both kinds of Mac
const platforms = { "darwin-aarch64": mac, "darwin-x86_64": mac, "windows-x86_64": file("Bellboard-Windows-Setup.exe") };
console.log(JSON.stringify({ version, notes: read("notes.md"), pub_date: new Date().toISOString(), platforms }, null, 2));
