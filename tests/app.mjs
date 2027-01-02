// Runs the tests of the app's commands, each in a program of its own and many of them at once.
//   node tests/app.mjs                 (BELLBOARD_AT_ONCE=<number> for how many at once)
//   node tests/app.mjs <words>        only the tests that have these words in their name
// Which tools a test starts and in which folders they look is in the environment, and a program has only one. So under
// `cargo test` these tests wait for each other, and most of the time each of them only waits for a stand-in.
import { execFileSync, spawn } from "node:child_process";
import { join } from "node:path";

const words = process.argv[2] ?? "";
const atOnce = Number(process.env.BELLBOARD_AT_ONCE ?? 8);
const built = execFileSync("cargo", ["test", "--locked", "-p", "bellboard", "--no-run", "--message-format=json-render-diagnostics"], { encoding: "utf8", maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "inherit"] });
const program = built.trim().split("\n").map((line) => JSON.parse(line)).findLast((one) => one.executable && one.profile.test).executable;
const cwd = join(import.meta.dirname, "..", "app"); // where cargo starts them
const names = execFileSync(program, ["--list", "--format", "terse"], { cwd, encoding: "utf8" }).split(/\r?\n/).filter((line) => line.endsWith(": test")).map((line) => line.slice(0, -6)).filter((name) => name.includes(words));

const began = performance.now(), left = [...names], failed = [];
let passed = 0;
const one = (name) => new Promise((done) => {
  const from = performance.now();
  const test = spawn(program, ["--exact", name], { cwd, stdio: ["ignore", "pipe", "pipe"] });
  let said = "";
  for (const stream of [test.stdout, test.stderr]) stream.setEncoding("utf8").on("data", (more) => { said += more; });
  test.once("close", (code) => {
    // A name that no test has any more ends well too, with "0 passed".
    const ok = code === 0 && said.includes("test result: ok. 1 passed");
    if (ok) passed++; else failed.push(name);
    console.log(`${ok ? "ok    " : "FAILED"} ${((performance.now() - from) / 1000).toFixed(1).padStart(5)} s  ${name}${ok ? "" : `\n${said}`}`);
    done();
  });
});
await Promise.all(Array.from({ length: atOnce }, async () => { while (left.length) await one(left.shift()); }));
console.log(`app tests: ${passed} passed; ${failed.length} failed; ${atOnce} at once, in ${((performance.now() - began) / 1000).toFixed(0)} s${failed.map((name) => `\n  ${name}`).join("")}`);
process.exit(passed && !failed.length ? 0 : 1);
