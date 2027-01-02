// Measures what the app costs while nothing happens: the CPU time and the memory of its own process
// and of the WebKit processes that draw its page, on the demo home. macOS only.
//   cargo build --release --locked -p bellboard
//   node tests/cost.mjs [--app <binary>] [--case front|hidden|busy|busy-shown|flood|flood-lines] [--seconds 30] [--check] [--hold-busy]
// With `--hold-busy` the app also reads how full the computer is, as when the user wants to be warned of that. The two busy cases open six agents in the window that write 100 lines a second each: with none of
// them on the screen, and with one. The floods measure something else: a plain terminal on the screen in which
// a program writes as fast as it can, 80 MB of long lines or 2 MB of short ones. A terminal gives short lines to the
// app in very small pieces, and each piece costs the page something.
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";

if (process.platform !== "darwin") {
  console.log("not measured on this system");
  process.exit(0);
}

/** The most that `--check` allows, in percent of one core of an Apple-silicon laptop. What agents write
 *  costs the app something, as it has to read it. The page pays only for what is on the screen. For a flood it
 *  is the most memory of the page in MB, and how many seconds it takes the page to have drawn all: after the last
 *  byte, and after Ctrl+C in a program that writes without an end. The memory is 1.5 times the most of three runs on
 *  such a laptop, which was 460 MB with long lines and 361 MB with short ones. The page had drawn all 0.02 s after
 *  the last byte at the most, and 0.05 s after Ctrl+C; less than a second would say more about the computer. These
 *  runs were made behind a locked screen, with a window that was taken for seen and an app that was kept awake. When
 *  the app did not wait for the page yet, long lines took 1290 MB to 5157 MB there, and the terminal did not answer. */
const BUDGETS = { front: { app: 1.5, page: 1.5, GPU: 1 }, hidden: { total: 1 }, busy: { page: 1.5, GPU: 1 }, "busy-shown": {}, flood: { memory: 700, drawn: 1, stopped: 1 }, "flood-lines": { memory: 550, drawn: 1, stopped: 1 } };
const POURING = 6;
/** What the user's shell is in a flood, whose case it gets as its argument. It has a program write all that and asks
 *  where the cursor is: the page answers once it has drawn it. Then a program writes without an end until Ctrl+C,
 *  and it asks again. */
const FLOOD = `import { spawn, spawnSync } from "node:child_process";
import { existsSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
const inherit = { stdio: "inherit" }, file = (name) => join(import.meta.dirname, name);
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const runs = (line) => new Promise((done) => spawn("/bin/sh", ["-c", line], inherit).once("exit", done));
spawnSync("stty", ["-icanon", "-echo"], inherit);
let answered = () => {}, stopped, byApp = false;
// While no page looks, the app answers, and it does not know how far into its row the cursor is.
process.stdin.on("data", (data) => { if (/\\x1b\\[\\d+;7R/.test(data)) answered(); else if (/\\x1b\\[\\d+;1R/.test(data)) byApp = true; });
process.on("SIGINT", () => {});
/** The seconds from then until the answer, or null when there is none in 30 s. */
const asks = async (since) => {
  const answer = new Promise((done) => { answered = () => done((performance.now() - since) / 1000); });
  process.stdout.write("\\r\\ndrawn?\\x1b[6n");
  return Promise.race([answer, wait(30_000).then(() => null)]);
};
/** What it waits for now, in case it waits too long. */
const waitsFor = (what) => writeFileSync(file("waits"), what);
// A terminal has 100 x 30 until the page has it on the screen.
while (!existsSync(file("go"))) { if (String(process.stdout.getWindowSize()) !== "100,30") writeFileSync(file("shown"), ""); await wait(100); }
const long = "yes " + "0123456789".repeat(7);
const [writes, writesOn] = process.argv[2] === "flood-lines" ? ["seq 1 300000", "seq 1 900000000"] : [long + " | head -c 80000000", long];
const said = { size: process.stdout.getWindowSize() }, began = performance.now();
waitsFor("the program to write it all: this computer is too slow for that, or the app does not read the terminal");
await runs(writes);
said.wrote = (performance.now() - began) / 1000;
const took = ", and it took " + said.wrote.toFixed(0) + " s to write it all";
waitsFor("the answer when all was written" + took);
said.drawn = await asks(performance.now());
waitsFor("the program that writes without an end, which Ctrl+C has to end" + took);
// The key as the terminal gets it from the app.
setTimeout(() => {
  stopped = performance.now();
  spawnSync("perl", ["-e", 'my $key = "\\\\x03"; ioctl(STDIN, 0x80017472, $key) or die $!'], inherit);
}, 2000);
await runs("exec " + writesOn);
waitsFor("the answer after Ctrl+C" + took);
said.stopped = await asks(stopped);
said.byApp = byApp;
writeFileSync(file("said.new"), JSON.stringify(said));
renameSync(file("said.new"), file("said.json"));
await wait(900_000);
`;
const { values: options } = parseArgs({
  options: {
    app: { type: "string", default: join(import.meta.dirname, "..", "target", "release", "bellboard") },
    case: { type: "string", default: "front" },
    seconds: { type: "string", default: "30" },
    check: { type: "boolean", default: false },
    "hold-busy": { type: "boolean", default: false },
  },
});
const budget = BUDGETS[options.case];
const seconds = Number(options.seconds);
assert.ok(budget, `--case is one of: ${Object.keys(BUDGETS).join(", ")}`);
assert.ok(seconds > 0, "--seconds is a number");

