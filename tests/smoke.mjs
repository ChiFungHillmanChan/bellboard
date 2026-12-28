// Checks the real program finder and readers on fake sessions, on this computer's own system.
//   node tests/smoke.mjs <demo folder>
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const base = process.argv[2];
const windows = process.platform === "win32";
// Cargo needs the user's own home. What it has built gets an empty one, and a stand-in for the login shell: no record of
// the user is read, and none of their start-up files runs.
const built = execFileSync("cargo", ["build", "--release", "--locked", "-q", "-p", "bellboard-core", "--example", "snapshot", "--message-format=json-render-diagnostics"], { encoding: "utf8", maxBuffer: 1 << 26 });
const { executable } = built.trim().split("\n").map((line) => JSON.parse(line)).findLast((one) => one.executable && one.target.name === "snapshot");
const home = join(base, "home");
mkdirSync(home, { recursive: true });
const shell = join(home, "shell");
writeFileSync(shell, `#!/bin/sh\n: > "$0-asked"\nshift\nexec /bin/sh -c "$@"\n`, { mode: 0o755 });
const env = { ...process.env, HOME: home, USERPROFILE: home, SHELL: shell, CODEX_HOME: join(home, ".codex"), CLAUDE_CONFIG_DIR: base, BELLBOARD_CLAUDE: join(base, windows ? "fake-claude.cmd" : "fake-claude") };
const out = execFileSync(executable, { env, encoding: "utf8", maxBuffer: 1 << 26 });
const board = JSON.parse(out);
const sessions = board.groups.flatMap((g) => g.sessions.map((s) => ({ ...s, project: g.project })));
const demo = sessions.filter((s) => s.key.startsWith("claude:")).map((s) => `${s.name || "-"} | ${s.status}`);
console.log(demo.join("\n"));

assert.equal(board.home, home, "it looks into the empty home");
assert.ok(windows || existsSync(`${shell}-asked`), "and asks the stand-in for the login shell");
assert.equal(board.lastError, null, "the fake claude program answered");
for (const expected of ["fix login | waiting", "new button | waiting", "monthly report | idle", "nightly cleanup | blocked"]) assert.ok(demo.includes(expected), expected);
assert.equal(sessions.find((s) => s.name === "monthly report").subagentTotal, 27);
const { ask } = sessions.find((s) => s.name === "new button");
assert.deepEqual([ask.id, ask.kind, ask.questions[0].choices.map((c) => c.label)], ["ask-1", "question", ["Blue", "Green"]]);
const grok = sessions.find((s) => s.tool === "grok" && s.cwd === join(base, "work", "shop", "src"));
assert.ok(grok, "a running tool is found, with its folder");
assert.equal(grok.status, "open");
assert.equal(grok.project, "shop");
console.log("smoke test passed");
