// Measures what the app costs while nothing happens: the CPU time and the memory of its own process
// and of the WebKit processes that draw its page, on the demo home. macOS only.
//   cargo build --release --locked -p bellboard
//   node tests/cost.mjs [--app <binary>] [--case front|hidden|busy|busy-shown] [--seconds 30] [--check]
// The two busy cases open six agents in the window that write 100 lines a second each: with none of
// them on the screen, and with one.
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";

if (process.platform !== "darwin") {
  console.log("not measured on this system");
  process.exit(0);
}

/** The most that `--check` allows, in percent of one core of an Apple-silicon laptop. What agents write
 *  costs the app something, as it has to read it. The page pays only for what is on the screen. */
const BUDGETS = { front: { app: 1.5, page: 1.5, GPU: 1 }, hidden: { total: 1 }, busy: { page: 1.5, GPU: 1 }, "busy-shown": {} };
const POURING = 6;
const { values: options } = parseArgs({
  options: {
    app: { type: "string", default: join(import.meta.dirname, "..", "target", "release", "bellboard") },
    case: { type: "string", default: "front" },
    seconds: { type: "string", default: "30" },
    check: { type: "boolean", default: false },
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
const read = ({ pid }) => {
  const [time, rss] = ps("-o", "time=,rss=", "-p", String(pid))[0]?.trim().split(/\s+/) ?? [];
  assert.ok(time, `process ${pid} ended while it was measured`);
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
writeFileSync(join(data, "settings.json"), '{"notify":"off","updates":false,"usage":false,"onClose":"quit"}');
const env = { ...process.env, HOME: demo, CLAUDE_CONFIG_DIR: demo, CODEX_HOME: join(demo, "codex-none"), BELLBOARD_CLAUDE: join(demo, "fake-claude"), BELLBOARD_DATA_DIR: data };
if (options.case === "hidden") env.BELLBOARD_HIDDEN = "1";
const busy = options.case.startsWith("busy");
if (busy) {
  const what = { new: { tool: "claude", folder: join(demo, "work", "shop") } };
  const list = Array.from({ length: POURING }, (_, i) => ({ what, show: i === 0 && options.case === "busy-shown" }));
  Object.assign(env, { DEMO_POUR: "100", BELLBOARD_OPEN: join(data, "open.json") });
  writeFileSync(env.BELLBOARD_OPEN, JSON.stringify(list));
}
const allPour = () => assert.equal(ps("-axo", "command=").filter((line) => line.includes(join(demo, "pour.mjs"))).length, busy ? POURING : 0, "agents that write");
const before = new Set(webkit().map((p) => p.pid));
app = spawn(options.app, { env, stdio: "ignore" });
await new Promise((done, fail) => app.once("spawn", done).once("error", fail));
await wait(15_000);
assert.ok(app.exitCode === null && app.signalCode === null, "the app did not stay open");
allPour();

const names = { WebContent: "page", Networking: "network" };
const parts = [{ pid: app.pid, name: "app" }, ...webkit().filter((p) => !before.has(p.pid)).map((p) => ({ ...p, name: names[p.name] ?? p.name }))];
for (const name of ["page", "GPU"]) assert.ok(parts.some((p) => p.name === name), `no ${name} process of this app was found`);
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

const over = Object.keys(budget).filter((name) => used[name] > budget[name]);
for (const name of over) console.log(`over the budget: ${name} ${used[name].toFixed(2)}, and ${budget[name]} is the most`);
if (unseen) console.log("the screen is locked, so the page and the GPU had nothing to draw: this proves nothing about a window in front");
process.exit(options.check && (over.length || unseen) ? 1 : 0);