const ps = (...args) => spawnSync("ps", args, { encoding: "utf8" }).stdout.trim().split("\n").filter(Boolean);
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const webkit = () => ps("-axo", "pid=,comm=").filter((line) => line.includes("/com.apple.WebKit.")).map((line) => ({ pid: parseInt(line), name: line.split("/com.apple.WebKit.").pop() }));
/** The CPU seconds, from "M:SS.cc" or "H:MM:SS.cc", and the memory in MB of one process that runs. */
const read = ({ pid, name }) => {
  const [time, rss] = ps("-o", "time=,rss=", "-p", String(pid))[0]?.trim().split(/\s+/) ?? [];
  // Whose a process of WebKit is cannot be seen: those that begin with the app count as the app's.
  assert.ok(time, `the process "${name}" (${pid}) ended while it was measured${name === "app" ? "" : ". It is one of WebKit that began just after the app, but another program can have started it"}`);
  return { cpu: time.split(":").reduce((sum, part) => sum * 60 + Number(part), 0), rss: Math.round(rss / 1024) };
};

/** Behind a locked screen macOS draws no window, and then one "in front" costs next to nothing. */
const unseen = options.case !== "hidden" && /"CGSSessionScreenIsLocked"\s*=\s*Yes/.test(spawnSync("ioreg", ["-n", "Root", "-d1"], { encoding: "utf8" }).stdout);

