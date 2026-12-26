// Builds a throwaway Claude folder with every kind of session in it, for looking at the window.
//   node tests/demo-home.mjs            prints the folder
//   CLAUDE_CONFIG_DIR=<folder> BELLBOARD_CLAUDE=<folder>/fake-claude BELLBOARD_DATA_DIR=<folder>/data cargo run -p bellboard
//   On Windows the program is <folder>\\fake-claude.cmd.
//   DEMO_POUR=100 on top of that (not on Windows): an agent that is opened in the window writes 100 lines a second.
import { spawn } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const base = realpathSync(mkdtempSync(join(tmpdir(), "bellboard-demo-")));
const dir = (...parts) => {
  const path = join(base, ...parts);
  mkdirSync(path, { recursive: true });
  return path;
};
const sessions = dir("sessions");
dir("work", "shop", ".git");
const shop = join(base, "work", "shop");
const src = dir("work", "shop", "src");
const notes = dir("work", "notes");
const now = Date.now();
const at = (ago) => new Date(now - ago).toISOString();
const says = (text, ago = 4000) => ({ type: "assistant", timestamp: at(ago), message: { content: [{ type: "text", text }] } });
const runs = (name, input, ago = 2000) => ({ type: "assistant", timestamp: at(ago), message: { content: [{ type: "tool_use", name, input }] } });
const jsonl = (lines) => lines.map((l) => JSON.stringify(l) + "\n").join("");

function session(status, name, cwd, ageMs, lines, more = {}, sessionId = `demo-${status}`) {
  const child = spawn(process.execPath, ["-e", "setTimeout(() => {}, 900_000)"], { detached: true, stdio: "ignore", windowsHide: true });
  child.unref();
  writeFileSync(join(sessions, `${child.pid}.json`), JSON.stringify({ pid: child.pid, sessionId, name, cwd, kind: "interactive", status, startedAt: now - ageMs, updatedAt: now, ...more }));
  const project = dir("projects", cwd.replace(/[^A-Za-z0-9]/g, "-"));
  writeFileSync(join(project, `${sessionId}.jsonl`), jsonl(lines));
  return join(project, sessionId);
}

session("busy", `<img src=x onerror="document.title='XSS'">`, shop, 7_500_000, [runs("Edit", { file_path: join(src, "cart.ts") })]);
session("shell", "run the whole test suite 🧪", src, 300_000, [runs("Bash", { command: "bun test --coverage ".repeat(20) })]);
session("waiting", "fix login", shop, 1_200_000, [runs("Bash", { command: "rm -rf dist" }, 65_000)]);
const question = { question: "Which colour should the button have?", options: [{ label: "Blue", description: "Like the other buttons" }, { label: "Green", description: "Stands out more" }] };
session("waiting", "new button", shop, 600_000, [{ type: "assistant", timestamp: at(9000), message: { content: [{ type: "tool_use", id: "ask-1", name: "AskUserQuestion", input: { questions: [question] } }] } }], { waitingFor: "input needed" }, "demo-question");
session("blocked", "", notes, 90_000_000, [says("我需要你決定：保留舊的格式，還是全部轉換？", 3_700_000)]);
session("dreaming", "a state this version does not know", notes, 5_000, []);
const idle = session("idle", "monthly report", notes, 40_000, [says("All 27 parts are done.")]);
mkdirSync(join(idle, "subagents"), { recursive: true });
const sub = (id, meta, line) => {
  writeFileSync(join(idle, "subagents", `agent-${id}.meta.json`), JSON.stringify(meta));
  writeFileSync(join(idle, "subagents", `agent-${id}.jsonl`), jsonl([line]));
};
for (let i = 1; i <= 25; i++) sub(`f${i}`, { agentType: "general-purpose", description: `Check part ${i}`, model: "haiku", finished: true }, says("done"));
sub("r1", { agentType: "Explore", description: "Find every caller of the old API", model: "sonnet", finished: false }, runs("Grep", { pattern: "legacyFetch\\(" }));
sub("r2", { agentType: "general-purpose", model: "opus", finished: false }, says("Comparing the two reports"));

// A tool that keeps no records: only its running program can be seen.
writeFileSync(join(dir("bin"), "grok"), "setTimeout(() => {}, 900_000)");
spawn(process.execPath, [join(base, "bin", "grok")], { cwd: src, detached: true, stdio: "ignore", windowsHide: true }).unref();

const background = [{ id: "bg", sessionId: "bg-1", state: "blocked", kind: "background", name: "nightly cleanup", cwd: notes, startedAt: now - 900_000_000 }];
writeFileSync(join(base, "background.json"), JSON.stringify(background));
if (process.platform === "win32") writeFileSync(join(base, "fake-claude.cmd"), '@type "%~dp0background.json"\r\n');
else {
  // Opened as an agent it has no word of its own first, only settings for the session, or nothing.
  writeFileSync(join(base, "fake-claude"), `#!/bin/sh
here="$(dirname "$0")"
case "$DEMO_POUR:$1" in [1-9]*:--* | [1-9]*:) exec "${process.execPath}" "$here/pour.mjs" ;; esac
cat "$here/background.json"
`);
  chmodSync(join(base, "fake-claude"), 0o755);
  writeFileSync(join(base, "pour.mjs"), `import { writeFileSync } from "node:fs";
import { join } from "node:path";
const { pid } = process, now = Date.now();
writeFileSync(join(import.meta.dirname, "sessions", pid + ".json"), JSON.stringify({ pid, sessionId: "demo-pour-" + pid, name: "a long build", cwd: process.cwd(), kind: "interactive", status: "busy", startedAt: now, updatedAt: now }));
let line = 0;
setInterval(() => {
  for (const due = ((Date.now() - now) * process.env.DEMO_POUR) / 1000; line < due; line++) console.log(line + " \\x1b[32mok\\x1b[0m src/part-" + (line % 97) + ".ts is built");
}, 1000 / process.env.DEMO_POUR);
`);
}
console.log(base);
