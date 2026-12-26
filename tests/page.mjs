// Drives the real page in Chrome, with a stand-in for the Rust side, through the moments where a
// click or a key could reach the wrong agent.
//   node tests/page.mjs        (CHROME=<path> for a Chrome in an unusual place)
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";

const web = join(import.meta.dirname, "..", "web");
const places = [process.env.CHROME, "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", "/usr/bin/google-chrome"];
const program = places.find((path) => path && existsSync(path));
assert.ok(program, "Chrome was not found");

// `calls`: what the page asked of the Rust side. `replies`: what that answers.
const stub = `
window.calls = []; window.on = {}; window.replies = {}; window.channels = [];
class Channel { constructor() { channels.push(this); } }
window.__TAURI__ = { event: { listen: async (name, run) => { on[name] = run; } }, core: { Channel, invoke: (command, args) => {
  if (command !== "talk") calls.push([command, JSON.parse(JSON.stringify({ ...args, output: undefined }))]);
  return replies[command] ? replies[command](args) : Promise.resolve(command === "get_state" ? [null, null] : null);
} } };
const S = (o) => ({ tool: "claude", key: "claude:" + o.id, pid: 10, sessionId: o.id, name: o.id, cwd: "/w/shop", kind: "interactive", status: "idle", startedAt: 1, doing: null, subagents: [], subagentTotal: 0, subagentRunning: 0, source: "files", ...o });
let look = {}; // what the beat says about the window
const beat = () => on.beat({ payload: { at: Date.now(), ms: 1, everyMs: 1000, rssMb: 1, cpuPct: 1, ...look } });
const push = (...list) => {
  beat();
  on.state({ payload: { home: "/h", folder: "/h/.claude", groups: [{ root: "/w/shop", project: "shop", sessions: list.map(S) }], counts: { working: 0, waiting: 0, idle: 0, open: 0, stalled: 0 }, settings: { lang: "en", refreshMs: 1000, notify: "waiting", onClose: "ask", updates: true, usage: true, barUsage: false }, tools: [{ id: "claude", name: "Claude Code", installed: true }, { id: "codex", name: "Codex", installed: true }], accounts: window.madeAccounts ?? [], events: window.events ?? [], source: "files", lastError: null } });
};
const asks = (id, tool, text, shown = text) => ({ status: "waiting", ask: { id, kind: "permission", tool, text, shown, questions: [], simple: true } });
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const $$ = (what) => [...document.querySelectorAll(what)];
const show = (i, text) => channels[i].onmessage(new TextEncoder().encode(text.replaceAll("\\n", "\\r\\n")));
let made = 0;
replies.open_here = async () => ++made;
/** Shows a session in a terminal of this window. */
const bring = async (i) => { $$(".row .name")[i].click(); await wait(50); $$("#side-here")[0].click(); await wait(150); };
`;
const types = { ".js": "text/javascript", ".css": "text/css", ".html": "text/html" };
const server = http.createServer((request, response) => {
  const path = request.url === "/" ? "/index.html" : request.url;
  if (!existsSync(join(web, path))) return response.writeHead(404).end();
  const file = readFileSync(join(web, path));
  response.writeHead(200, { "content-type": types[extname(path)] ?? "text/plain" });
  response.end(path === "/index.html" ? String(file).replace("<script src=", () => `<script>${stub}</script><script src=`) : file);
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));