const demo = execFileSync(process.execPath, [join(import.meta.dirname, "demo-home.mjs")], { encoding: "utf8" }).trim();
const data = realpathSync(mkdtempSync(join(tmpdir(), "bellboard-cost-")));
let app;
// However this ends, nothing of it stays: not the app, not the stand-in agents, not the folders.
process.on("exit", () => {
  app?.kill("SIGKILL");
  for (const file of readdirSync(join(demo, "sessions"))) spawnSync("kill", [file.replace(".json", "")]);
  spawnSync("pkill", ["-f", join(demo, "bin", "grok")]);
  for (const folder of [demo, data]) rmSync(folder, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
});
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(signal, () => process.exit(1));

// No notifications and no network. The home is a stand-in too: the user's own agents would not be quiet.
writeFileSync(join(data, "settings.json"), JSON.stringify({ notify: "off", updates: false, usage: false, onClose: "quit", holdBusy: options["hold-busy"] }));
const env = { ...process.env, HOME: demo, CLAUDE_CONFIG_DIR: demo, CODEX_HOME: join(demo, "codex-none"), BELLBOARD_CLAUDE: join(demo, "fake-claude"), BELLBOARD_DATA_DIR: data };
if (options.case === "hidden") env.BELLBOARD_HIDDEN = "1";
const busy = options.case.startsWith("busy");
if (busy) {
  const what = { new: { tool: "claude", folder: join(demo, "work", "shop") } };
  const list = Array.from({ length: POURING }, (_, i) => ({ what, show: i === 0 && options.case === "busy-shown" }));
  Object.assign(env, { DEMO_POUR: "100", BELLBOARD_OPEN: join(data, "open.json") });
  writeFileSync(env.BELLBOARD_OPEN, JSON.stringify(list));
}
const floods = options.case.startsWith("flood");
if (floods) {
  Object.assign(env, { SHELL: join(data, "zsh"), BELLBOARD_OPEN: join(data, "open.json") });
  writeFileSync(env.BELLBOARD_OPEN, JSON.stringify([{ what: { shell: { folder: join(demo, "work", "shop") } }, show: true }]));
  writeFileSync(join(data, "flood.mjs"), FLOOD);
  // The app also asks the shell for the PATH.
  writeFileSync(env.SHELL, `#!/bin/sh\n[ "$*" = -il ] && exec "${process.execPath}" "${join(data, "flood.mjs")}" ${options.case}\nshift\nexec /bin/sh -c "$@"\n`, { mode: 0o755 });
}
const allPour = () => assert.equal(ps("-axo", "command=").filter((line) => line.includes(join(demo, "pour.mjs"))).length, busy ? POURING : 0, "agents that write");
const before = new Set(webkit().map((p) => p.pid));
app = spawn(options.app, { env, stdio: "ignore" });
await new Promise((done, fail) => app.once("spawn", done).once("error", fail));
// What costs nothing has to have come to rest. A flood only needs its terminal on the screen, and its shell says when it is.
for (const end = Date.now() + 15_000; Date.now() < end && !existsSync(join(data, "shown")); ) await wait(100);
if (floods) await wait(2_000);
assert.ok(app.exitCode === null && app.signalCode === null, "the app did not stay open");
allPour();

const names = { WebContent: "page", Networking: "network" };
const parts = [{ pid: app.pid, name: "app" }, ...webkit().filter((p) => !before.has(p.pid)).map((p) => ({ ...p, name: names[p.name] ?? p.name }))];
for (const name of ["page", "GPU"]) assert.ok(parts.some((p) => p.name === name), `no ${name} process of this app was found`);

/** What each part costs in this time. */
async function costs() {
  const first = parts.map(read);
  const from = performance.now();
  await wait(seconds * 1000);
  const second = parts.map(read);
  const passed = (performance.now() - from) / 1000;
  allPour();
  const used = { total: 0 };
  console.log(`${options.case}, ${seconds} s, percent of one core`);
  const line = (name, cpu, rss) => console.log(`  ${name.padEnd(9)}${cpu.toFixed(2).padStart(6)}${String(rss).padStart(6)} MB`);
  parts.forEach(({ name }, i) => {
    const cpu = ((second[i].cpu - first[i].cpu) * 100) / passed;
    used[name] = (used[name] ?? 0) + cpu;
    used.total += cpu;
    line(name, cpu, second[i].rss);
  });
  line("total", used.total, second.reduce((sum, p) => sum + p.rss, 0));
  return used;
}

/** How a flood ends, and the most memory of each part until then. */
async function flood() {
  // One that has ended has no memory any more. Another program can have started it, and when it was the page of this app,
  // the terminal says so below: then nobody answers it, or the app does.
  const memory = ({ pid }) => Math.round(Number(ps("-o", "rss=", "-p", String(pid))[0] ?? 0) / 1024);
  const most = parts.map(memory), before = [...most];
  writeFileSync(join(data, "go"), "");
  const waits = () => (existsSync(join(data, "waits")) ? `the stand-in for the shell still waits for ${readFileSync(join(data, "waits"), "utf8")}` : "the stand-in for the shell has not begun: the app has opened no terminal with it");
  for (const end = Date.now() + 150_000; !existsSync(join(data, "said.json")); await wait(100)) {
    assert.ok(Date.now() < end, `after 150 s ${waits()}`);
    assert.ok(app.exitCode === null && app.signalCode === null, "the app ended in the flood");
    parts.forEach((part, i) => { most[i] = Math.max(most[i], memory(part)); });
  }
  const { size, wrote, drawn, stopped, byApp } = JSON.parse(readFileSync(join(data, "said.json"), "utf8"));
  const after = (seconds) => (seconds === null ? "no answer in 30 s" : `${seconds.toFixed(2)} s`);
  assert.notDeepEqual(size, [100, 30], "the terminal never was on the screen");
  console.log(`${options.case}, ${options.case === "flood" ? "80 MB of long lines" : "2 MB of short lines"} in a terminal of ${size.join(" x ")}`);
  parts.forEach(({ name }, i) => console.log(`  ${name.padEnd(9)}${String(before[i]).padStart(6)} MB before, ${most[i]} MB at the most`));
  console.log(`  written in ${wrote.toFixed(2)} s, and all of it drawn after that: ${after(drawn)}`);
  console.log(`  all drawn after Ctrl+C: ${after(stopped)}`);
  // It cannot be told from here which of the two it was.
  assert.ok(!byApp, "the app has answered, as no page showed the terminal. Either nobody saw the window for a while: then measure again. Or the page was given up, as it was too slow and said nothing for 3 s: then this has failed");
  // Whatever the limits are: a terminal that does not answer is dead, or as good as that.
  assert.ok(drawn !== null && stopped !== null, `no answer ${drawn === null ? "when all was written" : "after Ctrl+C"}`);
  return { memory: most[parts.findIndex(({ name }) => name === "page")], drawn, stopped };
}

const used = floods ? await flood() : await costs();
const over = Object.keys(budget).filter((name) => used[name] > budget[name]);
for (const name of over) console.log(`over the budget: ${name} ${used[name].toFixed(2)}, and ${budget[name]} is the most`);
if (unseen) console.log("the screen is locked, so the page and the GPU had nothing to draw: this proves nothing about a window in front");
process.exit(options.check && (over.length || unseen) ? 1 : 0);
