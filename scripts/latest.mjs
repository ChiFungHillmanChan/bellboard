// Prints latest.json: what an installed Bellboard reads to see whether there is a newer version.
//   node scripts/latest.mjs <version> <folder with notes.md, files/ and the two .sig files>
// It stops when a file does not have the signature that the installed app will ask for.
import { createHash, createPublicKey, verify } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const [version, folder, conf = "app/tauri.conf.json"] = process.argv.slice(2);
const read = (file) => readFileSync(join(folder, file), "utf8").trim();
const base64 = (text) => Buffer.from(text, "base64");
/** Minisign's own form, in one more layer of base64: lines of text with the bytes in between. */
const lines = (text) => base64(text).toString("utf8").split("\n");

const key = base64(lines(JSON.parse(readFileSync(conf, "utf8")).plugins.updater.pubkey)[1] ?? "");
if (key.length !== 42) throw new Error(`there is no key for updates in ${conf}`);
const publicKey = createPublicKey({ key: Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), key.subarray(10)]), format: "der", type: "spki" });

function check(name, signature) {
  const [, first, comment, second] = lines(signature);
  const sealed = base64(first);
  const digest = createHash("blake2b512").update(readFileSync(join(folder, "files", name))).digest();
  const about = Buffer.concat([sealed.subarray(10), Buffer.from(comment.replace("trusted comment: ", ""))]);
  const good = sealed.subarray(0, 2).toString() === "ED" && sealed.subarray(2, 10).equals(key.subarray(2, 10));
  if (!good || !verify(null, digest, publicKey, sealed.subarray(10)) || !verify(null, about, publicKey, base64(second))) {
    throw new Error(`the signature of ${name} is not from the key in ${conf}`);
  }
}

function file(name) {
  const signature = read(`${name}.sig`);
  check(name, signature);
  return { signature, url: `https://github.com/ChiFungHillmanChan/bellboard/releases/download/v${version}/${name}` };
}
const mac = file("Bellboard-macOS.app.tar.gz"); // one app for both kinds of Mac
const platforms = { "darwin-aarch64": mac, "darwin-x86_64": mac, "windows-x86_64": file("Bellboard-Windows-Setup.exe") };
console.log(JSON.stringify({ version, notes: read("notes.md"), pub_date: new Date().toISOString(), platforms }, null, 2));