const profile = mkdtempSync(join(tmpdir(), "bellboard-page-"));
const chrome = spawn(program, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--disable-extensions", "--disable-background-networking", "--window-size=1280,820", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
const late = setTimeout(() => { console.error("no answer from Chrome in time"); chrome.kill(); process.exit(1); }, 90_000);
const address = await new Promise((done) => {
  let text = "";
  chrome.stderr.on("data", (data) => { text += data; const found = /ws:\/\/\S+/.exec(text); if (found) done(found[0]); });
});
const socket = new WebSocket(address);
await new Promise((done) => { socket.onopen = done; });
let count = 0;
const open = new Map();
socket.onmessage = ({ data }) => { const m = JSON.parse(data); open.get(m.id)?.(m.result ?? m); open.delete(m.id); };
let sessionId;
const send = (method, params = {}) => new Promise((done) => { open.set(++count, done); socket.send(JSON.stringify({ id: count, method, params, sessionId })); });
const { targetId } = await send("Target.createTarget", { url: "about:blank" });
({ sessionId } = await send("Target.attachToTarget", { targetId, flatten: true }));

const run = async (code) => {
  const { result, exceptionDetails } = await send("Runtime.evaluate", { expression: `(async () => { ${code} })()`, awaitPromise: true, returnByValue: true });
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  return result.value;
};
const click = async (what, times = 1) => {
  const [x, y] = await run(`const r = $$(${JSON.stringify(what)})[0].getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]`);
  for (let clickCount = 1; clickCount <= times; clickCount++) for (const type of ["mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount });
};
const press = async (keys) => { for (const key of keys) await send("Input.dispatchKeyEvent", { type: "keyDown", text: key, key, windowsVirtualKeyCode: key.toUpperCase().charCodeAt(0) }); };
const called = (name) => run(`await wait(150); return calls.filter(([c]) => c === "${name}").map(([, args]) => args)`);

async function scene(name, play) {
  await send("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/` });
  for (let i = 0; i < 100 && !(await run(`return Boolean(window.on?.["quit-asked"])`).catch(() => false)); i++) await new Promise((done) => setTimeout(done, 50));
  await play();
  console.log(`ok  ${name}`);
}

let failed = null;
try {
  await scene("a double click on Allow answers one question", async () => {
    await run(`push({ id: "A", job: "a" }, { id: "B", job: "b" }); await bring(0); await bring(1);
      show(0, "Bash command\\n npm test\\n1. Yes"); show(1, "Bash command\\n git push --force origin main\\n1. Yes"); await wait(50);
      push({ id: "A", terminal: 1, ...asks("ta", "Bash", "npm test") }, { id: "B", terminal: 2, ...asks("tb", "Bash", "git push --force origin main") }); await wait(700)`);
    await click(".ask .btn.go", 2);
    assert.deepEqual(await called("answer"), [{ key: "claude:A", ask: "ta", choice: 1 }]);
    await run(`await wait(600)`);
    await click(".ask .btn.go");
    assert.equal((await called("answer")).at(-1).ask, "tb", "a later click works");
  });

  await scene("an edit can be allowed, by its file name", async () => {
    await run(`push({ id: "A", job: "a" }); await bring(0); show(0, "Edit file\\n src/a.ts\\n 1 - a\\n 1 + b\\nDo you want to make this edit to a.ts?\\n 1. Yes"); await wait(50);
      push({ id: "A", terminal: 1, ...asks("ta", "Edit", "file_path: /w/shop/src/a.ts\\nnew_string: b", "a.ts") }); await wait(700)`);
    await click(".ask .btn.go");
    assert.equal((await called("answer")).length, 1);
  });

  await scene("no key is sent when the screen shows something else", async () => {
    await run(`push({ id: "A", job: "a" }); await bring(0); show(0, "Bash(ls)\\n" + "line\\n".repeat(120) + "Bash command\\n run all tools\\n git push --force\\n 1. Yes"); await wait(50);
      push({ id: "A", terminal: 1, ...asks("ta", "Bash", "ls") }); await wait(700)`);
    await click(".ask .btn.go");
    assert.deepEqual(await called("answer"), []);
    assert.match(await run(`return $$("#side-error")[0].textContent`), /no answer was sent/);
  });

  await scene("a lost answer brings the question back", async () => {
    await run(`push({ id: "A", job: "a" }); await bring(0); show(0, "Bash command\\n npm test\\n1. Yes"); await wait(50);
      window.again = () => push({ id: "A", terminal: 1, ...asks("ta", "Bash", "npm test") }); again(); await wait(700)`);
    await click(".ask .btn.go");
    assert.equal(await run(`again(); await wait(100); return $$(".ask").length`), 0);
    assert.equal(await run(`await wait(3200); again(); await wait(100); return $$(".ask").length`), 1);
  });

  await scene("a session that arrives does not take over what is being typed", async () => {
    await run(`push({ id: "T", job: "t" }, { id: "S" }); await bring(0); push({ id: "T", job: "t", terminal: 1 }, { id: "S" });
      replies.open_here = () => new Promise((done) => { window.finish = () => done(2); });
      await bring(1); $$("#confirm-yes")[0].click(); await wait(100); $$(".row .name")[0].click(); await wait(150)`);
    await press("ab");
    await run(`finish(); await wait(200)`);
    await press("cd");
    assert.deepEqual((await called("terminal_type")).map((c) => [c.id, c.text]), [[1, "a"], [1, "b"], [1, "c"], [1, "d"]]);
  });

  await scene("typing in the search is not typed to an agent", async () => {
    await run(`push({ id: "A", job: "a" }); replies.open_here = () => new Promise((done) => { window.finish = () => done(1); }); await bring(0); $$("#search")[0].focus(); finish(); await wait(200)`);
    await press("xy");
    assert.deepEqual(await called("terminal_type"), []);
    assert.equal(await run(`return $$("#search")[0].value`), "xy");
  });

  await scene("a double click opens one terminal", async () => {
    await run(`replies.open_here = () => new Promise((done) => setTimeout(() => done(++made), 300)); push({ id: "J", job: "j", kind: "background", status: "waiting" }); await wait(700)`);
    await click(".ask .btn.go", 2);
    await run(`await wait(100); $$("#side-here")[0].click(); await wait(500)`);
    assert.equal((await called("open_here")).length, 1);
    assert.equal(await run(`return $$(".term").length`), 1);
  });

  await scene("stopping is never removing, and a terminal decides whose view it is", async () => {
    await run(`push({ id: "D", job: "d", kind: "background", status: "unknown", pid: null }); $$(".row .end")[0].click(); await wait(50); $$("#confirm-yes")[0].click(); await wait(50);
      push({ id: "D", job: "d", kind: "background", status: "blocked", pid: null }); $$(".row .end")[0].click(); await wait(50); $$("#confirm-yes")[0].click()`);
    assert.deepEqual((await called("stop")).map((c) => c.remove), [false, true]);
    // After /clear the terminal runs N, and O goes on in another window.
    await run(`push({ id: "O", job: "o" }); await bring(0); push({ id: "O" }, { id: "N", terminal: 1 }); await wait(50); $$("#side-stop")[0].click(); await wait(50); $$("#confirm-yes")[0].click()`);
    assert.equal((await called("stop")).at(-1).key, "claude:N");
  });

  await scene("Option and a number types a character, and a reload is refused", async () => {
    await run(`push({ id: "A", job: "a" }); await bring(0)`);
    await send("Input.dispatchKeyEvent", { type: "keyDown", modifiers: 1, key: "#", code: "Digit3", text: "#", unmodifiedText: "3", windowsVirtualKeyCode: 51 });
    if (process.platform === "darwin") assert.deepEqual((await called("terminal_type")).map((c) => c.text), ["#"]);
    const kept = `const e = (type, init) => !document.body.dispatchEvent(new type(...init)); return [e(KeyboardEvent, ["keydown", { key: "F5", bubbles: true, cancelable: true }]), e(KeyboardEvent, ["keydown", { key: "r", ctrlKey: true, bubbles: true, cancelable: true }]), e(MouseEvent, ["contextmenu", { bubbles: true, cancelable: true }])]`;
    assert.deepEqual(await run(kept), [true, true, true]);
  });

  const menu = "Would you like to run the following command?\\n\\n $ rm -rf dist\\n\\n› 1. Yes, proceed (y)\\n  2. No, and tell Codex what to do differently (esc)\\n\\n Press enter to confirm or esc to cancel";
  const codex = (number, kind = "permission") => `push({ id: "C", tool: "codex", terminal: 1, status: "waiting", says: { state: "blocked", need: "${kind}", text: "", number: ${number} } })`;
  const another = `show(0, "\\u001b[2J\\u001b[HWould you like to run the following command?\\n $ git push --force\\n\\n› 1. Yes, proceed (y)\\n  2. No (esc)\\n\\n Press enter to confirm or esc to cancel")`;
  await scene("the menu of Codex is answered from the card, once, and only while it is there", async () => {
    await run(`push({ id: "C", job: "c", tool: "codex" }); await bring(0); show(0, "${menu}"); await wait(50); ${codex(4)}; await wait(700)`);
    assert.match(await run(`return $$(".ask .request")[0].textContent`), /rm -rf dist/);
    await click(".ask .choice", 2);
    assert.deepEqual(await called("pick"), [{ key: "claude:C", number: 4, choice: 1 }]);
    // `hidden` stops the redraw of every second, so the card is still the old one.
    await run(`${codex(6)}; await wait(700); Object.defineProperty(document, "hidden", { value: true, configurable: true }); ${another}; await wait(60)`);
    await click(".ask .choice");
    assert.equal((await called("pick")).length, 1, "the screen has changed since it was read");
    assert.match(await run(`return $$("#side-error")[0].textContent`), /no answer was sent/);
  });

  await scene("a menu that changes under the pointer is not answered by the click that was meant for the old one", async () => {
    await run(`push({ id: "C", job: "c", tool: "codex" }); await bring(0); show(0, "${menu}"); await wait(50); ${codex(4)}; await wait(700); ${another}; await wait(60); ${codex(4)}`);
    assert.match(await run(`return $$(".ask .request")[0].textContent`), /git push --force/);
    await click(".ask .choice");
    assert.deepEqual(await called("pick"), []);
    await run(`await wait(700)`);
    await click(".ask .choice");
    assert.equal((await called("pick")).length, 1, "once it can have been read, it works");
  });

  await scene("a question that cannot be read has no buttons, only the way to its terminal", async () => {
    await run(`push({ id: "C", job: "c", tool: "codex" }); await bring(0); show(0, "Trust this folder?\\n 1. Yes\\n 2. No"); await wait(50); ${codex(1, "question")}; await wait(700)`);
    assert.deepEqual(await run(`return [$$(".ask .choice").length, $$(".ask .btn").length, $$(".ask .line")[0].textContent.includes("Has a question")]`), [0, 1, true]);
  });

  await scene("who has waited longest comes first, and a notification leads to its agent", async () => {
    await run(`const now = Date.now(); push({ id: "new", status: "waiting", since: now - 1000 }, { id: "old", status: "waiting", since: now - 300000 }, { id: "x" })`);
    assert.deepEqual(await run(`return $$(".ask b").map((b) => b.textContent)`), ["old", "new"]);
    assert.match(await run(`return $$(".ask .age")[0].textContent`), /waiting for 5 min/);
    assert.equal(await run(`$$("#past-toggle")[0].click(); on["go-to"]({ payload: "claude:x" }); await wait(50); return $$("#side-name")[0].textContent + $$("#board")[0].hidden`), "xfalse");
  });

  await scene("coming back after a while shows what finished, not after a glance", async () => {
    const back = (seconds) => run(`const real = Date.now; const left = real() - ${seconds} * 1000;
      Date.now = () => left; dispatchEvent(new Event("blur")); Date.now = real;
      window.events = [{ at: left + 500, kind: "finished", key: "claude:a", tool: "claude", name: "a", cwd: "/w", text: "All done" }]; push({ id: "a" });
      dispatchEvent(new Event("focus")); await wait(50); return $$("#recap")[0].hidden ? "" : $$("#recap")[0].textContent`);
    assert.equal(await back(20), "");
    assert.match(await back(600), /away for 10 min, 1 agent finished.*All done/s);
    assert.equal(await run(`$$("#recap-close")[0].click(); return $$("#recap")[0].hidden`), true);
  });

  await scene("a conversation from before is read, and goes on without a warning", async () => {
    await run(`replies.past = async () => [{ key: "past:claude:p1", tool: "claude", sessionId: "p1", name: "<b>Fix</b> login", cwd: "/w/shop", at: Date.now() }, { key: "past:codex:p2", tool: "codex", sessionId: "p2", name: "Other", cwd: "/w/api", at: 1 }];
      replies.talk = async () => [[1, 1], [{ who: "you", text: "please", at: 1 }]];
      push({ id: "p2", tool: "codex" }); $$("#past-toggle")[0].click(); await wait(100)`);
    assert.deepEqual(await run(`return $$("#past .name").map((n) => n.textContent)`), ["<b>Fix</b> login", "Other"]);
    assert.deepEqual(await run(`return $$("#past .row .state").map((n) => n.textContent)`), ["", "open now"]);
    await run(`$$("#past .name")[0].click(); await wait(200)`);
    assert.deepEqual(await run(`return [$$(".turn").length, $$("#side-stop")[0].hidden, $$("#side-here")[0].textContent]`), [1, true, "Continue this conversation"]);
    await run(`$$("#side-here")[0].click(); await wait(200)`);
    assert.deepEqual((await called("open_here")).map((c) => c.what), [{ continue: { key: "past:claude:p1", account: null } }]);
  });

  await scene("closing the window asks once and remembers", async () => {
    await run(`push({ id: "a" }); on["close-asked"]({ payload: "ask" }); await wait(50); $$("#closing [value=stay]")[0].click(); await wait(100)`);
    assert.equal((await called("hide")).length, 1);
    assert.deepEqual(await called("set_settings"), [{ patch: { onClose: "stay" } }]);
    await run(`on["close-asked"]({ payload: "ask" }); await wait(50); $$("#closing [value='']")[0].click(); await wait(100)`);
    assert.equal((await called("hide")).length + (await called("quit")).length, 1, "Cancel does nothing");
  });

  await scene("the phone is a choice for each new agent", async () => {
    await run(`push({ id: "a" }); $$("[data-new]")[0].click(); await wait(50); $$("#folder")[0].value = "/w/shop"; $$("#phone")[0].click(); await wait(50)`);
    assert.match(await run(`return $$("#phone-hint")[0].textContent`), /stored on Anthropic's servers/);
    await run(`$$("#new-start")[0].click(); await wait(200); $$("[data-new]")[0].click(); await wait(50)`);
    assert.deepEqual((await called("open_here")).map((c) => c.what.new.phone), [true]);
    assert.equal(await run(`return $$("#phone")[0].checked`), false);
    assert.equal(await run(`$$(".tool input")[1].click(); await wait(50); return $$("#phone-check")[0].hidden`), true, "Codex has its own way");
  });

  await scene("the phone command is sent only when it stands alone", async () => {
    const turnOn = async (line) => {
      await run(`calls.length = 0; push({ id: "A", terminal: 1 }); replies.to_phone = async ({ step }) => { if (step === "type") show(0, "\\u001b[2J\\u001b[H> old\\n${line}/remote-control"); }; await wait(50); $$("#side-phone")[0].click(); await wait(50); $$("#confirm-yes")[0].click(); await wait(2600)`);
      return (await called("to_phone")).map((c) => c.step);
    };
    await run(`push({ id: "A", job: "a" }); await bring(0)`);
    assert.deepEqual(await turnOn("❯ delete the old"), ["type", "undo"]);
    assert.match(await run(`return $$("#side-error")[0].textContent`), /nothing was sent/);
    assert.deepEqual(await turnOn("❯ "), ["type", "enter"]);
  });

  await scene("a newer version is one click, and asks first when agents would end", async () => {
    const button = `$$("#update")[0]`;
    assert.equal(await run(`push(); await wait(50); return ${button}.hidden`), true);
    await run(`on.newer({ payload: { version: "9.9.9", notes: "<b>news</b>", percent: null } }); calls.length = 0`);
    assert.deepEqual(await run(`return [${button}.hidden, ${button}.textContent, ${button}.title]`), [false, "Update to 9.9.9", "<b>news</b>"]);
    await click("#update");
    assert.deepEqual(await called("update_now"), [{ end: false }], "nothing runs here, so one click is enough");
    await run(`on.newer({ payload: { version: "9.9.9", notes: "", percent: 40 } })`);
    assert.deepEqual(await run(`${button}.click(); return [${button}.disabled, ${button}.textContent]`), [true, "Downloading 40%"]);
    assert.equal((await called("update_now")).length, 1, "not twice");
    await run(`on.newer({ payload: { version: "9.9.9", notes: "", percent: null } }); let more = 1; replies.update_now = ({ end }) => Promise.reject(end && more-- < 1 ? "updateWrong" : "agentsRun"); calls.length = 0`);
    await click("#update");
    assert.deepEqual(await called("update_now"), [{ end: false }], "it waits for the answer");
    await click('#confirm button[value=""]');
    assert.deepEqual(await called("update_now"), [{ end: false }], "Cancel means no");
    await run(`on["update-asked"]({})`);
    await click("#confirm-yes");
    assert.deepEqual(await called("update_now"), [{ end: false }, { end: false }, { end: true }]);
    await click("#confirm-yes");
    assert.deepEqual((await called("update_now")).slice(3), [{ end: true }], "asked again: another agent was started in the meantime");
    assert.match(await run(`return $$("#notice")[0].textContent`), /signature/);
  });

  // Two accounts of one tool and one of another.
  const accounts = `window.limit = (minutes, percent) => ({ minutes, percent, resetsAt: Date.now() / 1000 + 4000 });
    const A = (id, chosen, more) => ({ id, tool: id.split("@")[0], name: id.split("@")[1] ?? "", chosen, signedIn: true, plan: "max", email: "", limits: [], at: Date.now(), ...more });
    window.madeAccounts = [A("claude", true, { limits: [limit(300, 42.6), limit(10080, 91)] }), A("claude@work", false, { email: "<b>me@example.com</b>" }), A("codex", true, { limits: [limit(10080, 14)] })];`;

  await scene("all accounts and their use, and which one new agents get", async () => {
    assert.equal(await run(`push(); await wait(50); return $$("#accounts")[0].hidden`), true, "nothing is known");
    await run(`${accounts} push(); await wait(50)`);
    assert.deepEqual(await run(`return $$("#limits .meter").map((m) => [m.textContent, m.dataset.level])`), [["Claude91%", "full"], ["Codex14%", "fine"]]);
    await click("#limits");
    const seen = await run(`await wait(50); return $$(".account").map((n) => [n.querySelector("b").textContent, n.querySelector("input").hidden, n.querySelector("input").checked, n.querySelectorAll(".account-limits .line").length])`);
    assert.deepEqual(seen, [["Claude Code · usual account", false, true, 2], ["Claude Code · work", false, false, 0], ["Codex", true, true, 1]]);
    assert.equal(await run(`return $$(".account")[1].textContent.includes("<b>me@example.com</b>")`), true, "text, not HTML");
    await run(`$$(".account input")[1].click()`);
    assert.deepEqual(await called("choose_account"), [{ tool: "claude", name: "work" }]);
    await run(`madeAccounts[0].chosen = false; Object.assign(madeAccounts[1], { chosen: true, limits: [limit(300, 20)] }); push(); await wait(50)`);
    assert.deepEqual(await run(`return $$("#limits .meter").map((m) => m.textContent)`), ["Claude · work20%", "Codex14%"], "whose numbers these are");
    await run(`on["accounts-asked"]({}); await wait(20)`);
    assert.equal(await run(`return $$("#accounts")[0].open`), true, "from the icon's menu");
    await click("#search");
    assert.equal(await run(`return $$("#accounts")[0].open`), false);
  });

  await scene("a new agent with a new account", async () => {
    await run(`${accounts} push(); $$("[data-new]")[0].click(); await wait(50); $$("#folder")[0].value = "/w/shop"; $$("#tools input")[0].click(); await wait(20)`);
    assert.deepEqual(await run(`return [$$("#account")[0].value, $$("#account option").map((o) => o.textContent), $$("#account-name")[0].hidden]`), ["", ["usual account", "work (<b>me@example.com</b>)", "Add another account…"], true]);
    await run(`const a = $$("#account")[0]; a.value = "+"; a.dispatchEvent(new Event("change")); $$("#account-name")[0].value = "a b"; replies.add_account = () => Promise.reject("accountName"); $$("#new-start")[0].click(); await wait(100)`);
    assert.match(await run(`return $$("#new-error")[0].textContent`), /letters/);
    assert.deepEqual(await called("open_here"), [], "nothing is opened with the wrong account");
    await run(`replies.add_account = async () => "lab"; $$("#account-name")[0].value = "lab"; $$("#new-start")[0].click(); await wait(200)`);
    assert.equal((await called("open_here"))[0].what.new.account, "lab");
    await run(`$$("[data-new]")[0].click(); await wait(50); $$("#tools input")[1].click(); await wait(20); $$("#new-start")[0].click(); await wait(200)`);
    assert.equal((await called("open_here"))[1].what.new.account, "", "each tool has its own");
  });

  await scene("a conversation goes on with another account, only after a yes", async () => {
    await run(`${accounts} push({ id: "A", job: "a" }); await bring(0); push({ id: "A", terminal: 1 }); await wait(50); calls.length = 0;
      window.choose = (name) => { const a = $$("#side-account")[0]; a.value = name; a.dispatchEvent(new Event("change")); }; choose("work"); await wait(100)`);
    assert.deepEqual(await run(`return [$$("#confirm")[0].open, $$("#side-account")[0].value]`), [true, ""]);
    await click('#confirm button[value=""]');
    assert.deepEqual(await called("open_here"), [], "Cancel means no");
    // The old one ends while the new one is on its way.
    await run(`replies.open_here = () => new Promise((done) => { window.finish = () => done(2); }); choose("work"); await wait(50); $$("#confirm-yes")[0].click(); await wait(100);
      push({ id: "A", terminal: 1 }); on["terminal-ended"]({ payload: 1 }); push(); await wait(50); finish(); await wait(150);
      push({ id: "A", key: "claude@work:A", account: "work", terminal: 2 }); await wait(50)`);
    assert.deepEqual((await called("open_here"))[0].what, { continue: { key: "claude:A", account: "work" } });
    assert.deepEqual(await run(`return [$$("#side-tool")[0].textContent, $$("#side-account")[0].value, $$(".row .tag")[0].textContent, $$("#terms > *").filter((n) => !n.hidden).length]`), ["Claude Code · work", "work", "Claude Code · work", 1]);
    await press("x");
    assert.deepEqual((await called("terminal_type")).at(-1), { id: 2, text: "x" });
    await run(`push({ id: "C", tool: "codex", key: "codex:C" }); await wait(20); $$(".row .name")[0].click(); await wait(50)`);
    assert.equal(await run(`return $$("#side-account")[0].hidden`), true, "Codex has no way to do this");
  });

  await scene("a window that nobody sees stands still, and is up to date once it is seen again", async () => {
    await run(`window.changes = 0; new MutationObserver((list) => { changes += list.length; }).observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
      window.reads = 0; replies.talk = async () => { reads++; return null; };
      push({ id: "A", status: "busy", since: Date.now() - 5000 }); $$(".row .name")[0].click(); await wait(100)`);
    const text = () => run(`return $$(".row .name, .row .state").map((n) => n.textContent)`);
    const before = await run(`look = { visible: false, front: false }; beat(); await wait(50); changes = reads = 0; return $$(".row .name, .row .state").map((n) => n.textContent)`);
    assert.equal(before[0], "A");
    await run(`push({ id: "A", name: "renamed", status: "busy", since: Date.now() - 5000 }); await wait(2500)`);
    assert.deepEqual(await text(), before, "neither the new name nor another second");
    assert.deepEqual(await run(`return [changes, reads]`), [0, 0], "nothing at all was drawn, and the conversation was not asked for");
    await run(`look = { visible: true, front: false }; beat(); await wait(100)`);
    const [name, state] = await text();
    assert.equal(name, "renamed", "the newest state, at once");
    assert.ok(await run(`return reads`) > 0);
    await run(`await wait(1200)`);
    assert.notEqual((await text())[1], state, "the seconds count again");
  });

  await scene("an agent that begins to wait rings three times, and nothing moves for ever", async () => {
    const moves = () => run(`await wait(50); return document.getAnimations().map(({ animationName, effect }) => [animationName, effect.pseudoElement, effect.getComputedTiming().iterations, effect.getComputedTiming().duration])`);
    await run(`push({ id: "A", job: "a" })`);
    assert.deepEqual(await moves(), []);
    await run(`push({ id: "A", job: "a", status: "waiting" })`);
    assert.deepEqual(await moves(), [["ring", "::after", 3, 1200]]);
    await run(`document.getAnimations().forEach((a) => a.finish()); push({ id: "A", job: "a", status: "waiting", since: 1 })`);
    assert.deepEqual(await moves(), [], "it still waits, and is still");
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
    await run(`push({ id: "A", job: "a" }); await wait(50); push({ id: "A", job: "a", status: "waiting" })`);
    assert.deepEqual(await moves(), [], "not for someone who wants less motion");
    await send("Emulation.setEmulatedMedia", { features: [] });
    // Programs can ask for a cursor that blinks, in two ways.
    await run(`push({ id: "A", job: "a" }); await bring(0); $$(".xterm-helper-textarea")[0].focus(); show(0, "\\u001b[?12h\\u001b[1 qhello")`);
    assert.equal(await run(`await wait(150); return $$(".xterm-cursor").length`), 1);
    assert.deepEqual(await moves(), [], "nor a cursor");
  });

  await scene("text from a session is never HTML", async () => {
    const seen = await run(`const x = "<img src=x onerror=window.hacked=1><b>hi</b>";
      replies.talk = async () => [[1, 1], [{ who: "you", text: x, at: 1 }, { who: "agent", text: "a\\n\`\`\`\\n" + x + "\\n\`\`\`", at: 2 }, { who: "tool", text: x, at: 3 }]];
      const { ask } = asks("t", x, x);
      push({ id: x, cwd: x, status: "waiting", doing: { text: x, at: 1 }, ask: { ...ask, questions: [{ text: x, multi: false, choices: [{ label: x, description: x }] }] } });
      await wait(50); $$(".row .name")[0].click(); await wait(200); return [$$("img").length, window.hacked ?? 0, $$(".turn").length]`);
    assert.deepEqual(seen, [0, 0, 3]);
  });
} catch (error) {
  failed = error;
}
clearTimeout(late);
socket.close();
chrome.kill();
await new Promise((done) => (chrome.exitCode === null && chrome.signalCode === null ? chrome.once("exit", done) : done()));
server.close();
server.closeAllConnections();
rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
if (failed) throw failed;
console.log("page test passed");
process.exit(0);
