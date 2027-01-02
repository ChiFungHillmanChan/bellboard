// Drives the real page in Chrome, with a stand-in for the Rust side, through the moments where a
// click or a key could reach the wrong agent.
//   node tests/page.mjs        (CHROME=<path> for a Chrome in an unusual place)
//   node tests/page.mjs <words>        only the scenes that have these words in their name
//   BELLBOARD_AT_ONCE=<number> node tests/page.mjs        in so many browsers at once, each of which takes the next scene
//   BELLBOARD_SHOTS=<folder> node tests/page.mjs        also saves pictures: <moment>-<lang>-<light|dark>.png
//   BELLBOARD_SLOW=<times> node tests/page.mjs        in a page that is so many times slower, as on a busy computer
//   BELLBOARD_LATE=<ms> node tests/page.mjs        in a page that gets its frames so much later, as where drawing is slow
//
// The two show different mistakes. SLOW: the page's own work takes longer, so it shows what goes wrong when much happens
// before the page is done. It hardly shows a wait that is too short for a frame: 20 times slower, a frame still comes
// within 15 ms, and `wait(50)` is enough. LATE: that a dialog has closed, requestAnimationFrame and ResizeObserver come
// later, so it shows a scene that waits for a time where it has to wait for the thing itself. The page works as fast as
// ever then, and what the browser does by itself (layout, scrolling, focus) is not later.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";

const atOnce = Number(process.env.BELLBOARD_AT_ONCE ?? 1);
if (atOnce > 1) {
  // Each of them goes through all scenes and plays those that no other one has taken, so one that has ended well has seen
  // to it that every scene is played. What one has taken and not played to its end has failed, and its run with it.
  const turns = mkdtempSync(join(tmpdir(), "bellboard-turns-"));
  const env = { ...process.env, BELLBOARD_AT_ONCE: "1", BELLBOARD_TURNS: turns };
  const ends = await Promise.all(Array.from({ length: atOnce }, () => new Promise((done) => spawn(process.execPath, process.argv.slice(1), { env, stdio: "inherit" }).once("exit", done))));
  const taken = readdirSync(turns).length;
  rmSync(turns, { recursive: true, force: true });
  const well = taken > 0 && ends.every((code) => code === 0);
  console.log(`page test ${well ? "passed" : "FAILED"}: ${taken} scenes, ${atOnce} at once`);
  process.exit(well ? 0 : 1);
}
const turns = process.env.BELLBOARD_TURNS;

const web = join(import.meta.dirname, "..", "web");
const places = [process.env.CHROME, "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", "/usr/bin/google-chrome"];
const program = places.find((path) => path && existsSync(path));
assert.ok(program, "Chrome was not found");
const shots = process.env.BELLBOARD_SHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const slow = Number(process.env.BELLBOARD_SLOW ?? 1);
/** How long a check waits for the page. That depends on the computer, so it is far more than it needs. */
const patience = 8000 * slow * (process.env.BELLBOARD_TURNS ? 3 : 1);

/** The app's own table of tools: the id and the name of each. */
const lines = readFileSync(join(web, "..", "core", "src", "tools.rs"), "utf8").split("TOOLS: &[Tool] = &[")[1]?.split("\n];")[0] ?? "";
const table = [...lines.matchAll(/^ {4}tool\("?([\w-]+)"?, "(.+?)", /gm)].map(([, id, name]) => [id.toLowerCase(), name]);
// However an entry is written, a comma ends it, once texts, comments and what is in brackets are gone.
const entries = lines.replace(/"[^"]*"|\/\/.*/g, "").replace(/\([^()]*\)|\{[^{}]*\}/g, "").split(",").filter((entry) => entry.trim());
assert.ok(table[0]?.[0] === "claude" && table.length === entries.length, `the table of tools was not read: ${table.length} of ${entries.length}`);

/** So many milliseconds later comes what the browser tells the page with a frame: that a dialog has closed, that it is time
 *  to draw, that something has another size. */
const lag = Number(process.env.BELLBOARD_LATE ?? 0);
const later = `
addEventListener("close", (event) => {
  if (!event.isTrusted) return;
  event.stopImmediatePropagation();
  setTimeout(() => event.target.dispatchEvent(new Event("close")), ${lag});
}, true);
window.requestAnimationFrame = (run) => setTimeout(() => run(performance.now()), ${lag});
window.cancelAnimationFrame = clearTimeout;
window.ResizeObserver = class extends ResizeObserver { constructor(run) { super((...all) => setTimeout(run, ${lag}, ...all)); } };
`;

// `calls`: what the page asked of the Rust side. `replies`: what that answers.
const stub = `${lag ? later : ""}
window.calls = []; window.on = {}; window.replies = {};
// What the page has thrown, and nobody has caught. No scene may leave anything here.
window.broken = [];
addEventListener("error", (event) => broken.push("error: " + (event.error?.stack ?? event.message)));
addEventListener("unhandledrejection", ({ reason }) => broken.push("rejection: " + (reason?.stack ?? reason)));
// The Rust side knows a channel only by the number that it was made with.
const channels = [];
class Channel { onmessage = () => {}; id = channels.push(this) - 1; }
// The scenes read what a terminal shows from its elements, and there are none where the graphics processor draws it. So here
// the page has that only where a scene says so, and then also if the computer has to work it out without one.
let graphics = false;
const contextOf = HTMLCanvasElement.prototype.getContext;
HTMLCanvasElement.prototype.getContext = function (kind, more) { return kind !== "webgl2" ? contextOf.call(this, kind, more) : graphics ? contextOf.call(this, kind, { ...more, failIfMajorPerformanceCaveat: false }) : null; };
window.__TAURI__ = { event: { listen: async (name, run) => { on[name] = run; } }, core: { Channel, invoke: (command, args, more) => {
  if (args?.output) args = { ...args, output: channels[args.output.id] ?? new Channel() };
  if (command !== "talk") calls.push([command, JSON.parse(JSON.stringify({ ...args, output: undefined }))]);
  const reply = replies[command] ? replies[command](args, more) : Promise.resolve(command === "get_state" ? [null, null] : null);
  if (command === "open_here") reply.then((id) => { pages[id] = args.output; }, () => {});
  return reply;
} } };
// The terminals of the app: what each has written, and the channel of the page that shows it.
const written = {}, pages = {};
const bytes = (text) => new TextEncoder().encode(text);
/** The program in the terminal with the number i + 1 writes this. */
const show = (i, text) => {
  const more = text.replaceAll("\\n", "\\r\\n");
  written[i + 1] = (written[i + 1] ?? "") + more;
  pages[i + 1]?.onmessage(bytes(more));
};
replies.terminal_attach = async ({ id, output }) => { pages[id] = output; output.onmessage(bytes(written[id] ?? "")); };
replies.terminal_detach = async ({ id }) => { delete pages[id]; };
replies.terminals = async () => JSON.parse(sessionStorage.getItem("terminals")) ?? [];
replies.get_auto = async () => JSON.parse(sessionStorage.getItem("auto"));
/** A terminal that the app opens by itself. */
const openedByApp = (id, tool = "claude") => on["terminal-opened"]({ payload: { id, key: null, tool, folder: "/w/shop", cols: 100, rows: 30 } });
/** How the board shows a plain terminal: the user's own shell. */
const plain = (terminal, more) => ({ id: "shop", key: "shell:" + terminal, tool: "shell", sessionId: null, status: "open", terminal, ...more });
/** What the terminal on the screen shows. */
const screenText = () => $$(".term").find((n) => n.checkVisibility())?.querySelector(".xterm-rows").textContent.trim(); // the cursor is a space
const S = (o) => ({ tool: "claude", key: "claude:" + o.id, pid: 10, sessionId: o.id, name: o.id, cwd: "/w/shop", kind: "interactive", status: "idle", startedAt: 1, doing: null, subagents: [], subagentTotal: 0, subagentRunning: 0, source: "files", ...o });
let look = {}; // what the beat says about the window
let settings = { lang: "en", refreshMs: 1000, notify: "waiting", onClose: "ask", updates: true, usage: true, barUsage: false, phoneNew: false, mostWorking: 0, holdBusy: false, showUse: "all", showStep: true, showTimes: false, showMeter: true };
const names = ${JSON.stringify(Object.fromEntries(table))};
/** A tool is found when it has a path here. */
let paths = { claude: "/h/bin/claude", codex: "/h/bin/codex" };
let own = []; // those that the user has added, as the app knows them
const logins = { claude: "claude auth login", codex: "codex login", antigravity: "agy login", muse: "muse", kimi: "kimi", openclaw: "openclaw onboard", opencode: "opencode auth login", copilot: "copilot login" };
const remotes = { claude: "/remote-control", antigravity: "/remote-control", copilot: "/remote on" };
const what = { full: ["claude", "codex", "antigravity"], phone: ["claude", "antigravity"], accounts: ["claude", "codex", "kimi", "openclaw"], shares: ["claude", "codex", "kimi"] };
const folders = { claude: ".claude", codex: ".codex", kimi: ".kimi-code", openclaw: ".openclaw" };
const switches = { opencode: "opencode auth switch <provider> <name>", copilot: "/user switch" };
const tool = (id) => ({ id, name: names[id], installed: id in paths, path: paths[id] ?? null, login: logins[id] ?? null, loginInside: id === "kimi" ? "/login" : null, changes: switches[id] ?? null, home: folders[id] ?? null, remote: remotes[id] ?? null, own: false, ...Object.fromEntries(Object.entries(what).map(([can, ids]) => [can, ids.includes(id)])) });
replies.set_settings = async ({ patch }) => (settings = { ...settings, ...patch });
replies.get_version = async () => "1.2.3";
replies.schedules = async () => [];
const beat = () => on.beat({ payload: { at: Date.now(), ms: 1, everyMs: 1000, rssMb: 1, cpuPct: 1, ...look } });
const push = (...list) => {
  beat();
  on.state({ payload: { home: "/h", folder: "/h/.claude", groups: [{ root: "/w/shop", project: "shop", sessions: list.map(S) }], counts: { working: 0, waiting: 0, idle: 0, open: 0, stalled: 0, ...window.counted }, settings, tools: [...Object.keys(names).map(tool), ...own, { ...tool("shell"), name: "shell", installed: true }], accounts: window.madeAccounts ?? [], rules: window.madeRules ?? [], accountsUnread: window.unread ?? false, events: window.events ?? [], source: "files", lastError: null } });
};
const asks = (id, tool, text, shown = text) => ({ status: "waiting", ask: { id, kind: "permission", tool, text, shown, questions: [], simple: true } });
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const $$ = (what) => [...document.querySelectorAll(what)];
let made = 0;
replies.open_here = async () => ++made;
/** Waits until something holds, as long as the page takes for that here. If it never does, \`now\` says how things stand. */
const till = async (check, now = () => "") => { for (const end = Date.now() + ${patience}; !check(); await wait(10)) if (Date.now() > end) throw new Error("it never held: " + check + " " + now()); };
/** Until two frames have gone by, and with them what the page does because of what has just happened. */
const framed = async () => { for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame); };
/** Until the page has asked the Rust side for this, so many times. */
const asked = (command, times = 1) => till(() => calls.filter(([c]) => c === command).length >= times);
/** Starts what the dialog for a new agent says, until that is done or has failed. */
const start = async () => { $$("#new-start")[0].click(); await till(() => !$$("#new-start")[0].disabled); };
/** The user goes on with a session in this window. */
const goOn = async (i) => { $$(".row .name")[i].click(); await till(() => $$("#side-here")[0].checkVisibility()); $$("#side-here")[0].click(); };
/** The same, until its terminal is on the screen and has the keys. */
const bring = async (i) => {
  const before = $$(".term");
  await goOn(i);
  await till(() => { const term = document.activeElement.closest(".term"); return term?.checkVisibility() && !before.includes(term); });
};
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
// Without the flag about occluded windows the page counts as hidden, and draws nothing, from the moment when the
// computer's display turns off.
const chrome = spawn(program, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--disable-extensions", "--disable-background-networking", "--disable-backgrounding-occluded-windows", "--enable-unsafe-swiftshader", "--window-size=1280,820", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
/** How long Chrome may take to start, and a scene until it is over. The longest one took 22 s on Linux with 4 processors, and
 *  45 s with LATE=300. */
const longest = 120_000 * (slow + lag / 100);
let limit;
/** Ends the run if this is still going on by then: Chrome does not answer, or a scene waits for what never comes. It begins
 *  anew with every scene, so a run is never ended because there are many of them. */
const within = (what) => {
  clearTimeout(limit);
  limit = setTimeout(() => { console.error(`no answer from Chrome in ${longest / 1000} s: ${what}`); chrome.kill(); process.exit(1); }, longest);
};
within("it has not started");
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
if (slow > 1) await send("Emulation.setCPUThrottlingRate", { rate: slow });

const run = async (code) => {
  const { result, exceptionDetails } = await send("Runtime.evaluate", { expression: `(async () => { ${code} })()`, awaitPromise: true, returnByValue: true });
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  return result.value;
};
/** For what takes the page a moment: a check that is made again until it holds. */
const until = async (check) => {
  for (const end = Date.now() + patience; ; await new Promise((done) => setTimeout(done, 50))) {
    try { return await check(); } catch (error) { if (Date.now() > end) throw error; }
  }
};
/** Where the middle of this is on the screen. */
const middle = (what) => run(`const r = $$(${JSON.stringify(what)})[0].getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]`);
const mouse = (type, [x, y], clickCount) => send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount });
/** One click there. `clickCount` is 2 for the second half of a double click. */
const clickAt = async (at, clickCount = 1) => { for (const type of ["mousePressed", "mouseReleased"]) await mouse(type, at, clickCount); };
const click = async (what, times = 1) => {
  const at = await middle(what);
  // All of them at once, as nothing waits for the page between the two halves of a double click. On a busy computer its
  // answer can take longer than the page takes a second click for the same one.
  await Promise.all(Array.from({ length: times * 2 }, (_, i) => mouse(i % 2 ? "mouseReleased" : "mousePressed", at, 1 + (i >> 1))));
};
/** Types text. A key has the number of the letter or digit that is on it. The number of the character "!"
 *  is that of Page Up, and Chrome on Windows then moves the cursor and types nothing. */
const press = async (keys) => {
  for (const key of keys) {
    const on = { "!": "1" }[key] ?? key.toUpperCase();
    assert.match(on, /^[A-Z0-9 ]$/, `on which key is ${key}?`);
    await send("Input.dispatchKeyEvent", { type: "keyDown", text: key, key, windowsVirtualKeyCode: on.charCodeAt(0) });
  }
};
/** A key that types nothing. `modifiers`: 1 Alt, 2 Ctrl, 4 Cmd, 8 Shift. */
const strike = (key, code, modifiers = 0) => send("Input.dispatchKeyEvent", { type: "keyDown", key, code: key, windowsVirtualKeyCode: code, modifiers });
const resize = async (width, height = 820) => {
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: shots ? 2 : 1, mobile: false });
  await until(async () => assert.deepEqual(await run(`return [innerWidth, innerHeight]`), [width, height], "the window has its new size"));
};
const called = (name) => run(`await wait(150); return calls.filter(([c]) => c === "${name}").map(([, args]) => args)`);
/** Until the page shows this, or has done it. `read` looks once and does not wait. */
const shows = (read, expected, why) => until(async () => assert.deepEqual(await read(), expected, why));
/** Until the question with this title is open. Answers what else it says: the text, and the word for yes. */
const question = (title) => until(async () => {
  const [open, words, ...rest] = await run(`return [$$("#confirm")[0].open, ...["h", "text", "yes"].map((part) => $$("#confirm-" + part)[0].textContent)]`);
  assert.deepEqual([open, words], [true, title]);
  return rest;
});
/** Does what closes the question that is open, and waits until the page has heard of that. The browser tells it with the
 *  next frame, and on a computer that is slow to draw that is long after the click. */
const closes = async (act) => {
  await run(`window.heard = false; $$("#confirm")[0].addEventListener("close", () => { heard = true; }, { once: true })`);
  await act();
  await until(async () => assert.ok(await run(`return heard`), "the page has heard the answer"));
};
/** A click on yes or on Cancel. */
const decide = (yes) => closes(() => click(yes ? "#confirm-yes" : '#confirm button[value=""]'));

/** Until the terminal on the screen has the keys. It takes them once the page has drawn it. */
const terminalHasKeys = () => until(async () => assert.ok(await run(`return Boolean(document.activeElement.closest(".term")?.checkVisibility())`), "the terminal has the keys"));

const words = process.argv[2] ?? "";
let played = 0, turn = 0;
/** Whether this scene is for this browser, when several play at once: a file can be made only once. */
const mine = () => {
  if (!turns) return true;
  try { writeFileSync(join(turns, String(turn++)), "", { flag: "wx" }); return true; } catch (error) { if (error.code !== "EEXIST") throw error; return false; }
};
async function scene(name, play) {
  if (!name.includes(words) || !mine()) return;
  within(name);
  played++;
  // The page has the focus, whatever has it on this computer and whatever the scene before did. One key that leads into
  // the toolbar of Chrome takes it away, and on Windows a new page does not get it back. A field can be chosen then all
  // the same, but nothing hears of it: xterm draws no cursor, and a tool is not told that it is in front.
  await send("Emulation.setFocusEmulationEnabled", { enabled: true });
  // Nor does it find what the scene before has left in the browser, as the tool and the folder that were used last: a
  // scene goes the same way by itself and after all the others.
  if (played > 1) await run(`localStorage.clear()`);
  await send("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/` });
  await until(async () => assert.ok(await run(`return Boolean(window.on?.["quit-asked"])`), `the page has begun: ${name}`));
  await until(async () => assert.ok(await run(`return document.hasFocus()`), `the page has the focus when this begins: ${name}`));
  await play();
  assert.deepEqual(await run(`return window.broken`), [], `the page has thrown nothing: ${name}`);
  console.log(`ok  ${name}`);
}

let failed = null;
try {
  await scene("this test hears it when the page throws, also where nobody waits for that", async () => {
    await run(`setTimeout(() => { throw new Error("thrown"); }); Promise.reject(new Error("rejected"))`);
    await shows(() => run(`return (window.broken ?? []).map((text) => /thrown|rejected/.exec(text)?.[0]).sort()`), ["rejected", "thrown"]);
    await run(`broken.length = 0`); // otherwise this scene would have failed
  });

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
      await goOn(1); $$("#confirm-yes")[0].click(); await till(() => window.finish); $$(".row .name")[0].click()`);
    await terminalHasKeys();
    await press("ab");
    await run(`finish(); await till(() => $$("#side-tabs [role=tab]").length === 2); await wait(200)`);
    await press("cd");
    assert.deepEqual((await called("terminal_type")).map((c) => [c.id, c.text]), [[1, "a"], [1, "b"], [1, "c"], [1, "d"]]);
  });

  await scene("typing in the search is not typed to an agent", async () => {
    await run(`push({ id: "A", job: "a" }); replies.open_here = () => new Promise((done) => { window.finish = () => done(1); }); await goOn(0); $$("#search")[0].focus(); finish(); await wait(200)`);
    await press("xy");
    assert.deepEqual(await called("terminal_type"), []);
    assert.equal(await run(`return $$("#search")[0].value`), "xy");
  });

  await scene("a double click opens one terminal, whether the app answers after the second click or before it", async () => {
    const board = (j, ...more) => `push(${[{ id: "B", job: "b" }, { id: "J", job: "j", kind: "background", status: "waiting", ...j }, ...more].map((s) => JSON.stringify(s)).join()});`;
    /** How often the app was asked for one, which of them is on the screen, and whether the panel has a button for one. */
    const now = () => run(`if ($$("dialog[open]").length) return "a question"; return [calls.filter(([c]) => c === "open_here").length, $$(".term").findIndex((n) => n.checkVisibility()) + 1, $$("#side-here")[0].checkVisibility()]`);
    /** The user has looked at something else, and does this until they see what they want. For a moment after the panel has
     *  opened the cards take no click. */
    const comes = async (act, seen, why) => {
      const does = (act, seen, why) => until(async () => { await act(); assert.deepEqual(await now(), seen, why); });
      await does(() => click(".row:nth-child(1) .name"), [seen[0], 0, true], "that one can go on here too");
      await does(act, seen, why);
    };
    const card = () => click(".ask .btn.go"), row = () => click(".row:nth-child(2) .name");
    const key = async () => { await run(`$$(".ask .btn.go")[0].focus()`); await send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13 }); };
    const first = async (act) => { await until(async () => { await act(); assert.ok(await run(`return window.finish`), "the app was asked"); }); };
    await run(`replies.open_here = () => new Promise((done) => { window.finish = () => { finish = null; done(++made); }; }); ${board()}`);

    // Both clicks before the answer.
    await first(() => click(".ask .btn.go", 2));
    assert.deepEqual(await now(), [1, 0, false]);
    await run(`finish()`);
    await shows(now, [1, 1, false]);
    // The next one after it. The board does not know yet that the session has a terminal, so its buttons are all there.
    for (const [name, act] of Object.entries({ card, key, row })) await comes(act, [1, 1, false], name);

    // Once that has ended there is none to be shown, also when the page has heard of the end before it had the number.
    await run(`on["terminal-ended"]({ payload: 1 }); ${board()}`);
    await comes(row, [1, 0, true], "ended");
    await first(() => click("#side-here", 2));
    assert.deepEqual(await now(), [2, 0, false]);
    await run(`on["terminal-ended"]({ payload: 2 }); finish()`);
    await shows(now, [2, 2, false]);
    await comes(row, [2, 0, true], "ended at once");
    await first(() => click("#side-here"));
    await run(`finish()`);
    await shows(now, [3, 3, false]);
    // From then on the board knows better: after /clear another session has this terminal.
    await run(board({ terminal: 3 }) + board({}, { id: "N", terminal: 3 }));
    await comes(row, [3, 0, true], "the board has said what runs there");
  });

  await scene("the second half of a double click is for no button that has come under the pointer with the first", async () => {
    /** All that a button of the panel could have done by now. */
    const done = () => run(`await framed(); return [calls.filter(([c]) => ["open_here", "show", "stop", "terminal_close", "to_phone"].includes(c)).length, $$("dialog[open]").map((n) => n.id), $$("#side")[0].checkVisibility() && $$("#side-name")[0].textContent, Boolean($$("[data-wide]").length)]`);
    const comesUnder = (at, what) => until(async () => assert.ok(await run(`return document.elementFromPoint(${at}).closest("button") === $$(${JSON.stringify(what)})[0]`), `${what} is under the pointer`));
    const second = async (at, what) => {
      await comesUnder(at, what);
      const before = await done();
      await clickAt(at, 2);
      assert.deepEqual(await done(), before, what);
    };

    // The app has answered, and the board has said that an idle agent has the terminal, before the second half comes.
    const board = (j) => run(`push({ id: "K", terminal: 9 }, ${JSON.stringify({ id: "J", job: "j", ...j })})`);
    await run(`replies.open_here = () => new Promise((done) => { window.finish = () => done(++made); }); openedByApp(9)`);
    await board({ kind: "background" });
    await click(".row:nth-child(2) .name");
    await comesUnder(await middle("#side-here"), "#side-here");
    const here = await middle("#side-here");
    await clickAt(here);
    await run(`await asked("open_here"); finish()`);
    await board({ terminal: 1 });
    await second(here, "#side-phone");
    await clickAt(here);
    await question('Continue “J” on your phone?');
    await decide(false);

    // The first half has opened the panel. It comes to where the board was, in a narrow window and beside it in a wide one.
    const many = (one) => JSON.stringify(Array.from({ length: 16 }, (_, i) => ({ id: `n${i}`, ...one(i) })));
    await run(`for (let i = 0; i < 16; i++) openedByApp(10 + i); replies.past = async () => ${many((i) => ({ key: `past:claude:n${i}`, tool: "claude", sessionId: `p${i}`, name: `n${i}`, cwd: "/w/shop", at: 1 }))}`);
    const lists = [
      ["#board", many(() => ({ kind: "background", job: "j" })), ["#side-here", "#side-stop"]],
      ["#board", many(() => ({})), ["#side-show", "#side-here", "#side-stop"]],
      ["#board", many((i) => ({ terminal: 10 + i })), ["#side-phone", "#side-stop"]],
      ["#past", "[]", ["#side-here", "#side-close", "#side-wide"]],
    ];
    for (const width of [860, 1280]) for (const [list, all, heads] of lists) {
      await resize(width, 420);
      await run(`push(...${all}, { id: "K", terminal: 9 }); if ($$("${list}")[0].hidden) $$("#past-toggle")[0].click(); await till(() => $$("${list} .row").length >= 16)`);
      // In a wide window the one that closes the panel is beside the rows.
      for (const what of heads.filter((what) => what !== (width > 860 ? "#side-close" : "#side-wide"))) {
        // A place on it that a row can come to, and the user has scrolled until one is there. Only the lower half of some
        // is as low as the list, and only the left edge of others is not beside the rows. With another font, or a scrollbar
        // that takes room, no row may come to one of those: then the panel is opened without the pointer.
        const [at, row] = await run(`const open = async () => { $$("${list} .row .name")[0].click(); await till(() => $$("${what}")[0].checkVisibility()); await framed(); };
          await open();
          const { left, right, bottom } = $$("${what}")[0].getBoundingClientRect(), board = $$("#main")[0];
          $$("#side-close")[0].click(); await framed();
          for (let x = left + 6; x < right; x += 3) for (let top = 0; top < board.scrollHeight - board.clientHeight; top += 6) {
            board.scrollTop = top;
            const on = document.elementFromPoint(x, bottom - 8);
            if (on.closest(".row") && !on.closest("button:not(.name)")) return [[x, bottom - 8], true];
          }
          await open();
          return [[(left + right) / 2, bottom - 8], false]`);
        if (row) await clickAt(at);
        await second(at, what);
      }
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("the second half of a double click takes the keys from no terminal that has come with the first", async () => {
    await run(`push({ id: "J", job: "j", kind: "background" }); $$(".row .name")[0].click(); await till(() => $$("#side-here")[0].checkVisibility())`);
    const at = await middle("#side-here");
    await clickAt(at);
    await terminalHasKeys();
    await run(`push({ id: "J", job: "j", terminal: 1 }); await framed()`);
    await clickAt(at, 2);
    await run(`await framed()`);
    await press("x");
    assert.deepEqual((await called("terminal_type")).map(({ text }) => text), ["x"]);
    // A click of its own still leads to a button there.
    await click("#side-stop");
    await question("Stop “J”?");
    await decide(false);
  });

  await scene("stopping is never removing, and a terminal decides whose view it is", async () => {
    for (const [status, title] of [["unknown", "Stop “D”?"], ["blocked", "Remove “D” from the list?"]]) {
      await run(`push({ id: "D", job: "d", kind: "background", status: "${status}", pid: null }); $$(".row .end")[0].click()`);
      await question(title);
      await decide(true);
    }
    await shows(async () => (await called("stop")).map((c) => [c.remove, "since" in c]), [[false, false], [true, false]], "what the board stops need not be idle");
    // After /clear the terminal runs N, and O goes on in another window.
    await run(`push({ id: "O", job: "o" }); await bring(0); push({ id: "O" }, { id: "N", terminal: 1 }); await till(() => $$("#side-name")[0].textContent === "N"); $$("#side-stop")[0].click()`);
    await question("Stop “N”?");
    await decide(true);
    await shows(async () => (await called("stop")).map((c) => c.key), ["claude:D", "claude:D", "claude:N"]);
  });

  await scene("before an agent is stopped the page promises its conversation only where the app reads that tool's", async () => {
    await run(`paths.gemini = "/h/bin/gemini"`);
    for (const [lang, title, ...texts] of [
      ["en", (name) => `Stop “${name}”?`, "The conversation is kept and the tool can open it again. A step in progress is cut off.", "Past has no conversations of this tool. The tool itself may have kept this one. A step in progress is cut off."],
      ["zh", (name) => `停止「${name}」？`, "對話會保留，之後可以用該工具再次開啟。正在進行的步驟會中斷。", "「以前的對話」沒有這個工具的對話，但工具本身可能有保留。正在進行的步驟會中斷。"],
    ]) {
      await run(`settings.lang = "${lang}"; push({ id: "A" }, { id: "G", tool: "gemini" })`);
      for (const [i, name] of ["A", "G"].entries()) {
        await run(`$$(".row .end")[${i}].click()`);
        assert.equal((await question(title(name)))[0], texts[i]);
        await decide(false);
      }
    }
  });

  await scene("Option and a number types a character, and a reload is refused", async () => {
    await run(`push({ id: "A", job: "a" }); await bring(0)`);
    await terminalHasKeys();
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
    await run(`push({ id: "C", job: "c", tool: "codex" }); await bring(0); show(0, "${menu}"); await wait(50); ${codex(4)}; await wait(700)`);
    // The change and the click are one step in the page: on a slow computer a click from here comes when it can have been read.
    const asked = await run(`${another}; await wait(60); ${codex(4)}; const asked = $$(".ask .request")[0].textContent;
      $$(".ask .choice")[0].dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 })); return asked`);
    assert.match(asked, /git push --force/);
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
    await run(`push({ id: "p2", tool: "codex" })`);
    assert.equal((await called("past")).length, 1, "one that was open when the list came is no news");
    await run(`$$("#past .name")[0].click(); await wait(200)`);
    assert.deepEqual(await run(`return [$$(".turn").length, $$("#side-stop")[0].hidden, $$("#side-here")[0].textContent]`), [1, true, "Continue this conversation"]);
    await run(`$$("#side-here")[0].click(); await wait(200)`);
    assert.deepEqual((await called("open_here")).map((c) => c.what), [{ continue: { key: "past:claude:p1", account: null, shown: "" } }]);
    await run(`$$("#past .name")[1].click(); $$("#past .name")[0].click()`);
    assert.deepEqual(await run(`return [$$(".term")[0].checkVisibility(), $$("#side-here")[0].checkVisibility()]`), [true, false], "also before the board says that it is open");
  });

  await scene("a row of the conversations from before opens what is there now, not what was open when the row was first drawn", async () => {
    const head = () => run(`await wait(200); return [$$("#side-name")[0].textContent, $$("#side-state")[0].textContent, $$("#side-here")[0].checkVisibility() && $$("#side-here")[0].textContent]`);
    await run(`replies.past = async () => [{ key: "past:claude:p1", tool: "claude", sessionId: "p1", name: "First", cwd: "/w/shop", at: Date.now() }, { key: "past:claude:p2", tool: "claude", sessionId: "p2", name: "Second", cwd: "/w/shop", at: Date.now() - 1 }];
      replies.talk = async () => [[1, 1], [{ who: "you", text: "please", at: 1 }]];
      push({ id: "p1", name: "First" }); $$("#past-toggle")[0].click(); await till(() => $$("#past .name").length === 2)`);
    assert.deepEqual(await run(`return $$("#past .row .state").map((n) => n.textContent)`), ["open now", ""]);
    // The first one ends, and the second one is opened somewhere. The rows are the same ones as before.
    await run(`push({ id: "p2", name: "Second" }); await till(() => $$("#past .row .state")[1].textContent)`);
    assert.deepEqual(await run(`return $$("#past .row .state").map((n) => n.textContent)`), ["", "open now"]);
    await run(`$$("#past .name")[0].click()`);
    assert.deepEqual(await head(), ["First", "From before", "Continue this conversation"], "one that has ended since can go on");
    await run(`$$("#past .name")[1].click()`);
    assert.deepEqual(await head(), ["Second", "Idle", "Move here"], "one that was opened since is shown as it is now");
  });

  await scene("closing the window asks once and remembers", async () => {
    await run(`push({ id: "a" }); on["close-asked"]({ payload: "ask" }); await wait(50); $$("#closing [value=stay]")[0].click(); await asked("hide")`);
    assert.equal((await called("hide")).length, 1);
    assert.deepEqual(await called("set_settings"), [{ patch: { onClose: "stay" } }]);
    await run(`on["close-asked"]({ payload: "ask" }); await wait(50); $$("#closing [value='']")[0].click(); await wait(100)`);
    assert.equal((await called("hide")).length + (await called("quit")).length, 1, "Cancel does nothing");
  });

  await scene("the phone is a choice for each new agent", async () => {
    await run(`push({ id: "a" }); $$("[data-new]")[0].click(); await wait(50); $$("#folder")[0].value = "/w/shop"; $$("#phone")[0].click(); await wait(50)`);
    assert.match(await run(`return $$("#phone-hint")[0].textContent`), /stored on Anthropic's servers/);
    await run(`await start(); $$("[data-new]")[0].click(); await wait(50)`);
    assert.deepEqual((await called("open_here")).map((c) => c.what.new.phone), [true]);
    assert.equal(await run(`return $$("#phone")[0].checked`), false);
    assert.equal(await run(`$$(".tool input")[1].click(); await wait(50); return $$("#phone-check")[0].hidden`), true, "Codex has its own way");
  });

  await scene("with the switch for the phone on, the box starts ticked and says at once what leaves the computer", async () => {
    await run(`settings.phoneNew = true; paths.antigravity = "/h/bin/agy"; push({ id: "a" }); $$("[data-new]")[0].click(); await wait(50); $$("#folder")[0].value = "/w/shop"`);
    /** The box: is it there, is it ticked, can it be clicked. And what stands under it. */
    const box = () => run(`await wait(50); const [check, phone, hint] = ["#phone-check", "#phone", "#phone-hint"].map((what) => $$(what)[0]); return [check.checkVisibility(), phone.checked, !phone.disabled, hint.textContent]`);
    const [claude, antigravity, codex] = await run(`const { TEXT } = await import("/i18n.js"); return [TEXT.en.confirm.phone.claude, TEXT.en.confirm.phone.antigravity, TEXT.en.phoneCodex]`);
    const pick = (i) => run(`$$("#tools input")[${i}].click()`);
    assert.deepEqual(await box(), [true, true, true, claude], "without a click");
    await pick(1);
    assert.deepEqual(await box(), [false, true, true, codex]);
    await pick(2);
    assert.deepEqual(await box(), [true, true, true, antigravity], "each maker has its own words");
    /** Whether its words are as quiet as those under it. And what a screen reader says together with the box. */
    const heard = () => run(`const [check, phone, hint] = ["#phone-check", "#phone", "#phone-hint"].map((what) => $$(what)[0]); return [getComputedStyle(check).color === getComputedStyle(hint).color, document.getElementById(phone.getAttribute("aria-describedby"))?.textContent]`);
    assert.deepEqual(await heard(), [false, antigravity]);
    // In the user's own terminal app it starts without that.
    await click("#outside");
    const why = "Only for agents that open in this window.";
    assert.deepEqual(await box(), [true, false, false, why]);
    assert.deepEqual(await heard(), [true, why]);
    await click("#outside");
    assert.deepEqual(await box(), [true, true, true, antigravity]);
    await pick(0);
    await click("#phone");
    assert.deepEqual(await box(), [true, false, true, ""]);
    const starts = async (phone, why) => {
      await run(`calls.length = 0; await start()`);
      assert.deepEqual((await called("open_here")).map((c) => c.what.new.phone), [phone], why);
      await run(`$$("[data-new]")[0].click()`);
    };
    await starts(false, "it is off for this one");
    assert.deepEqual(await box(), [true, true, true, claude], "and only for this one");
    await starts(true);
    await pick(1);
    await starts(false, "Codex cannot, whatever the switch says");
    await run(`$$("#new-cancel")[0].click(); settings.phoneNew = false; push({ id: "a" }); $$("[data-new]")[0].click(); $$("#tools input")[0].click()`);
    assert.deepEqual(await box(), [true, false, true, ""]);
  });

  await scene("in every window the box for the phone, its words and Open are in sight when the dialog opens", async () => {
    /** Whether all of it can be seen: nothing cuts it off, and nothing lies over it. */
    const sees = `const sees = (node) => { const { left, right, top, bottom } = node.getBoundingClientRect(), [x, y] = [(left + right) / 2, (top + bottom) / 2];
      return [[left + 1, y], [right - 1, y], [x, top + 1], [x, bottom - 1]].every(([x, y]) => node.contains(document.elementFromPoint(x, y))); };`;
    for (const recent of [1, 6]) {
      await run(`localStorage.setItem("folders", JSON.stringify(Array.from({ length: ${recent} }, (_, i) => "/w/some-project-" + i))); localStorage.setItem("tool", "claude"); window.old = true`);
      await send("Page.reload");
      await until(async () => assert.ok(await run(`return !window.old && Boolean(window.on?.["quit-asked"])`)));
      await run(`madeAccounts = [{ id: "claude", tool: "claude", name: "", email: "me@example.com", plan: "", limits: [], chosen: true, signedIn: true, at: 1 }]`);
      for (const more of [[], ["antigravity", "grok", "gemini", "copilot", "cursor", "opencode"]]) for (const lang of ["en", "zh"]) for (const [width, height] of [[560, 420], [1000, 600], [1280, 820]]) for (const on of [true, false]) {
        const where = `${width}x${height} ${lang}, ${more.length + 2} tools, ${recent} folders, ${on}`;
        await resize(width, height);
        await run(`paths = Object.fromEntries(["claude", "codex", ...${JSON.stringify(more)}].map((id) => [id, "/h/bin/" + id])); settings.lang = "${lang}"; settings.phoneNew = ${on}; push({ id: "a" }); $$("[data-new]")[0].click()`);
        const words = await run(`const { TEXT } = await import("/i18n.js"); return TEXT["${lang}"].confirm.phone.claude`);
        const start = await run(`${sees} const parts = ["#phone-check", "#phone-hint", "#new-start", "#folder"].map((what) => $$(what)[0]); return [$$("#phone")[0].checked, parts[1].textContent, parts.filter((n) => n.textContent || n.value).map(sees), document.activeElement.id]`);
        assert.deepEqual(start, on ? [true, words, [true, true, true, true], "folder"] : [false, "", [true, true, true], "folder"], where);
        // The two parts look like one where nothing slides, and where it does, it goes on right behind the line.
        const [slides, apart, between, line] = await run(`const box = (what) => $$(what)[0].getBoundingClientRect(), upper = $$("#new-what")[0];
          return [upper.scrollHeight > upper.clientHeight, box("#phone-check").top - box("#outside-check").bottom, box("#outside-check").top - box("#first-row").bottom, [box("#new-foot").top - box("#new-what").bottom, parseFloat(getComputedStyle($$("#new-foot")[0]).borderTopWidth) > 0]]`);
        if (slides) assert.deepEqual(line, [0, true], where);
        else assert.deepEqual([Math.round(apart), line[1]], [Math.round(between), false], where);
        if (height > 600) { await click("#new-cancel"); continue; }
        // And what is above them can be reached, with the keyboard too: down to Open, and up to the tools. No further:
        // the next one would lead out of the page, into the toolbar of Chrome.
        const reached = [];
        for (const [to, modifiers] of [["new-start", 0], ["claude", 8]]) for (let i = 0; i < 40 && reached.at(-1)?.[0] !== to; i++) {
          await strike("Tab", 9, modifiers);
          reached.push(await run(`${sees} const node = document.activeElement; return [node.id || node.value || node.title, sees(node)]`));
        }
        for (let i = 0; i <= more.length; i++) {
          await run(`$$("#tools input:checked")[0].focus()`);
          await strike("ArrowDown", 40);
          reached.push(await run(`${sees} const node = document.activeElement; return [node.value, sees(node)]`));
        }
        const names = reached.map(([name]) => name);
        for (const name of ["first", "outside", "phone", "new-cancel", "new-start", "claude", "account", "folder", "codex", ...more]) assert.ok(names.includes(name), `${where}: ${name} is reached, ${names}`);
        assert.deepEqual(reached.filter(([, seen]) => !seen), [], `${where}: whatever has the focus is in sight`);
        await run(`$$("#tools input")[0].click()`);
        await click("#new-cancel");
      }
    }
    // Also when the window gets smaller, or the foot higher, while it is open.
    const inSight = (id, why) => until(async () => assert.deepEqual(await run(`${sees} return [document.activeElement.id, sees(document.activeElement)]`), [id, true], why));
    await resize(1280, 820);
    await run(`settings.phoneNew = false; push({ id: "a" }); $$("[data-new]")[0].click()`);
    await inSight("folder");
    await resize(560, 420);
    await inSight("folder", "in a window that has become smaller");
    await run(`const [upper, folder] = [$$("#new-what")[0], $$("#folder")[0]]; upper.scrollTop += folder.getBoundingClientRect().bottom + 8 - upper.getBoundingClientRect().bottom; await wait(50)`);
    await inSight("folder", "at the lower edge");
    await run(`$$("#phone")[0].click()`);
    await inSight("folder", "with the words for the phone under it");
    await click("#new-cancel");
    await run(`localStorage.removeItem("folders"); localStorage.removeItem("tool")`);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("the button that starts says what it starts", async () => {
    await run(`localStorage.removeItem("tool"); push({ id: "a" }); $$("[data-new]")[0].click()`);
    const button = () => run(`return $$("#new-start")[0].textContent`);
    const pick = (i) => run(`$$("#tools input").at(${i}).click()`);
    for (const [lang, open] of [["en", "Open"], ["zh", "開啟"]]) {
      await run(`settings.lang = "${lang}"; push({ id: "a" })`);
      for (const [i, name] of [[0, "Claude Code"], [1, "Codex"], [-1, "Terminal"], [0, "Claude Code"]]) {
        await pick(i);
        assert.equal(await button(), `${open} ${name}`);
      }
    }
    await run(`$$("#new-cancel")[0].click(); paths = {}; push({ id: "a" }); $$("[data-new]")[0].click()`);
    assert.deepEqual([await button(), await run(`const n = $$("#absent")[0]; return n.checkVisibility() && n.textContent`)], ["開啟 Terminal", "在這部電腦找不到任何 coding agent。安裝一個（例如 Claude Code 或 Codex）之後，它便會自動在這裏出現。"], "where no tool is installed, and that is said");
    await run(`$$("#new-cancel")[0].click(); for (const id of Object.keys(names)) delete names[id]; push({ id: "a" }); $$("[data-new]")[0].click()`);
    assert.deepEqual([await button(), await run(`return [$$("#tools label").length, $$("#absent")[0].textContent]`)], ["開啟 Terminal", [1, ""]], "where the app does not know yet what is installed");
  });

  await scene("in a low window what a person can do without gives way in the dialog", async () => {
    await run(`localStorage.removeItem("tool"); push({ id: "a" }); $$("[data-new]")[0].click()`);
    /** Whether a list of the tools that are not here, the words about the settings and those about the phone can be seen. The
     *  list is in Settings, and never here. */
    const words = () => run(`await wait(50); return ["#absent", "#launch-hint", "#phone-hint"].map((what) => { const node = $$(what)[0]; return node.checkVisibility() && Boolean(node.textContent); })`);
    for (const [height, enough] of [[820, true], [420, false], [820, true]]) {
      await resize(560, height);
      await run(`$$("#tools input")[0].click(); $$("#phone")[0].checked || $$("#phone")[0].click()`);
      assert.deepEqual(await words(), [false, enough, true], `Claude Code on the phone, ${height}`);
      await run(`$$("#phone")[0].click()`);
      assert.deepEqual(await words(), [false, true, false], `without the phone nothing else is under the box, ${height}`);
      await run(`$$("#tools input")[1].click()`);
      assert.deepEqual(await words(), [false, enough, true], `Codex, ${height}`);
      await run(`$$("#tools input").at(-1).click()`);
      assert.deepEqual(await words(), [false, true, false], `a plain terminal, ${height}`);
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("the dialog says that it goes on under its edge, also when the window changes while it is open", async () => {
    await resize(1280, 820);
    // `hidden` stops the redraw of every second, which would only be late with the line.
    await run(`push({ id: "a" }); $$("[data-new]")[0].click(); Object.defineProperty(document, "hidden", { value: true, configurable: true })`);
    /** Whether something is out of sight there, and whether a line says so. */
    const edge = (expected, why) => until(async () => assert.deepEqual(await run(`const upper = $$("#new-what")[0]; return [upper.scrollHeight > upper.clientHeight, parseFloat(getComputedStyle($$("#new-foot")[0]).borderTopWidth) > 0]`), expected, why));
    await edge([false, false], "all of it has room");
    await resize(560, 420);
    await edge([true, true], "lower");
    await resize(1280, 820);
    await edge([false, false], "and high again");
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("the dialog opens at the same place each time, wherever it was left", async () => {
    await resize(560, 420);
    await run(`paths = Object.fromEntries(Object.keys(names).map((id) => [id, "/h/bin/" + id]))`);
    const opens = () => run(`push({ id: "a" }); $$("[data-new]")[0].click(); await wait(50); return $$("#new-what")[0].scrollTop`);
    const first = await opens();
    // The tools are above the field, so the less it goes down the more of them can be seen.
    const under = await run(`return $$("#new-what")[0].getBoundingClientRect().bottom - $$("#folder")[0].getBoundingClientRect().bottom`);
    assert.ok(first > 0 && under >= 0 && under < 12, `no further down than the field for the folder needs: ${first}, ${under}`);
    const further = await run(`const upper = $$("#new-what")[0]; upper.scrollTop = upper.scrollHeight; await wait(50); return upper.scrollTop`);
    assert.ok(further > first, `it goes on: ${first}, ${further}`);
    await click("#new-cancel");
    assert.equal(await opens(), first);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("whoever switches the phone on can read first what leaves the computer", async () => {
    await run(`push(); on["settings-asked"]({ payload: "phone" }); await wait(50); window.first = $$("#settings-body [role=switch]")[0]`);
    const words = await run(`const { TEXT } = await import("/i18n.js"); return TEXT.en.confirm.phone`);
    const said = await run(`return $$("#settings-body")[0].textContent`);
    for (const part of [words.claude, words.antigravity, words.copilot, "Claude Code", "Antigravity", "GitHub Copilot", "no server", "no port"]) assert.ok(said.includes(part), part);
    const knob = () => run(`await wait(50); const all = $$("#settings-body [role=switch]"); return [all.length, all[0] === first, first.getAttribute("aria-label"), first.getAttribute("aria-checked"), document.activeElement === first]`);
    const name = "Connect every new agent to the phone";
    assert.deepEqual(await knob(), [1, true, name, "false", false]);
    assert.equal(await run(`return first.closest(".pref").querySelector("b").textContent`), name);
    assert.ok(await run(`return $$("#settings-body .pref").at(-1).contains(first)`), "it stands under what it does");
    await run(`first.focus()`);
    for (const on of [true, false]) {
      await send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13 });
      assert.deepEqual((await called("set_settings")).at(-1), { patch: { phoneNew: on } });
      assert.deepEqual(await knob(), [1, true, name, String(on), true]);
    }
  });

  await scene("every tool says whether it was found, where, and what can be done with it", async () => {
    const long = `/w/${"a-folder-with-a-long-name/".repeat(9)}gemini`;
    await run(`paths.gemini = "${long}"; names.gemini = "<b>Gemini</b>"; names.aider = "<i>Aider</i>"; push(); on["settings-asked"]({ payload: "agents" })`);
    const list = () => run(`await wait(50); return $$("#settings-body .pref").map((r) => [r.querySelector("b").textContent, ...[...r.querySelectorAll("p")].map((p) => p.textContent)])`);
    const full = "State, questions, conversation and use.", missing = "Not found. Install it and it appears here, at the latest when Bellboard is opened again.";
    const basic = "Shows that it is open, where and since when. In a Bellboard terminal it also shows working, waiting and done when the tool reports them.";
    const [claude, codex, gemini, antigravity] = [["Claude Code", full, "Found ~/bin/claude"], ["Codex", full, "Found ~/bin/codex"], ["<b>Gemini</b>", basic, `Found ${long}`], ["Antigravity", full, missing]];
    /** All that Bellboard cannot read in full and that are not here, in one row. */
    const others = (names) => ["Other tools Bellboard knows", names, basic, "Not found. Install one and it appears here, at the latest when Bellboard is opened again."];
    const rest = others("Grok Build, GitHub Copilot, Cursor, Muse Code, OpenCode, Qwen Code, Kimi Code, OpenClaw, Amp, Droid, Kiro, Crush, Goose and <i>Aider</i>");
    assert.deepEqual(await list(), [claude, codex, gemini, antigravity, rest], "those that are found come first");
    assert.deepEqual(await run(`return $$("#settings-body .path").map((n) => n.title)`), ["/h/bin/claude", "/h/bin/codex", long, "", ""], "in full");
    assert.equal(await run(`return $$("#settings-body .section > p").map((n) => n.textContent).join()`), "Sign in runs the tool's own command for that in a Bellboard terminal. Passwords and keys that you type go to that tool only. Bellboard neither reads nor keeps them.,Dots (OpenAI), the Muse app (Meta) and Claude Duet (Anthropic) work on their makers' computers. Nothing on this computer says what they are doing and nothing here can stop them, so Bellboard does not show them. A Claude Code or Codex session that one of them starts on this computer appears on the board like any other.");
    for (const width of [560, 760, 1280]) {
      await resize(width, 420);
      const wide = await run(`await wait(20); const body = $$("#settings-body")[0], card = $$("#settings-body .rows")[0].getBoundingClientRect();
        return [body.scrollWidth - body.clientWidth, $$("#settings-body .pref *").filter((n) => n.getBoundingClientRect().right > card.right).length]`);
      assert.deepEqual(wide, [0, 0], `${width}: a long path makes nothing wider`);
    }
    await send("Emulation.clearDeviceMetricsOverride");
    await run(`window.before = $$("#settings-body .pref"); window.changes = 0; new MutationObserver((all) => { changes += all.length; }).observe($$("#settings-body")[0], { subtree: true, childList: true, characterData: true, attributes: true }); push(); push()`);
    assert.equal(await run(`await wait(50); return changes`), 0, "a look of the board that brings nothing new changes nothing");
    await run(`paths.grok = "/h/bin/grok"; push()`);
    const grok = ["Grok Build", basic, "Found ~/bin/grok"];
    assert.deepEqual(await list(), [claude, codex, grok, gemini, antigravity, others(rest[1].replace("Grok Build, ", ""))], "one that was installed in the meantime");
    assert.deepEqual(await run(`return $$("#settings-body .pref").map((n) => before.includes(n))`), [true, true, false, true, true, true], "the others in place");
    // One is no list, and none is no row.
    await run(`for (const id in names) if (id !== "amp") paths[id] = "/h/bin/" + id; push()`);
    assert.deepEqual((await list()).slice(-2), [["<i>Aider</i>", basic, "Found ~/bin/aider"], others("Amp")]);
    await run(`paths.amp = "/h/bin/amp"; push()`);
    assert.deepEqual((await list()).map(([, , found]) => found), table.map(([id]) => `Found ~/bin/${id}`), "all in the order of the table");
    await run(`paths = {}; settings.lang = "zh"; push()`);
    const none = await list();
    assert.deepEqual(none.map(([name]) => name), ["Claude Code", "Codex", "Antigravity", "Bellboard 認識的其他工具"]);
    assert.equal(none[3][1], "Grok Build、<b>Gemini</b>、GitHub Copilot、Cursor、Muse Code、OpenCode、Qwen Code、Kimi Code、OpenClaw、Amp、Droid、Kiro、Crush、Goose 和 <i>Aider</i>");
  });

  await scene("the phone command of Copilot is typed, and only the user presses Enter", async () => {
    await run(`paths.copilot = "/h/bin/copilot"; window.copilot = (more) => push({ id: "C", tool: "copilot", key: "copilot:9-1", sessionId: null, status: "open", terminal: 1, ...more });
      openedByApp(1, "copilot"); copilot(); await wait(50); $$(".row .name")[0].click(); await till(() => $$("#side-phone")[0].checkVisibility()); calls.length = 0; $$("#side-phone")[0].click(); await till(() => $$("#confirm")[0].open)`);
    assert.match(await run(`return $$("#confirm-text")[0].textContent`), /sent to GitHub.*make sure that its input line is empty.*types \/remote on there, and you press Enter/);
    await run(`show(0, "\\u001b[2J\\u001b[H❯ /remote on"); $$("#confirm-yes")[0].click(); await wait(300)`);
    assert.deepEqual((await called("to_phone")).map((c) => c.step), ["type"], "also where it could see that the command stands alone");
    await until(async () => assert.ok(await run(`return Boolean(document.activeElement.closest(".term"))`), "the keys are there, for Enter"));
    for (const status of ["waiting", "busy"]) assert.equal(await run(`copilot({ status: "${status}" }); await wait(50); return $$("#side-phone")[0].checkVisibility()`), false, status);
    // Such a one of a tool that is read is known to be busy with something, or to be quiet.
    assert.equal(await run(`push({ id: "A", terminal: 1, status: "open" }); await wait(50); return $$("#side-phone")[0].checkVisibility()`), false);
    const hint = () => run(`await wait(50); return [$$("#phone-check")[0].hidden, $$("#phone-hint")[0].textContent]`);
    await run(`$$("[data-new]").find((n) => n.checkVisibility()).click(); await wait(50); $$("#tools input[value=copilot]")[0].click()`);
    assert.deepEqual(await hint(), [true, "Once it is open, the phone button above its terminal connects it to your phone."]);
  });

  await scene("a tool is signed in to with its own command, in a terminal here", async () => {
    await run(`paths.muse = "/h/bin/muse"; paths.aider = "/h/bin/aider"; push(); on["settings-asked"]({ payload: "agents" }); await wait(50)`);
    const buttons = () => run(`return $$("#settings-body .pref").map((r) => [r.querySelector("b").textContent, ...[...r.querySelectorAll("button")].filter((b) => b.checkVisibility()).map((b) => b.title || b.textContent)])`);
    const runs = (command) => `Runs “${command}” in a Bellboard terminal`;
    assert.deepEqual((await buttons()).slice(0, 5), [["Claude Code", runs("claude auth login")], ["Codex", runs("codex login")], ["Muse Code", runs("muse")], ["Aider"], ["Antigravity"]], "not where nobody knows how, and not for one that is not here");
    // With two accounts it says for which one that is.
    await run(`window.madeAccounts = [["", false], ["work", true]].map(([name, chosen]) => ({ id: "codex@" + name, tool: "codex", name, chosen, email: "", plan: "", limits: [], signedIn: name ? false : true })); push(); await wait(50)`);
    assert.equal((await buttons())[1][1], runs("codex login · work"));
    await run(`calls.length = 0; $$("#settings-body .pref button")[2].click()`);
    await until(async () => assert.deepEqual((await called("open_here")).map(({ what }) => what), [{ signIn: { tool: "codex", account: "work" } }]));
    await until(async () => assert.deepEqual(await run(`return [$$("#settings")[0].hidden, $$("#side-name")[0].textContent, $$("#side-tool")[0].textContent, $$(".term").filter((n) => n.checkVisibility()).length]`), [true, "codex login", "Terminal", 1]));
    // What is typed there goes to the tool alone: the page has no line of its own for it.
    await run(`push(plain(1, { name: "codex login", cwd: "/h" })); await wait(50)`);
    assert.deepEqual(await run(`return [$$("#say-text").filter((n) => n.checkVisibility()).length, $$("#side-phone")[0].checkVisibility()]`), [0, false]);
    // From the account that is signed out, too.
    await run(`on["settings-asked"]({ payload: "accounts" }); await wait(50); calls.length = 0; $$("#settings-body .account button").find((b) => b.checkVisibility()).click()`);
    await until(async () => assert.deepEqual((await called("open_here")).map(({ what }) => what), [{ signIn: { tool: "codex", account: "work" } }]));
    // It cannot start: Settings are there again, with the reason.
    await run(`replies.open_here = () => Promise.reject("notInstalled"); on["settings-asked"]({ payload: "agents" }); await wait(50); $$("#settings-body .pref button")[0].click()`);
    await until(async () => assert.deepEqual(await run(`return [$$("#settings")[0].hidden, $$("#notice")[0].textContent]`), [false, "Claude Code: This tool was not found on this computer."]));
  });

  await scene("a conversation of the Codex app can be read, and nothing else", async () => {
    await run(`replies.talk = async ({ key }) => [[1, 1], [{ who: "you", text: "of " + key, at: 1 }]];
      push({ id: "A", tool: "codex", key: "codex:desktop-A", kind: "desktop", pid: null, status: "busy" }, { id: "B", tool: "codex", key: "codex:9-1" }); await wait(50)`);
    const rows = () => run(`return $$(".row").map((r) => [...r.querySelectorAll(".tag, button")].filter((n) => n.checkVisibility()).map((n) => n.textContent))`);
    const [inApp, own] = await rows();
    assert.deepEqual([inApp.includes("Codex app"), inApp.includes("Stop"), own.includes("Codex app"), own.includes("Stop")], [true, false, false, true]);
    await run(`$$(".row .name")[0].click()`);
    await until(async () => assert.match(await run(`return $$("#talk")[0].textContent`), /of codex:desktop-A/));
    assert.ok((await rows())[0].includes("Codex app"), "also beside the open one, where a row has less room");
    assert.equal(await run(`return $$("#side-tool")[0].textContent`), "Codex app");
    const side = () => run(`return [...["side-stop", "side-here", "side-show", "side-phone"].map((id) => $$("#" + id)[0].checkVisibility()), $$("#say-text, #say-send").filter((n) => n.checkVisibility()).length, $$("#say-note")[0].textContent]`);
    assert.deepEqual(await side(), [false, false, false, false, 0, "This conversation is in the Codex app. It can only be read here: answer or stop it in the Codex app."]);
    await run(`$$(".row .name")[1].click(); await wait(50)`);
    assert.deepEqual([(await side()).slice(0, 3), (await side())[4]], [[true, true, true], 2], "one in a terminal is as before");
  });

  await scene("the user adds an agent of their own, and takes it away again", async () => {
    await run(`push(); on["settings-asked"]({ payload: "agents" }); await wait(50); calls.length = 0; replies.own_add = () => Promise.reject(window.why); $$("#own-add")[0].click(); await wait(50)`);
    assert.deepEqual(await run(`return [$$("#own")[0].open, document.activeElement.id]`), [true, "own-name"]);
    const fill = (name, program, login) => run(`for (const [id, text] of ${JSON.stringify([["name", name], ["program", program], ["login", login]])}) { const field = $$("#own-" + id)[0]; field.value = text; field.dispatchEvent(new Event("input", { bubbles: true })); }`);
    const refused = async (why, field, words) => {
      await run(`window.why = "${why}"; $$("#own-save")[0].click()`);
      await until(async () => assert.deepEqual(await run(`return [document.activeElement.id, $$("#own .error").map((n) => n.textContent).join(""), $$("#own [aria-invalid=true]").map((n) => n.id).join()]`), [field, words, why === "tooMany" ? "" : field]));
    };
    await fill("<b>Writer</b>", " bb-writer ", "auth login");
    await refused("notInstalled", "own-program", "This command was not found on this computer. Install it first, and check the spelling.");
    await refused("badLogin", "own-login", "Use only letters, digits, - and _, for example login or auth login.");
    await refused("tooMany", "own-name", "The list is full. Remove one first.");
    await fill("<b>Writer</b>", "bb-writer", "auth login");
    assert.equal(await run(`return $$("#own .error").map((n) => n.textContent).join("")`), "", "it is over once they go on typing");
    await run(`replies.own_add = async () => null; calls.length = 0; $$("#own-save")[0].click(); await till(() => !$$("#own")[0].open)`);
    assert.deepEqual(await called("own_add"), [{ own: { name: "<b>Writer</b>", program: "bb-writer", login: "auth login" } }]);

    // It is a tool like the others then, also in the dialog for a new agent, and has a row while its program is away.
    await run(`own = [{ ...tool("bb-writer"), id: "bb-writer", name: "<b>Writer</b>", installed: true, path: "/h/bin/bb-writer", login: "bb-writer auth login", own: true }]; push(); await wait(50)`);
    const row = () => run(`const r = $$("#settings-body .pref").find((r) => r.querySelector("b").textContent === "<b>Writer</b>"); return r && [r.querySelector("p:last-child").textContent, ...[...r.querySelectorAll("button")].filter((b) => b.checkVisibility()).map((b) => b.getAttribute("aria-label"))]`);
    assert.deepEqual(await row(), ["Found ~/bin/bb-writer", "Sign in to <b>Writer</b>", "Remove <b>Writer</b>"]);
    await run(`own[0] = { ...own[0], installed: false, path: null }; push(); await wait(50)`);
    assert.deepEqual(await row(), ["Not found. Install it and it appears here, at the latest when Bellboard is opened again.", "Remove <b>Writer</b>"]);
    for (const [width, height] of [[560, 420], [1280, 820]]) {
      await resize(width, height);
      assert.deepEqual(await run(`await wait(20); const body = $$("#settings-body")[0]; return body.scrollWidth - body.clientWidth`), 0, `${width}`);
    }
    await send("Emulation.clearDeviceMetricsOverride");

    await run(`calls.length = 0; replies.own_remove = () => Promise.reject("ownOpen"); $$("#settings-body [aria-label='Remove <b>Writer</b>']")[0].click(); await till(() => $$("#confirm")[0].open)`);
    assert.deepEqual(await run(`return [$$("#confirm-h")[0].textContent, $$("#confirm-text")[0].textContent]`), ["Take <b>Writer</b> off the list?", "Bellboard no longer looks for “bb-writer” or shows it. The program and its data stay as they are, and you can add it again at any time."]);
    await run(`$$("#confirm-yes")[0].click()`);
    await until(async () => assert.deepEqual([await called("own_remove"), await run(`return $$("#notice")[0].textContent`)], [[{ program: "bb-writer" }], "<b>Writer</b>: It is still running. Stop it first, then remove it."]));
    await run(`own = []; push(); await wait(50)`);
    assert.equal(await row(), undefined);
  });

  await scene("the phone command is sent only when it stands alone", async () => {
    /** The page looks for about two seconds, and longer on a slow computer. */
    const turnOn = async (line, steps) => {
      await run(`calls.length = 0; push({ id: "A", terminal: 1 }); replies.to_phone = async ({ step }) => { if (step === "type") show(0, "\\u001b[2J\\u001b[H> old\\n${line}/remote-control"); }; await wait(50); $$("#side-phone")[0].click(); await wait(50); $$("#confirm-yes")[0].click()`);
      await until(async () => assert.deepEqual((await called("to_phone")).map((c) => c.step), steps));
    };
    await run(`push({ id: "A", job: "a" }); await bring(0)`);
    await turnOn("❯ delete the old", ["type", "undo"]);
    await until(async () => assert.match(await run(`return $$("#side-error")[0].textContent`), /nothing was sent/));
    await turnOn("❯ ", ["type", "enter"]);
  });

  await scene("a newer version is one click, and asks first when agents would end", async () => {
    const button = `$$("#update")[0]`;
    const marked = () => run(`return $$(".marked").map((n) => [n.id || n.dataset.key, n.title.split("\\n")[0]])`);
    const asks = "Update to 9.9.9 and close every terminal here?";
    await run(`push(); on["settings-asked"]({ payload: "about" })`);
    await until(async () => assert.match(await run(`return $$("#settings-body")[0].textContent`), /Bellboard 1\.2\.3.*No newer version is known/));
    assert.equal(await run(`return ${button}.hidden`), true);
    assert.deepEqual(await marked(), []);
    await run(`on.newer({ payload: { version: "9.9.9", notes: "<b>news</b>", percent: null } }); calls.length = 0`);
    await shows(marked, [["open-settings", "Update to 9.9.9"], ["about", "Update to 9.9.9"]], "the way to it is marked");
    await shows(() => run(`return [${button}.hidden, ${button}.textContent, ${button}.title]`), [false, "Update to 9.9.9", "<b>news</b>"]);
    await click("#update");
    await shows(() => called("update_now"), [{ end: false }], "nothing runs here, so one click is enough");
    await run(`on.newer({ payload: { version: "9.9.9", notes: "", percent: 40 } })`);
    await shows(() => run(`return [${button}.disabled, ${button}.textContent]`), [true, "Downloading 40%"]);
    await run(`${button}.click()`);
    assert.equal((await called("update_now")).length, 1, "not twice");
    await run(`on.newer({ payload: { version: "9.9.9", notes: "", percent: null } }); let more = 1; replies.update_now = ({ end }) => Promise.reject(end && more-- < 1 ? "updateWrong" : "agentsRun"); calls.length = 0`);
    await shows(() => run(`return ${button}.disabled`), false);
    await click("#update");
    await question(asks);
    assert.deepEqual(await called("update_now"), [{ end: false }], "it waits for the answer");
    await decide(false);
    assert.deepEqual(await called("update_now"), [{ end: false }], "Cancel means no");
    await run(`$$("#settings-done")[0].click(); on["update-asked"]({})`);
    await question(asks);
    assert.equal(await run(`return $$("#update")[0].checkVisibility()`), true, "from the icon's menu too, it is seen how far it is");
    await decide(true);
    await question(asks);
    assert.deepEqual(await called("update_now"), [{ end: false }, { end: false }, { end: true }]);
    await decide(true);
    await shows(async () => (await called("update_now")).slice(3), [{ end: true }], "asked again: another agent was started in the meantime");
    await until(async () => assert.match(await run(`return $$("#notice")[0].textContent`), /signature/));
  });

  // Two accounts of one tool and one of another.
  const accounts = `window.limit = (minutes, percent) => ({ minutes, percent, resetsAt: Date.now() / 1000 + 4000 });
    const A = (id, chosen, more) => ({ id, tool: id.split("@")[0], name: id.split("@")[1] ?? "", chosen, signedIn: true, plan: "max", email: "", limits: [], at: Date.now(), ...more });
    window.madeAccounts = [A("claude", true, { limits: [limit(300, 42.6), limit(10080, 91)] }), A("claude@work", false, { email: "<b>me@example.com</b>" }), A("codex", true, { limits: [limit(10080, 14)] })];`;

  const settingsAt = () => run(`await wait(50); return [!$$("#settings")[0].hidden, $$("#settings-nav [aria-current=true]").map((n) => n.dataset.key).join()]`);

  await scene("the bar has the counts, the use of the accounts, and two buttons", async () => {
    const usage = () => run(`await wait(50); return $$("#usage .meter").map((m) => [m.textContent, m.dataset.level])`);
    /** Whether the bar leads to the use of the plans, and the word that stands there where no account does. */
    const door = () => run(`await wait(50); return [!$$("#usage")[0].hidden, $$("#usage .door").map((n) => n.textContent).join()]`);
    assert.deepEqual(await run(`push(); await wait(50); return [...$$(".bar")[0].children].map((n) => n.id || (n.matches("[data-new]") ? "new" : n.outerHTML))`), ["counts", "in-line", "usage", "new", "open-settings"]);
    assert.equal(await run(`return $$("#in-line")[0].hidden`), true, "nobody waits");
    assert.equal(await run(`return $$("#usage")[0].hidden`), true, "nothing is known");
    await run(`${accounts} push()`);
    assert.deepEqual(await usage(), [["Claude91% used", "full"], ["Codex14% used", "fine"]], "every account that has a limit, the fullest first: one without limits has nothing to show");
    await run(`settings.showUse = "limit"; push()`);
    assert.deepEqual(await usage(), [["Claude91% used", "full"]], "where the user wants only those near a limit, one with room to spare is not there");
    await run(`madeAccounts[1].limits = [limit(300, 75), limit(10080, 20)]; push()`);
    assert.deepEqual(await usage(), [["Claude91% used", "full"], ["Claude · work75% used", "high"]], "also one that new agents do not use, by its fullest limit");
    await run(`settings.showUse = "all"; push()`);
    assert.deepEqual(await usage(), [["Claude91% used", "full"], ["Claude · work75% used", "high"], ["Codex14% used", "fine"]]);
    await run(`settings.showUse = "off"; push()`);
    assert.deepEqual([await usage(), await door()], [[], [true, "Use"]], "and none: a word alone leads to all of them");
    await run(`settings.showUse = "limit"; madeAccounts[0].limits = [limit(300, 70)]; madeAccounts[1].limits = [limit(300, 20)]; push()`);
    assert.deepEqual([await usage(), await door()], [[], [true, "Use"]], "while no account is near a limit the bar says nothing of them");
    await run(`madeAccounts[0].limits = [limit(300, 70.5)]; push()`);
    assert.deepEqual([await usage(), await door()], [[["Claude71% used", "high"]], [true, ""]], "it is there from where its bar changes colour");
    assert.deepEqual(await run(`const use = $$("#usage")[0]; return [use.title.split("\\n"), use.getAttribute("aria-haspopup")]`), [["Show how much of each plan is used", "Claude 71% used"], "dialog"]);
    // One that nobody could read since this morning is not shown like one of now.
    const old = () => run(`await wait(50); return [$$("#usage .meter")[0].classList.contains("old"), $$("#usage")[0].title.split("\\n")[1]]`);
    await run(`madeAccounts[0].at = Date.now() - 3 * 3600_000; push()`);
    assert.deepEqual(await old(), [true, "Claude 71% used, as of 3 h 0 min ago"]);
    await run(`madeAccounts[0].at = Date.now(); push()`);
    assert.deepEqual(await old(), [false, "Claude 71% used"]);
    await click("#usage");
    await shows(() => run(`return [$$("#use")[0].open, $$("#use-h")[0].textContent, $$("#settings")[0].hidden]`), [true, "Plan use", true], "a click shows the use, and Settings stays closed");
    await strike("Escape", 27);
    await shows(() => run(`return [$$("#use")[0].open, document.activeElement.id]`), [false, "usage"], "and the keys are back on it");
  });

  await scene("the use of the plans has a place of its own: every limit of every account, how much of its time has passed, and how it runs", async () => {
    // Five hours with an hour and a half to go, a week with three days to go, one that is used up, and one whose time
    // nobody knows. Each has a little more time than that, so that the scene can take a while.
    await run(`${accounts} const of = (minutes, percent, left, more) => ({ minutes, percent, resetsAt: left === null ? null : Date.now() / 1000 + left, ...more });
      madeAccounts[0].limits = [of(300, 42.6, 5445), of(10080, 91, 262800)];
      madeAccounts[1] = { ...madeAccounts[1], plan: "<img src=x onerror=window.hacked=1>", limits: [of(300, 100, 3645)] };
      madeAccounts[2].limits = [of(10080, 14, null, { models: "GPT" })]; madeAccounts[2].at = Date.now() - 125000; push()`);
    await click("#usage");
    /** Each account: its name, its plan, what stands beside the name, and each limit with its name, its number, how wide
     *  its bar is, where the line of the time is, its colour, and its two sentences. Without the times of day, which are
     *  another every time. */
    const use = () => run(`return $$("#use")[0].open ? $$("#use-body .use-account").map((one) => [...[...one.querySelector(".line").children].map((n) => (n.hidden ? null : n.textContent)),
      [...one.querySelectorAll(".use-limit")].map((l) => { const [name, percent, bar, again, runs] = l.children;
        return [name.textContent, percent.textContent, bar.firstChild.style.width, bar.lastChild.hidden ? null : Math.round(parseFloat(bar.lastChild.style.left)), l.dataset.level, again.hidden ? null : again.textContent.replace(/Resets .*?, in/, "Resets …, in"), runs.hidden ? null : runs.textContent.replace(/by .*?, before/, "by …, before"), runs.classList.contains("ahead")]; }),
      [...one.querySelectorAll(":scope > p")].filter((n) => !n.hidden && n.textContent).map((n) => n.textContent.replace(/of \\d+ s ago/, "of … s ago"))]) : null`);
    await shows(use, [
      ["Claude Code · usual account", "max", "New agents use this", [
        ["5-hour limit", "43% used", "42.6%", 70, "fine", "57% left. Resets …, in 1 h 30 min. 70% of its time has passed.", "At this pace it lasts until it resets.", false],
        ["7-day limit", "91% used", "91%", 57, "full", "9% left. Resets …, in 3 d. 57% of its time has passed.", "At this pace it is used up by …, before it resets.", true],
      ], ["as of … s ago"]],
      ["Claude Code · work", "<img src=x onerror=window.hacked=1>", null, [["5-hour limit", "100% used", "100%", 80, "full", "0% left. Resets …, in 1 h 0 min. 80% of its time has passed.", "This limit is used up.", true]], ["as of … s ago"]],
      ["Codex · usual account", "max", null, [["GPT · 7-day limit", "14% used", "14%", null, "fine", "86% left.", null, false]], ["as of 2 min ago"]],
    ]);
    assert.deepEqual(await run(`return [$$("#use img").length, window.hacked ?? 0, $$("#use-about")[0].textContent, $$("#use-mark")[0].checkVisibility(), $$("#use-body .use-bar").map((bar) => bar.getAttribute("aria-label"))]`),
      [0, 0, "How much of each plan is used, as its tool last said.", true, ["43% used", "91% used", "100% used", "14% used"]], "a plan is text, and each bar has words for who cannot see it");
    // It follows the board while it is open.
    await run(`madeAccounts[0].limits[0].percent = 55; push()`);
    await shows(async () => (await use())[0][3][0].slice(1, 3), ["55% used", "55%"]);
    // What was read three days ago says what was used then, and nothing about how a limit runs now: of the four days
    // of the week that have passed, three came after it, and the five hours had not begun. A fifth of the week in
    // its first day would be all of it in five, if anybody knew that it went on like that.
    await run(`madeAccounts[0].at = Date.now() - 3 * 86400000; madeAccounts[0].limits[1].percent = 20; push()`);
    await shows(async () => (await use())[0].slice(3), [[
      ["5-hour limit", "55% used", "55%", null, "fine", "45% left. Resets …, in 1 h 30 min.", null, false],
      ["7-day limit", "20% used", "20%", 57, "fine", "80% left. Resets …, in 3 d. 57% of its time has passed.", null, false],
    ], ["as of 3 d ago"]]);
    await run(`madeAccounts[0].at = Date.now(); madeAccounts[0].limits[1].percent = 91; push()`);
    await shows(async () => (await use())[0][3][1][6], "At this pace it is used up by …, before it resets.");
    // Asked again from here, and then nobody is asked twice at once.
    await run(`replies.ask_accounts = () => new Promise((done) => { window.answered = done; }); calls.length = 0`);
    await click("#use-again");
    await shows(() => run(`const again = $$("#use-again")[0]; return [again.textContent, again.getAttribute("aria-disabled")]`), ["Looking…", "true"]);
    await click("#use-again");
    assert.equal((await called("ask_accounts")).length, 1);
    await run(`answered()`);
    await shows(() => run(`const again = $$("#use-again")[0]; return [again.textContent, again.getAttribute("aria-disabled")]`), ["Look again", "false"]);
    // Where nothing is asked, there is no button for that, and the account says why it has no number.
    await run(`settings.usage = false; madeAccounts[2].limits = []; push()`);
    await shows(async () => [await run(`return $$("#use-again")[0].hidden`), (await use())[2].slice(3)], [true, [[], ["Not asked: that is turned off under What Bellboard may call."]]]);
    await run(`settings.usage = true; settings.lang = "zh"; push()`);
    await shows(async () => [await run(`return [$$("#use-h")[0].textContent, $$("#use-accounts")[0].textContent]`), (await use())[0][3][0][0]], [["計劃用量", "管理帳戶"], "5 小時限額"]);
    await run(`settings.lang = "en"; push()`);
    // The accounts themselves are in Settings.
    await click("#use-accounts");
    await shows(async () => [await use(), await settingsAt()], [null, [true, "accounts"]]);
    await run(`$$("#settings-done")[0].click()`);
  });

  await scene("an account of cswap is shown with its use, and is not offered for an agent that opens here", async () => {
    await run(`${accounts} madeAccounts.splice(2, 0, A("claude@cswap-1", false, { watched: true, email: "me_work.example", limits: [limit(10080, 2), { ...limit(10080, 77), models: "Fable" }] }));
      push({ id: "A", account: "cswap-1" }); on["settings-asked"]({ payload: "accounts" })`);
    /** Each account of Claude Code in Settings: its name, whether it can be chosen, its e-mail, its limits, and what is said below. */
    const all = () => run(`return $$("#settings-body .rows")[0].children.length ? [...$$("#settings-body .rows")[0].children].map((n) => [n.querySelector("b").textContent, n.querySelector("input").checkVisibility(),
      n.children[1].textContent, [...n.querySelectorAll(".meter span")].map((m) => m.textContent), n.lastChild.textContent]) : null`);
    await shows(all, [
      ["usual account", true, "", ["43% used", "91% used"], ""],
      ["work", true, "<b>me@example.com</b>", [], ""],
      ["cswap-1", false, "me_work.example", ["2% used", "77% used"], "Kept by cswap and opened with cswap run. Its use is asked for only while it is open."],
    ]);
    // Only cswap renews the sign-in of its account: two programs that do so can sign each other out.
    await run(`madeAccounts.forEach((a) => { if (a.tool === "claude" && a.name) a.signedIn = false; }); push({ id: "A", account: "cswap-1" })`);
    await shows(() => run(`return [...$$("#settings-body .rows")[0].children].map((n) => [n.querySelector("b").textContent, ...[...n.querySelectorAll("button")].filter((b) => b.checkVisibility()).map((b) => b.textContent)])`),
      [["usual account"], ["work", "Sign in", "Manage…"], ["cswap-1", "Move to Bellboard…"]]);
    const offered = (what) => run(`return [...$$(what)[0].options].map((o) => o.value)`.replace("what", JSON.stringify(what)));
    await run(`$$("#rule-add")[0].scrollIntoView({ block: "nearest" })`);
    await click("#rule-add");
    await shows(() => offered("#rule-account"), ["claude", "claude@work"]);
    await strike("Escape", 27);
    await run(`$$("#settings-done")[0].click(); $$("[data-new]")[0].click()`);
    await shows(async () => (await offered("#account")).slice(0, 2), ["", "work"]);
    assert.equal((await offered("#account")).includes("cswap-1"), false);
    await strike("Escape", 27);
    // Its agent says whose it is, and can go on with one of the others.
    await run(`$$(".row .name")[0].click()`);
    await shows(async () => [await run(`return $$("#side-account")[0].value`), await offered("#side-account")], ["cswap-1", ["", "work", "cswap-1"]]);
  });

  await scene("an account that the page cannot read costs only itself, and never the rest", async () => {
    await run(`${accounts} const [first] = madeAccounts, without = (what) => ({ ...first, id: "claude@" + what, name: what, [what]: undefined });
      madeAccounts = [null, "claude", {}, without("tool"), without("limits"), without("name"), { ...first, id: undefined, name: "id" }, ...madeAccounts]; settings.showUse = "all"; push({ id: "A" }, { id: "B", account: "work" })`);
    await shows(() => run(`return [$$(".row .name").map((n) => n.textContent), $$("#usage .meter").map((m) => m.textContent)]`), [["A", "B"], ["Claude91% used", "Codex14% used"]], "the board and the bar");
    await run(`$$(".row .name")[1].click()`);
    await shows(() => run(`return [$$("#side-name")[0].textContent, $$("#side-account option").map((o) => o.textContent)]`), ["B", ["Account: usual account", "Account: work"]], "the panel");
    await run(`on["settings-asked"]({ payload: "accounts" })`);
    await shows(() => run(`return $$(".account b").map((n) => n.textContent).filter(Boolean)`), ["usual account", "work", "usual account"], "and Settings");
  });

  await scene("in a narrow window the bar shows what fits, and never half of it", async () => {
    await run(`${accounts} madeAccounts[1].limits = [limit(300, 75)]; settings.showUse = "all"; window.counted = { working: 3, waiting: 1, idle: 2, open: 1, stalled: 1 }; push()`);
    // With twelve in line there is less room for the accounts, and in a narrow window there may be none.
    for (const [width, least, inLine] of [[1280, 3, 0], [900, 2, 0], [560, 1, 0], [560, 0, 12], [900, 0, 12], [1280, 1, 12]]) {
      await resize(width);
      await run(`on.auto({ payload: { idle: [], queue: Array.from({ length: ${inLine} }, (_, i) => ({ id: i + 1, tool: "claude", folder: "/w/shop", account: null, since: Date.now(), why: "most", schedule: null, phone: false })), load: null, held: null, working: 0 } })`);
      await shows(() => run(`return $$("#in-line")[0].checkVisibility() && $$("#in-line")[0].textContent`), inLine ? "12 in line" : false);
      // The words of the button beside them are chosen anew with the frame in which the window has its new size.
      await until(async () => {
        const [over, whole, half] = await run(`const bar = $$(".bar")[0], box = $$("#usage")[0].getBoundingClientRect();
          const inside = (n, r = n.getBoundingClientRect()) => r.left >= box.left - 0.5 && r.right <= box.right + 0.5 && r.bottom <= box.bottom + 0.5;
          const seen = $$("#usage .meter").filter((m) => m.getBoundingClientRect().top < box.bottom);
          const whole = seen.filter((m) => inside(m) && inside(m.lastElementChild) && m.firstElementChild.clientWidth > 10).length;
          return [bar.scrollWidth - bar.clientWidth, whole, seen.length - whole]`);
        assert.ok(over <= 0 && whole >= least && half === 0, `${width}, ${inLine} in line: ${[over, whole, half]}`);
      });
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("the counts in the bar have a name also where there is no room for their words", async () => {
    await run(`window.counted = { working: 1, waiting: 0, idle: 2 }; push({ id: "A" })`);
    for (const [lang, names] of [["en", ["1 working", "0 waiting", "2 idle"]], ["zh", ["1 執行中", "0 等待你", "2 閒置"]]]) for (const width of [1280, 900]) {
      await resize(width);
      await run(`settings.lang = "${lang}"; push({ id: "A" })`);
      await shows(() => run(`return $$("#counts .chip").map((n) => [n.title, n.getAttribute("aria-label"), n.lastElementChild.checkVisibility()])`), names.map((name) => [name, name, width > 960]), `${lang}, ${width}`);
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("the bar says in full what can be opened, where nothing has to give way for that", async () => {
    const TEXTS = { en: ["New agent", "New agent or terminal"], zh: ["開新 Agent", "開新 Agent 或 Terminal"] };
    await run(`${accounts} const [first] = madeAccounts; window.of = (count) => Array.from({ length: count }, (_, i) => ({ ...first, id: "claude@" + i, name: i ? "work" + i : "", limits: [limit(300, 90 - i)] })); window.counted = { working: 3, waiting: 1, idle: 2 };
      window.waitsFor = (count) => on.auto({ payload: { idle: [], queue: Array.from({ length: count }, (_, i) => ({ id: i + 1, tool: "claude", folder: "/w/shop", account: null, since: Date.now(), why: "most", schedule: null, phone: false })), load: null, held: null, working: 0 } })`);
    /** Whether the bar has its order, and whether the long words are there exactly if they move and cut nothing:
     *  both are tried here. */
    const bar = ([short, long]) => run(`const box = (n) => n.getBoundingClientRect(), node = $$(".bar [data-new]")[0], words = node.textContent;
      const others = (text) => { node.textContent = text; const end = box($$("#usage")[0]).bottom; return [box($$("#open-settings")[0]).left, ...$$("#usage .meter").map(box).filter((r) => r.top < end).map((r) => r.width)]; };
      const [before, after] = [others("${short}"), others("${long}")], room = before.length === after.length && before.every((at, i) => Math.abs(at - after[i]) <= 0.05);
      node.textContent = words;
      const all = [...$$(".bar")[0].children].filter((n) => n.checkVisibility()).map(box), middles = all.map((r) => (r.top + r.bottom) / 2);
      return { words, right: words === (room ? "${long}" : "${short}"), apart: all.every((r, i) => !i || r.left >= all[i - 1].right), inside: all.at(-1).right <= innerWidth, line: Math.max(...middles) - Math.min(...middles) < 2, named: [node.title.startsWith("${long}"), node.getAttribute("aria-label")] }`);
    const good = { right: true, apart: true, inside: true, line: true };
    for (const [lang, texts] of Object.entries(TEXTS)) for (const width of [1700, 1280, 1000, 900, 760, 660, 560]) {
      await resize(width);
      for (const count of [0, 1, 3, 9]) for (const inLine of [0, 2, 12]) {
        await run(`settings.lang = "${lang}"; madeAccounts = of(${count}); push(); waitsFor(${inLine})`);
        await until(async () => {
          const { words, ...rest } = await bar(texts);
          assert.deepEqual(rest, { ...good, named: [true, texts[1]] }, `${lang}, ${width}, ${count} accounts, ${inLine} in line, "${words}"`);
          if (width === 1700 && count < 9) assert.equal(words, texts[1], "there is room for all");
        });
      }
    }
    // Someone who waits takes some of that room, and gives it back.
    await run(`settings.lang = "en"; madeAccounts = of(3); push()`);
    let madeWay = 0;
    for (let width = 1300; width > 560; width -= 20) {
      await resize(width);
      const both = [];
      for (const inLine of [2, 0]) {
        await run(`waitsFor(${inLine})`);
        const { words, right } = await bar(TEXTS.en);
        assert.equal(right, true, `${inLine} in line, at ${width}`);
        both.push(words);
      }
      if (both[0] !== both[1]) madeWay++;
    }
    assert.ok(madeWay, "at some width it was the line that decided");
    // Only the size of the window changes. The name of this account has no room in a narrow one, whatever the font.
    // At once: the page draws itself each second, and nobody should see the wrong words for so long.
    for (const [lang, [short, long]] of Object.entries(TEXTS)) {
      await run(`settings.lang = "${lang}"; madeAccounts = [{ ...of(1)[0], name: "w".repeat(24) }]; push()`);
      for (const [width, expected] of [[1700, long], [560, short], [1700, long]]) {
        await resize(width);
        await run(`for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame)`);
        assert.equal((await bar([short, long])).words, expected, `at ${width}`);
      }
    }
    // The window gets wide and small again between two frames, and in between the page draws its board anew. The next
    // frame has the width of the last one, so nothing in the page hears of a change. This is that, in one step.
    for (const [lang, [short, long]] of Object.entries(TEXTS)) {
      await run(`settings.lang = "${lang}"; push()`);
      await resize(560);
      await until(async () => assert.equal((await bar([short, long])).words, short));
      const words = await run(`const words = () => $$(".bar [data-new]")[0].textContent, small = Object.getOwnPropertyDescriptor(window, "innerWidth");
        await new Promise(requestAnimationFrame);
        document.body.style.width = "1700px"; Object.defineProperty(window, "innerWidth", { ...small, get: () => 1700 }); push();
        const wide = words(); document.body.style.width = ""; Object.defineProperty(window, "innerWidth", small);
        for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
        return [wide, words()]`);
      assert.deepEqual(words, [long, short], "wide, and small again");
    }
    // And only the mark on Settings, which takes a little room too.
    await run(`settings.lang = "en"; madeAccounts = of(3); push()`);
    let gaveWay = 0;
    for (let width = 1300; width > 560; width -= 10) {
      await resize(width);
      const both = [];
      for (const newer of ["null", `{ version: "9.9.9", notes: "", percent: null }`]) {
        await run(`on.newer({ payload: ${newer} })`);
        const { words, right } = await bar(TEXTS.en);
        assert.equal(right, true, `${newer}, at ${width}`);
        both.push(words);
      }
      if (both[0] !== both[1]) gaveWay++;
    }
    assert.ok(gaveWay, "at some width it was the mark that decided");
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("search, filter and earlier conversations stand above the board", async () => {
    await run(`push({ id: "one" }, { id: "two", tool: "codex" }); await wait(50)`);
    const names = () => run(`await wait(50); return $$("#board .name").map((n) => n.textContent)`);
    assert.deepEqual(await run(`return ["search", "tool-filter", "past-toggle"].filter((id) => $$("#tools-row #" + id).length === 1).length`), 3);
    await click("#search");
    await press("tw");
    assert.deepEqual(await names(), ["two"]);
    await run(`const s = $$("#search")[0]; s.value = ""; s.dispatchEvent(new Event("input")); const f = $$("#tool-filter")[0]; f.value = "claude"; f.dispatchEvent(new Event("change"))`);
    assert.deepEqual(await names(), ["one"]);
    await click("#past-toggle");
    assert.deepEqual(await run(`await wait(50); return [$$("#past")[0].hidden, $$("#board")[0].hidden]`), [false, true]);
    await run(`localStorage.clear()`);
  });

  await scene("a click beside the tools opens all that the board can be filtered by, and the board follows each of it", async () => {
    await run(`${accounts} window.fill = () => push({ id: "A", status: "busy", terminal: 1 }, { id: "B", account: "work", job: "b", kind: "background" }, { id: "C", tool: "codex" }, { id: "D", status: "waiting" });
      openedByApp(1); window.counted = { working: 1, waiting: 1, idle: 2 }; fill()`);
    const names = () => run(`return $$("#board .name").map((n) => n.textContent)`);
    /** Each line that can be picked from: its name, and every word in it with how many have it, and "*" before what is picked. */
    const picks = () => run(`return $$("#filters")[0].checkVisibility() ? $$("#filters .picks").map((line) => [line.getAttribute("aria-label"), ...[...line.querySelectorAll("button")].map((n) => (n.getAttribute("aria-pressed") === "true" ? "*" : "") + [...n.children].filter((part) => part.textContent).map((part) => part.textContent).join(" "))]) : null`);
    const pick = (word) => run(`$$("#filters button").find((n) => n.textContent.startsWith(${JSON.stringify(word)})).click()`);
    const opener = () => run(`const n = $$("#filter-open")[0]; return [n.textContent, n.getAttribute("aria-expanded")]`);
    await shows(names, ["A", "B", "C", "D"]);
    assert.deepEqual([await picks(), await opener()], [null, ["Filter", "false"]]);
    await click("#filter-open");
    await shows(picks, [["Status", "working 1", "waiting 1", "idle 2"], ["Account", "Claude · usual account 2", "Claude · work 1"], ["Place", "In Bellboard 1", "Other terminals 2", "Background 1"]], "of a tool with one account there is nothing to pick");
    await pick("Background");
    await shows(names, ["B"]);
    await pick("In Bellboard");
    await shows(names, ["A", "B"], "one or the other");
    await pick("Claude · usual");
    await shows(names, ["A"], "and of this account");
    await pick("idle");
    await shows(names, []);
    await shows(() => run(`return [$$("#no-match")[0].checkVisibility(), $$("#counts .chip").map((n) => n.getAttribute("aria-pressed"))]`), [true, ["false", "false", "true"]], "the numbers at the top are the same choice");
    await shows(opener, ["Filter · 4", "true"]);
    // It is there again after a restart, and somebody who waits is in sight all the same.
    await send("Page.reload");
    await until(async () => assert.equal(await run(`return typeof fill === "undefined" && typeof push === "function" && Boolean(on.state)`), true));
    await run(`${accounts} openedByApp(1); push({ id: "A", status: "busy", terminal: 1 }, { id: "D", ...asks("d", "Bash", "ls") })`);
    await shows(opener, ["Filter · 4", "false"]);
    await shows(() => run(`return [$$("#board .name").length, $$("#asks .ask").length]`), [0, 1]);
    await click("#filter-open");
    await shows(async () => (await picks()).slice(1), [["Account", "*Claude · usual account 2"], ["Place", "*In Bellboard 1", "Other terminals 1", "*Background 0"]], "what is picked can be taken back, also where nobody has it now");
    await click("#filter-clear");
    await shows(names, ["A", "D"]);
    await shows(() => run(`return [document.activeElement.id, $$("#filter-clear")[0].checkVisibility()]`), ["filter-open", false], "the keyboard goes on from there");
    await run(`$$("#filters .chip")[1].focus()`);
    await strike("Escape", 27);
    await shows(async () => [await picks(), await run(`return document.activeElement.id`)], [null, "filter-open"]);
    await run(`localStorage.clear()`);
  });

  await scene("what the board can be filtered by has room in every window", async () => {
    await run(`${accounts} openedByApp(1); push({ id: "A", status: "busy", terminal: 1 }, { id: "B", account: "work", job: "b" }, { id: "C" }); $$("#filter-open")[0].click(); $$("#filters .chip")[0].click()`);
    for (const open of [false, true]) {
      if (open) await run(`$$("#filters .chip")[0].click(); $$(".row .name")[0].click(); await till(() => $$("#side-name")[0].checkVisibility()); $$("#filters .chip")[0].click()`);
      for (const lang of ["en", "zh"]) for (const width of [560, 700, 861, 1040, 1280, 1520]) {
        await resize(width, 420);
        await run(`settings.lang = "${lang}"; push({ id: "A", status: "busy", terminal: 1 }, { id: "B", account: "work", job: "b" }, { id: "C" })`);
        const wrong = () => run(`const place = $$("#filters")[0], box = place.getBoundingClientRect(), all = [...place.querySelectorAll("button, .picks > b")], at = all.map((n) => n.getBoundingClientRect());
          if (!place.checkVisibility()) return [];
          return all.filter((n, i) => at[i].left < box.left || at[i].right > box.right || at[i].bottom > box.bottom + 1 || n.scrollWidth > n.clientWidth + 1 || [...n.children].some((part) => part.scrollWidth > part.clientWidth + 1 && !part.matches(".lamp, b")) || at.some((r, k) => k < i && r.left < at[i].right && at[i].left < r.right && r.top < at[i].bottom && at[i].top < r.bottom)).map((n) => n.textContent)`);
        await shows(wrong, [], `${lang}, ${width}, ${open ? "beside an agent" : "alone"}`);
      }
    }
    await run(`localStorage.clear()`);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a small button beside each folder of the board opens the dialog for a new agent or a terminal there", async () => {
    const long = "a-folder-with-a-very-long-name-that-has-no-room-beside-an-agent-in-any-window";
    await run(`const tell = on.state; on.state = (event) => { const [{ sessions }] = event.payload.groups; event.payload.groups = ["/w/shop", "/h/site", "/w/${long}"].map((root) => ({ root, project: root.split("/").at(-1), sessions: sessions.filter((s) => s.cwd === root) })); tell(event); };
      window.fill = () => push({ id: "A" }, { id: "B", cwd: "/h/site" }, { id: "C", cwd: "/w/${long}" }); fill()`);
    const buttons = () => run(`return $$("#board .project").map((n) => [n.querySelector("h3").textContent, n.querySelector(".add-here").textContent, n.querySelector(".add-here").getAttribute("aria-label")])`);
    await shows(buttons, ["shop", "site", long].map((name) => [name, "+", `New agent or terminal in ${name}`]));
    await run(`$$(".add-here")[1].click(); await till(() => $$("#new")[0].open)`);
    assert.equal(await run(`return $$("#folder")[0].value`), "~/site");
    await run(`replies.open_here = async ({ what }) => { window.opened = what; return 7; }; $$("#tools .tool").find((n) => n.textContent === "Terminal").querySelector("input").click(); await start()`);
    assert.deepEqual(await run(`return opened`), { shell: { folder: "~/site" } });
    await run(`await till(() => !$$("#new")[0].open); $$(".add-here")[0].click(); await till(() => $$("#new")[0].open)`);
    assert.equal(await run(`return $$("#folder")[0].value`), "/w/shop", "the folder of that button, whatever was there before");
    await run(`$$("#new-cancel")[0].click(); fill(); $$(".row .name")[0].click(); await till(() => $$("#side-name")[0].checkVisibility())`);
    for (const width of [861, 1280]) {
      await resize(width);
      const out = () => run(`return $$("#board .project").filter((n) => { const box = n.getBoundingClientRect(), its = n.querySelector(".add-here").getBoundingClientRect(), name = n.querySelector("h3").getBoundingClientRect(); return its.width < 20 || its.right > box.right || name.right > its.left || name.width < 20; }).length`);
      await shows(out, 0, `beside an agent, ${width}`);
    }
    // The days of the conversations of before have none.
    await run(`replies.get_past = async () => []; $$("#past-toggle")[0].click(); await till(() => $$("#past .project").length)`);
    assert.equal(await run(`return $$("#past .add-here").length`), 0);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("Settings say what the board shows besides who works and who waits, and the board follows", async () => {
    await run(`${accounts} const now = Date.now();
      window.fill = () => push({ id: "A", status: "busy", since: now - 40000, startedAt: now - 9e6, doing: { text: "Edit src/cart.ts", at: now - 3000 }, meter: { used: 84000, window: 200000 } }); fill()`);
    /** What the row of the agent says: its step, how long it is open, when the step was, its context. And whose use the bar has. */
    const seen = () => run(`await wait(50); const part = (what) => { const n = $$(".row " + what)[0]; return n.checkVisibility() && n.textContent ? n.textContent : null; };
      return [part(".doing"), part(".age"), part(".ago"), part(".meter"), $$("#usage .meter em").filter((n) => n.checkVisibility()).map((n) => n.textContent).join()]`);
    assert.deepEqual(await seen(), ["Edit src/cart.ts", null, null, "42%", "Claude,Codex"], "a calm board, until the user asks for more");
    await run(`on["settings-asked"]({ payload: "board" })`);
    const chosen = () => run(`await wait(50); return $$("#settings-body .pref").map((r) => [r.querySelector("b").textContent, r.querySelector("[aria-pressed=true]")?.textContent ?? r.querySelector("[role=switch]").getAttribute("aria-checked")])`);
    assert.deepEqual(await chosen(), [["Plan use in the bar", "Always"], ["Last step", "true"], ["Times", "false"], ["Context", "true"]]);
    assert.ok(await run(`return $$("#settings-body .pref").every((r) => r.querySelector(".small").textContent.length > 10 && r.querySelector("[role=group], [role=switch]").getAttribute("aria-label") === r.querySelector("b").textContent)`), "each has a sentence, and a name for who cannot see it");
    const use = () => run(`await wait(50); return $$("#usage .meter em").filter((n) => n.checkVisibility()).map((n) => n.textContent).join()`);
    await run(`$$("#settings-body .seg button")[1].click()`);
    assert.equal(await use(), "Claude", "the bar is in sight above Settings, and follows at once");
    await run(`$$("#settings-body .seg button")[2].click()`);
    assert.equal(await use(), "");
    await run(`for (const one of $$("#settings-body [role=switch]")) { one.click(); await wait(50); }`);
    assert.deepEqual(await called("set_settings"), [{ patch: { showUse: "limit" } }, { patch: { showUse: "off" } }, { patch: { showStep: false } }, { patch: { showTimes: true } }, { patch: { showMeter: false } }]);
    assert.deepEqual(await chosen(), [["Plan use in the bar", "Never"], ["Last step", "false"], ["Times", "true"], ["Context", "false"]]);
    await click("#settings-done");
    assert.deepEqual(await seen(), [null, "open for 2 h 30 min", null, null, ""], "one line for each agent, with the time that was asked for");
    await run(`settings.showStep = true; fill()`);
    const [step, , ago] = await seen();
    assert.deepEqual([step, /^\d+ s ago$/.test(ago)], ["Edit src/cart.ts", true], `when a step was stands only beside the step: ${ago}`);
    await run(`settings.lang = "zh"; fill(); on["settings-asked"]({ payload: "board" })`);
    assert.deepEqual((await chosen()).map(([name]) => name), ["在頂部顯示計劃用量", "最近一步", "時間", "上下文用量"]);
  });

  await scene("a row of the board has no line for what nobody has said, and one that has stalled still says since when", async () => {
    await run(`const now = Date.now(); push({ id: "new" }, { id: "quiet", tool: "gemini", sessionId: null, status: "open" }, { id: "old", kind: "background", job: "j", status: "blocked", pid: null, startedAt: now - 9e7 }, { id: "busy", status: "busy", startedAt: now - 9e6, doing: { text: "Edit a.ts", at: now } })`);
    const rows = () => run(`return $$(".row").map((row) => [".name", ".doing", ".age"].map((what) => { const n = row.querySelector(what); return n.checkVisibility() && n.textContent ? n.textContent : null; }))`);
    await shows(rows, [["new", null, null], ["quiet", null, null], ["old", null, "started 1 d ago"], ["busy", "Edit a.ts", null]]);
    const [none, , , one] = await run(`return $$(".row").map((row) => row.offsetHeight)`);
    assert.ok(none < one, `a row without a step is one line: ${none}, ${one}`);
  });

  await scene("the empty board has a button for each tool that was found, and each opens the dialog with its tool", async () => {
    await run(`push()`);
    /** The buttons there, and which of them is the one to press. And what stands above them. */
    const buttons = () => run(`await wait(50); return $$("#empty-tools button").filter((n) => n.checkVisibility()).map((n) => (n.classList.contains("go") ? "> " : "") + n.textContent)`);
    const hint = () => run(`return $$("#empty-hint")[0].textContent`);
    assert.deepEqual(await buttons(), ["> Open Claude Code", "Open Codex", "Open Terminal"]);
    assert.match(await hint(), /^Open one here, or run claude, codex, agy/);
    await click("#empty-tools button:nth-child(2)");
    assert.deepEqual(await run(`await wait(50); return [$$("#new")[0].open, $$("#tools .chosen")[0].textContent, $$("#new-start")[0].textContent]`), [true, "Codex", "Open Codex"]);
    await click("#new-cancel");
    await click("#empty-tools button:last-child");
    assert.deepEqual(await run(`await wait(50); return [$$("#new")[0].open, $$("#new-h")[0].textContent, $$("#new-start")[0].textContent]`), [true, "New terminal", "Open Terminal"]);
    await click("#new-cancel");
    // Three of them are at hand. The dialog has all.
    await run(`paths = { ...paths, gemini: "/h/bin/gemini", cursor: "/h/bin/cursor-agent" }; settings.lang = "zh"; push()`);
    assert.deepEqual(await buttons(), ["> 開啟 Claude Code", "開啟 Codex", "開啟 Gemini CLI", "開啟 Terminal"]);
    await run(`$$(".bar [data-new]")[0].click()`);
    assert.equal(await run(`await wait(50); return $$("#tools .tool").length`), 5);
    await click("#new-cancel");
    // An agent on the board, and they make room for it.
    await run(`settings.lang = "en"; push({ id: "A" })`);
    assert.deepEqual(await buttons(), []);
    // None was found: that is said, with the way to those that could be.
    await run(`paths = {}; push()`);
    assert.deepEqual([await buttons(), await hint()], [["> Open Terminal", "Tools that Bellboard knows"], "No coding agent was found on this computer. Install one, such as Claude Code or Codex, and it shows up here by itself."]);
    await click("#empty-tools button:last-child");
    assert.deepEqual(await settingsAt(), [true, "agents"]);
    await click("#settings-done");
    // Until the app has looked, nobody knows whether there is one.
    await run(`for (const id of Object.keys(names)) delete names[id]; push()`);
    assert.deepEqual(await buttons(), ["> Open Terminal"]);
    assert.match(await hint(), /^Open one here/);
  });

  await scene("Settings opens over the board, and closes to where it was opened", async () => {
    await run(`push({ id: "A" }); await till(() => $$(".row").length)`);
    const at = () => run(`return [$$("#settings")[0].hidden, $$("#main")[0].checkVisibility(), document.activeElement.id]`);
    await click("#open-settings");
    await shows(at, [false, false, "settings-h"]);
    await shows(() => run(`return $$("#settings-nav button").map((n) => [n.dataset.key, n.textContent])`), [["general", "General"], ["board", "Board"], ["agents", "Agents"], ["accounts", "Accounts and use"], ["automation", "Automation"], ["phone", "Phone"], ["calls", "What Bellboard may call"], ["about", "About"]]);
    await shows(settingsAt, [true, "general"]);
    await strike("Escape", 27);
    await shows(at, [true, true, "open-settings"]);
    await run(`on["settings-asked"]({ payload: "calls" })`);
    await shows(settingsAt, [true, "calls"]);
    // The title gets the focus once that has been done.
    await run(`$$("#settings-done")[0].focus(); on["settings-asked"]({ payload: null })`);
    await shows(at, [false, false, "settings-h"]);
    assert.deepEqual(await settingsAt(), [true, "calls"], "it stays where it is");
    await click("#settings-done");
    await shows(at, [true, true, "open-settings"]);
    await click("#open-settings");
    await shows(at, [false, false, "settings-h"]);
    await click("#open-settings");
    await shows(at, [true, true, "open-settings"], "its own button closes it too");
  });

  await scene("a setting is one click, and its control stays the same one", async () => {
    await run(`push(); on["settings-asked"]({ payload: "general" }); await wait(50); $$("#settings-body button").find((b) => b.textContent === "中文").focus()`);
    const picked = () => run(`await wait(50); return $$("#settings-body .pref:has(button)").map((r) => r.querySelector("[aria-pressed=true]").textContent)`);
    assert.deepEqual(await picked(), ["English", "1 s", "Needs me", "Ask me"]);
    assert.ok(await run(`return $$("#settings-body .pref:has(button)").every((r) => r.querySelector(".small").textContent.length > 10 && r.querySelector("[role=group]").getAttribute("aria-label") === r.querySelector("b").textContent)`), "each has a sentence, and a name for who cannot see it");
    assert.deepEqual(await run(`return $$("#settings-body [lang]").map((n) => [n.lang, n.textContent])`), [["zh-Hant", "中文"], ["en", "English"]], "each is read with its own voice");
    await send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13 });
    assert.deepEqual(await called("set_settings"), [{ patch: { lang: "zh" } }]);
    assert.deepEqual(await run(`return [document.documentElement.lang, $$("#settings-h")[0].textContent, document.activeElement.textContent]`), ["zh-Hant-HK", "設定", "中文"], "the focus is where it was");
    await run(`$$("#settings-body button").find((b) => b.textContent === "5 秒").click(); $$("#settings-body button").find((b) => b.textContent === "結束程式").click()`);
    assert.deepEqual((await called("set_settings")).slice(-2), [{ patch: { refreshMs: 5000 } }, { patch: { onClose: "quit" } }]);
    assert.deepEqual(await picked(), ["中文", "5 秒", "等我時", "結束程式"]);
    await run(`replies.set_settings = () => Promise.reject("no"); $$("#settings-body button").find((b) => b.textContent === "關閉").click(); await wait(50)`);
    assert.equal(await run(`return $$("#notice")[0].checkVisibility() && $$("#notice")[0].textContent`), "未能儲存設定。", "said where the user looks");
    assert.deepEqual(await picked(), ["中文", "5 秒", "等我時", "結束程式"]);
  });

  await scene("while the app cannot read its settings a change is refused with the reason, until they are there", async () => {
    await run(`settings = { ...settings, updates: false, usage: false }; replies.set_settings = async () => { throw "settingsUnread"; }; push(); on["settings-asked"]({ payload: "calls" })`);
    const seen = () => run(`return [$$("#notice")[0].checkVisibility() ? $$("#notice")[0].textContent : "", $$("#settings-body [role=switch]").slice(0, 2).map((n) => n.getAttribute("aria-checked")).join()]`);
    for (const [lang, words] of [
      ["en", "Bellboard cannot read its settings at the moment, so this was not saved. Until it can, it does not look for a newer version and asks the tools nothing."],
      ["zh", "Bellboard 現時未能讀取它的設定，所以沒有儲存這次改變。在可以讀取之前，它不會檢查新版本，也不會向各工具查詢。"],
    ]) {
      await run(`settings = { ...settings, lang: "${lang}" }; push()`);
      await shows(seen, ["", "false,false"]);
      await click("#settings-body [role=switch]");
      await shows(seen, [words, "false,false"], lang);
    }
    // The app reads them as soon as it can, and tells the page of them with the board.
    await run(`settings = { ...settings, updates: true }; push()`);
    await shows(seen, ["", "true,false"]);
  });

  await scene("what Bellboard may call has one sentence each, and a switch if it can be turned off", async () => {
    await run(`push(); on["settings-asked"]({ payload: "calls" })`);
    const rows = await run(`await wait(50); return $$("#settings-body .pref").map((r) => [r.querySelector("[role=switch]")?.getAttribute("aria-label") ?? null, r.querySelector("[role=switch]")?.getAttribute("aria-checked"), r.querySelector("b").textContent, r.querySelector(".small").textContent])`);
    const mac = process.platform === "darwin";
    assert.deepEqual(rows.map(([, on]) => on ?? "always"), ["true", "true", ...(mac ? ["false"] : []), "always", ...(mac ? ["always"] : []), "always", "always"]);
    for (const [label, on, name] of rows) assert.equal(label, on ? name : null, "a switch has the name of its row");
    assert.match(rows[0][3], /github\.com/);
    for (const word of ["“claude auth status”", "“/usage”", "“claude --version”", "“codex app-server”", "“agy usage”", "Anthropic", "OpenAI", "Google"]) assert.ok(rows[1][3].includes(word), word);
    assert.match(rows.at(mac ? -4 : -3)[3], /30 seconds.*“claude agents --json”.*no switch/);
    if (mac) assert.match(rows.at(-3)[3], /shell.*no switch/);
    assert.deepEqual([rows.at(-2)[2], /starts it by itself.*your own choice.*no switch/.test(rows.at(-2)[3])], ["Start agents that wait in line", true]);
    assert.deepEqual([rows.at(-1)[2], /at its time.*every 20 seconds.*its own switch/.test(rows.at(-1)[3])], ["Start your schedules", true], "that nobody may be looking then is a reason to say when it looks");
    await click("#settings-body [role=switch]");
    assert.deepEqual(await called("set_settings"), [{ patch: { updates: false } }]);
    assert.equal(await run(`return $$("#settings-body [role=switch]")[0].getAttribute("aria-checked")`), "false");
    // A command is one thing to read, so it stays on one line. So does the name of a button, which Chinese puts in the same marks.
    for (const lang of ["zh", "en"]) for (let width = 560; width < 1300; width += 45) {
      await resize(width);
      const lines = await run(`settings.lang = "${lang}"; push(); await wait(20); return $$("#settings-body .command").map((n) => n.getClientRects().length)`);
      assert.deepEqual(lines, Array(lang === "zh" ? 7 : 6).fill(1), `${lang}, ${width}`);
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("Settings keeps its lines, with room for every section there can be", async () => {
    await run(`${accounts} madeAccounts[2].limits = [{ ...limit(10080, 3), models: "Claude and GPT" }, limit(10080, 0)]; push({ id: "A" }); on["settings-asked"]({ payload: "accounts" })`);
    for (const lang of ["en", "zh"]) for (const width of [560, 760, 1280]) {
      await resize(width, 480);
      await run(`settings.lang = "${lang}"; push()`);
      await until(async () => {
        const at = await run(`const box = (what) => $$(what).map((n) => n.getBoundingClientRect());
          const right = (id) => { $$("#settings-nav [data-key=" + id + "]")[0].click(); return Math.round(box("#settings-body .rows")[0].right); };
          const names = box(".account-limits .line > .small"), bars = box(".account-limits .meter");
          return { lang: document.documentElement.lang, high: new Set(names.map((r) => r.height)).size, over: names.filter((r, i) => r.right > bars[i].left && r.bottom > bars[i].top).length, right: [Math.round(box("#settings-done")[0].right), right("general"), right("accounts")] }`);
        assert.ok(at.lang.startsWith(lang), "drawn in its language");
        assert.deepEqual([at.high, at.over], [1, 0], `${lang}, ${width}: the name of a limit is one line`);
        assert.equal(new Set(at.right).size, 1, `${lang}, ${width}: Done and all cards end at the same place: ${at.right}`);
      });
    }
    await run(`settings.lang = "en"; push()`);
    const pills = () => run(`const nav = $$("#settings-nav")[0], all = [...nav.children], box = nav.getBoundingClientRect();
      const seen = all.filter((n) => { const r = n.getBoundingClientRect(); return r.left >= box.left && r.right <= box.right; }).map((n) => n.dataset.key);
      return { count: all.length, lines: new Set(all.map((n) => n.offsetTop)).size, slides: nav.scrollWidth > nav.clientWidth, seen, titled: $$("#settings-body h3")[0].checkVisibility() }`);
    await shows(async () => { const { count, lines, slides, titled } = await pills(); return [count, lines, slides, titled]; }, [8, 8, false, true]);
    // In a narrow window they stand in rows. Nothing slides there: the bar that the system draws for that lay over
    // them in the real window, and the last ones were out of sight.
    for (const lang of ["en", "zh"]) for (const width of [560, 655, 420]) {
      await resize(width, 480);
      await run(`settings.lang = "${lang}"; push(); $$("#settings-done")[0].click(); on["settings-asked"]({ payload: "about" })`);
      await until(async () => {
        const narrow = await pills();
        assert.deepEqual([narrow.slides, narrow.seen.length, narrow.titled, narrow.lines <= 4], [false, 8, false, true], `${lang}, ${width}: all eight are in sight, in ${narrow.lines} rows, and the chosen one is the title`);
      });
      assert.deepEqual(await run(`const nav = $$("#settings-nav")[0]; return [getComputedStyle(nav).overflowX, nav.scrollWidth <= nav.clientWidth]`), ["visible", true], "there is nothing for a scroll bar to be drawn for");
    }
    await run(`settings.lang = "en"; push()`);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("the ring of the focus is whole in Settings", async () => {
    await run(`push(); on["settings-asked"]({ payload: "general" })`);
    for (const width of [1280, 560]) {
      await resize(width, 480);
      await run(`$$("#settings-h")[0].focus()`);
      for (const [clip, has] of [[".settings-head", "settings-done"], ["#settings-nav", "general"]]) {
        await strike("Tab", 9);
        const room = await run(`const node = document.activeElement, { outlineWidth, outlineOffset } = getComputedStyle(node), [ring, box] = [node, $$("${clip}")[0]].map((n) => n.getBoundingClientRect());
          return { has: node.id || node.dataset.key, ring: parseFloat(outlineWidth) + parseFloat(outlineOffset), least: Math.min(ring.left - box.left, ring.top - box.top, box.bottom - ring.bottom, box.right - ring.right), cut: getComputedStyle($$("${clip}")[0]).overflow !== "visible" }`);
        assert.equal(room.has, has);
        assert.ok(room.ring > 0 && (!room.cut || room.least >= room.ring), `${width}: ${JSON.stringify(room)}`);
      }
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  /** `rest([name, minutes, MB, more], …)`: these agents in terminals of the app have had nothing to do for so many
   *  minutes, and the app has told the page so. `board(…)`: the board comes again, with these others on it. */
  const resting = `window.idles = [];
    window.tell = () => on.auto({ payload: { idle: idles.map((one) => one.told) } });
    window.board = (...others) => push(...idles.map((one) => one.seen), ...others);
    window.rest = (...list) => {
      idles = list.map(([id, minutes, mb, { runs = [], ...more } = {}], i) => {
        const since = Date.now() - minutes * 60_000 - 5000;
        return { seen: { id, terminal: i + 1, since, ...more }, told: { key: "claude:" + id, since, mb, runs } };
      });
      tell();
      board();
    };`;
  /** The word above the board, or null when it is not there. */
  const idleWord = () => run(`const node = $$("#idle")[0]; return node.checkVisibility() ? node.textContent : null`);
  /** With it the lamp of every line of the board, for where the word is not there: the board has been drawn all the same. */
  const lampsAndWord = async () => [await run(`return $$(".row").map((n) => n.dataset.state)`), await idleWord()];
  const marks = () => run(`return $$("#settings-nav .marked").map((n) => [n.dataset.key, n.title])`);

  await scene("agents that have been idle for half an hour are a word above the board, and a click leads to them", async () => {
    await run(`${resting} await asked("get_state"); push({ id: "A" })`); // that is the last thing it asks for when it starts
    assert.equal((await called("get_auto")).length, 1, "the page asks once what the app has found");
    await shows(lampsAndWord, [["idle"], null]);
    await run(`rest(["a", 29, 900], ["b", 12, 640])`);
    await shows(lampsAndWord, [["idle", "idle"], null], "not yet");
    await run(`rest(["a", 31, 900], ["b", 12, 640], ["c", 11, 610])`);
    await shows(idleWord, "3 idle, 2.1 GB", "all that the list has, once one of them has rested for so long");
    assert.deepEqual(await run(`const node = $$("#idle")[0]; return [node.matches("#tools-row > button"), node.title]`), [true, "Agents in this window that have been idle for 10 minutes or more. Click to see them in Settings."], "it says what it counts: the bar can say another number");
    const looks = () => run(`return ["idle", "past-toggle"].map((id) => { const { backgroundColor, borderColor, borderRadius, color } = getComputedStyle($$("#" + id)[0]); return [backgroundColor, borderColor, borderRadius, color].join(); })`);
    const [word, past] = await looks();
    assert.equal(word, past, "it looks like something to press, as the button beside it");
    await click("#idle");
    await shows(settingsAt, [true, "automation"]);
    await shows(marks, [["automation", "3 idle, 2.1 GB"]], "the list of sections says the same");
    await click("#settings-done");
    await run(`settings.lang = "zh"; board()`);
    await shows(idleWord, "3 個閒置，2.1 GB");
    // The app looks only now and then. What the board says is newer.
    await run(`settings.lang = "en"; idles[0].seen.status = "busy"; board()`);
    await shows(lampsAndWord, [["working", "idle", "idle"], null], "it works again");
    await run(`rest(["a", 90, 0])`);
    await shows(idleWord, "1 idle", "its memory is not known");
    // The page asks for the log after the news that there is something new in it, so it has heard all that came before.
    const before = (await called("activity")).length;
    await run(`look = { visible: false, front: false }; beat(); rest(["a", 90, 640]); on.noted({ payload: null }); await asked("activity", ${before + 1})`);
    assert.equal(await idleWord(), "1 idle", "nothing is drawn while nobody looks");
    await run(`look = {}; beat()`);
    await shows(idleWord, "1 idle, 640 MB");
    await run(`sessionStorage.setItem("auto", JSON.stringify({ idle: [{ key: "claude:a", since: 5, mb: 700, runs: [] }] })); window.old = true`);
    await send("Page.reload");
    await until(async () => assert.ok(await run(`return !window.old && Boolean(window.on?.["quit-asked"])`), "the page is there again"));
    await run(`sessionStorage.clear(); push({ id: "a", terminal: 1, since: 5 })`);
    await shows(idleWord, "1 idle, 700 MB", "a new page asks for what the app has found before");
  });

  await scene("the word above the board pushes nothing out of its row, and the search has room for a word in every window", async () => {
    await run(`${resting} openedByApp(99); window.resting = (count) => { rest(...Array.from({ length: count }, (_, i) => ["b" + i, 90, 520])); board({ id: "a", terminal: 99, tool: "codex" }, { id: "b" }); }; resting(0)`);
    let beside = 0;
    for (const open of [false, true]) {
      if (open) await resize(1280);
      if (open) await run(`$$(".row .name").find((n) => n.textContent === "a").click(); await till(() => $$("#side-name")[0].checkVisibility() && $$("#side-name")[0].textContent === "a")`);
      for (const [lang, typed] of [["en", "login"], ["zh", "登入頁"]]) for (const width of [560, 600, 640, 700, 780, 861, 900, 960, 1040, 1100, 1160, 1240, 1280, 1360, 1440, 1520]) {
        await resize(width, 420);
        for (const count of [0, 1, 24]) {
          await run(`settings.lang = "${lang}"; resting(${count})`);
          const measure = () => run(`const [search, filter, word, past] = ["search", "tool-filter", "idle", "past-toggle"].map((id) => $$("#" + id)[0]), pick = $$("#filter-open")[0];
            /** The others, but for the search, which has what is left. */
            const others = () => [filter, pick, past].map((n) => n.getBoundingClientRect().width).join();
            const [now, hidden] = [others(), word.hidden];
            word.hidden = true;
            const same = now === others();
            word.hidden = hidden;
            search.value = "${typed}";
            const row = $$("#tools-row")[0], box = row.getBoundingClientRect(), all = [...row.children].filter((n) => n.checkVisibility()), at = all.map((n) => n.getBoundingClientRect());
            return { same, seen: all.map((n) => n.id), out: at.filter((r) => r.left < box.left || r.right > box.right || r.bottom > box.bottom).length, cut: all.filter((n) => n.matches("button") && n.scrollWidth > n.clientWidth).map((n) => n.id),
              over: at.filter((r, i) => at.some((other, k) => k < i && r.left < other.right && other.left < r.right && r.top < other.bottom && other.top < r.bottom)).length,
              // Two words with their own arrow have room in the filter, so one has it in a field that is as wide.
              room: [search.offsetWidth, filter.offsetWidth, search.scrollWidth <= search.clientWidth] }`);
          const where = `${lang}, ${width}, ${count} idle, ${open ? "beside an agent" : "alone"}`;
          beside += await until(async () => {
            const { seen, out, over, cut, same, room } = await measure();
            if (open && !seen.length) return 0; // so narrow that the panel covers the board
            assert.deepEqual([seen, out, over, cut, same], [["search", "tool-filter", "filter-open", ...(count ? ["idle"] : []), "past-toggle"], 0, 0, [], true], where);
            assert.ok(room[0] >= room[1] && room[2], `${where}: the search and the filter are ${room} wide`);
            return open ? 1 : 0;
          });
        }
      }
    }
    assert.ok(beside > 0, "also beside an agent");
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a click gives no other answer than the one it was meant for when something above the board comes or goes", async () => {
    const choices = ["Keep the data", "Delete the data", "Ask me later"].map((label) => ({ label, description: "" }));
    const waits = JSON.stringify({ id: "Q", terminal: 2, status: "waiting", ask: { id: "tq", kind: "question", tool: "", text: "", shown: "And the old data?", simple: true, questions: [{ text: "And the old data?", multi: false, choices }] } });
    await resize(1480); // the word has a line of its own here, and nothing else stands in it
    await run(`${resting} openedByApp(1); openedByApp(2); show(1, "And the old data?\\n 1. Keep the data\\n 2. Delete the data\\n 3. Ask me later"); rest(["a", 12, 900]);
      window.rested = (minutes, ...others) => { idles[0].told.since = idles[0].seen.since = Date.now() - minutes * 60_000; tell(); board(${waits}, ...others); };
      rested(12); $$(".row .name").find((n) => n.textContent === "a").click(); await till(() => $$(".ask .choice").length === 3 && $$("#side-name")[0].textContent === "a")`);
    // For 600 ms after a change the cards take no click. That is a time, and nothing on the page says when it is over.
    const over = () => run(`await wait(700)`);
    await over();
    const [down, up] = [["Ask me later", "Keep the data"], ["Keep the data", "Ask me later"]]; // two beside each other, and the third below
    for (const [what, change, [aimed, under]] of [["the word comes", `90`, down], ["the word goes", `12`, up]]) {
      const hit = await run(`const { x, y, width, height } = $$(".ask .choice").find((n) => n.textContent === "${aimed}").getBoundingClientRect();
        rested(${change});
        const node = document.elementFromPoint(x + width / 2, y + height / 2).closest("button");
        node.click();
        return node.textContent`);
      assert.equal(hit, under, `${what}, and another answer is under the pointer`);
      assert.deepEqual(await called("answer"), [], `${what}: nobody has meant that one`);
      await over();
    }
    await until(async () => {
      await run(`$$(".ask .choice")[0]?.click()`); // it is gone once it has been answered
      assert.deepEqual(await called("answer"), [{ key: "claude:Q", ask: "tq", choice: 1 }], "once it can have been read, it works, and none of the others was sent");
    });
    await send("Emulation.clearDeviceMetricsOverride");
  });

  /** The agents that Settings lists as idle: the name, the line under it, and the button. A space where the line cannot
   *  break is "_" here. */
  const idleList = () => run(`return $$("#idle-list .pref").map((n) => ["b", ".small", "button"].map((what) => n.querySelector(what).textContent.replaceAll("\\u00a0", "_")))`);
  const idleNames = async () => (await idleList()).map(([name]) => name);
  const automation = `on["settings-asked"]({ payload: "automation" })`;
  /** Until the list has the line of this agent, by its name or its place, and a click on Close there. */
  const closeOf = (which) => run(`const line = () => $$("#idle-list .pref").find((n, i) => ${JSON.stringify(which)} === (${typeof which === "number"} ? i : n.querySelector("b").textContent)); await till(line); line().control.click()`);

  await scene("Settings lists the agents that have been idle for long, and stays as it is under the mouse", async () => {
    await run(`${resting} push(); ${automation}`);
    const words = () => run(`const list = $$("#idle-list")[0]; return [list.querySelector("h3").textContent, list.querySelector(":scope > .small").textContent, list.querySelector(".rows").checkVisibility()]`);
    await shows(words, ["Idle terminals", "No agent in this window has been idle for 10 minutes or more.", false]);
    await run(`rest(["fix it", 134, 2150, { cwd: "/w/shop" }], ["<b>x</b>", 12, 640, { tool: "codex", account: "work" }], ["", 11, 0, { cwd: "/w/api" }])`);
    await shows(words, ["Idle terminals", "Agents in this window that have been idle for 10 minutes or more. Bellboard never closes one by itself.", true]);
    await shows(idleList, [["fix it", "Claude Code · idle for 2_h_14_min · 2.1_GB", "Close"], ["<b>x</b>", "Codex · work · idle for 12_min · 640_MB", "Close"], ["api", "Claude Code · idle for 11_min", "Close"]]);
    assert.deepEqual(await run(`return $$("#idle-list .pref").map((n) => [n.querySelector("b").title, n.querySelector("button").getAttribute("aria-label")]).slice(0, 2)`), [["/w/shop", "Close fix it"], ["/w/shop", "Close <b>x</b>"]], "which one it is, for who cannot see the line");
    // One of them works again, and the others have other numbers now.
    await run(`window.kept = $$("#idle-list button")[1]; kept.focus(); idles[0].seen.status = "busy"; idles[1].told.mb = 700; tell(); board()`);
    await shows(async () => (await idleList()).map(([name, line]) => [name, line.split(" · ").at(-1)]), [["<b>x</b>", "700_MB"], ["api", "idle for 11_min"]]);
    assert.equal(await run(`return kept === $$("#idle-list button")[0] && document.activeElement === kept`), true, "the same button, with the focus");
    await run(`idles[1].seen.subagentRunning = 1; board()`);
    await shows(idleNames, ["api"], "it waits for a subagent, and closing would end that one too");
    await run(`idles[1].seen.subagentRunning = 0; board()`);
    await shows(idleNames, ["<b>x</b>", "api"]);
    await run(`idles[1].seen.since = Date.now() - 4000; board()`);
    await shows(idleNames, ["api"], "that one has worked in the meantime, and rests since a moment");
    await run(`push()`);
    await shows(async () => [await idleList(), (await words())[2]], [[], false], "all are gone from the board");
    await run(`settings.lang = "zh"; rest(["fix it", 134, 2150])`);
    await shows(async () => [(await words())[0], await idleList()], ["閒置的 Terminal", [["fix it", "Claude Code · 閒置了 2_小時_14_分 · 2.1_GB", "關閉"]]]);
    // However narrow it is, a time is on one line.
    const lines = await run(`const line = $$("#idle-list .pref .small")[0], text = line.firstChild, time = document.createRange();
      time.setStart(text, text.data.indexOf("2")); time.setEnd(text, text.data.indexOf("分") + 1);
      line.style.width = "900px";
      const [whole, all] = [Math.ceil(time.getBoundingClientRect().width), line.offsetHeight], found = new Set();
      let most = 0;
      for (let width = whole + 1; width < 300; width += 4) { line.style.width = width + "px"; most = Math.max(most, line.offsetHeight / all); found.add(new Set([...time.getClientRects()].map((r) => r.top)).size); }
      return [most > 1, [...found]]`);
    assert.deepEqual(lines, [true, [1]]);
  });

  await scene("an idle agent is closed only after a yes, which says what ends with it", async () => {
    await run(`${resting} openedByApp(1); openedByApp(2, "shell"); openedByApp(3); rest(["A", 90, 900], ["B", 40, 640, { runs: ["next-server", "git"] }], ["C", 20, 300]);
      await till(() => $$(".row .name").length === 3 && $$("#side-tabs [role=tab]").length === 3); $$(".row .name").find((n) => n.textContent === "C").click(); await till(() => $$("#side-name")[0].textContent === "C"); ${automation}`);
    const said = () => run(`return [$$("#notice")[0].checkVisibility() && $$("#notice")[0].textContent, $$("#side-error")[0].textContent]`);
    const strip = () => run(`return $$("#side-tabs [role=tab]").map((n) => [n.querySelector(".tab-name").textContent, n.dataset.state])`);
    const stops = async () => (await called("stop")).length;
    /** Until the question about it is open. Answers what that says. */
    const asked = async (name) => { await closeOf(name); return question(`Close “${name}”?`); };
    const kept = "The conversation is kept and can be continued from Past.";
    const [changed, missing] = ["C: Its state has just changed, so nothing was done. Please look again.", "C: This tool was not found on this computer."];
    assert.deepEqual(await asked("A"), [kept, "Close"]);
    await decide(false);
    assert.equal(await stops(), 0, "Cancel means no");
    await asked("A");
    await decide(true);
    // With the moment since which it was idle, so that the app can see for itself that it still is.
    const [sinceA, sinceB] = await run(`return idles.map((one) => one.told.since)`);
    await shows(() => called("stop"), [{ key: "claude:A", remove: false, force: false, window: false, since: sinceA }]);
    await run(`on["terminal-ended"]({ payload: 1 }); idles.shift(); tell(); board()`);
    await shows(async () => [await strip(), await settingsAt()], [[["B", "idle"], ["C", "idle"]], [true, "automation"]], "its terminal goes with it, and Settings stays");
    // This one runs in the user's own shell, and does not end by itself.
    await run(`replies.stop = ({ force }) => (force ? Promise.resolve() : Promise.reject("stillRunning"))`);
    assert.deepEqual(await asked("B"), [`${kept} It still runs what it started: next-server, git. Closing usually ends that too.`, "Close"]);
    await decide(true);
    await question("It does not respond");
    await decide(true);
    await shows(async () => (await called("stop")).slice(1).map((c) => [c.key, c.force, c.since]), [["claude:B", false, sinceB], ["claude:B", true, sinceB]], "also with the second yes, which can come minutes later");
    await run(`idles.shift(); tell(); board(plain(2)); await till(() => $$(".row").length === 2); on["terminal-ended"]({ payload: 2 }); board()`);
    await shows(async () => (await strip()).map(([, state]) => state).sort(), ["ended", "idle"], "the shell was not closed: what it says at its own end can be read");
    // C is in the panel. What went wrong is still said over Settings, where the user looks.
    await asked("C");
    await run(`idles[0].seen.status = "busy"; board()`);
    await shows(idleNames, []);
    await decide(true);
    await shows(said, [changed, ""], "it has begun to work since the question came");
    assert.equal(await stops(), 3, "and nothing was asked of the app");
    // The page has not seen that, and the app has.
    await run(`idles[0].seen.status = "idle"; board(); replies.stop = () => Promise.reject("changed")`);
    await asked("C");
    await shows(said, [false, ""]);
    await decide(true);
    await shows(async () => [await stops(), await said()], [4, [changed, ""]]);
    assert.ok((await strip()).some(([name, state]) => name === "C" && state === "idle"), "its terminal is still there");
    await run(`replies.stop = () => Promise.reject("notInstalled")`);
    await asked("C");
    await decide(true);
    await shows(said, [missing, ""]);
    // That goes with the next thing that the user does there, or with Settings.
    await asked("C");
    await shows(said, [false, ""]);
    await decide(true);
    await shows(said, [missing, ""]);
    await click("#settings-nav [data-key=phone]");
    await shows(said, [false, ""], "another section");
    await run(automation);
    await asked("C");
    await decide(true);
    await shows(said, [missing, ""]);
    await click("#settings-done");
    await shows(said, [false, ""], "it is not on the board");
    await run(automation);
    await shows(idleNames, ["C"]);
    assert.deepEqual(await said(), [false, ""], "nor in Settings later");
    // Escape leaves Settings without a click there, which would take the message away by itself.
    await asked("C");
    await decide(true);
    await shows(said, [missing, ""]);
    await strike("Escape", 27);
    await shows(async () => [(await settingsAt())[0], ...await said()], [false, false, ""], "nor after Escape");
    await run(automation);
    await shows(idleNames, ["C"]);
    assert.deepEqual(await said(), [false, ""], "nor in Settings after that");
    // It can take seconds to fail. Whoever has left Settings by then sees it beside the agent.
    await run(`replies.stop = () => new Promise((_, no) => { window.refuse = () => no("notInstalled"); })`);
    await asked("C");
    await decide(true);
    await until(async () => assert.equal(await run(`return typeof window.refuse`), "function"));
    await click("#settings-done");
    await shows(async () => (await settingsAt())[0], false);
    await run(`refuse()`);
    await shows(said, [false, missing]);
    await run(automation);
    await run(`on["terminal-ended"]({ payload: 3 }); board()`);
    await until(async () => assert.ok((await strip()).some(([name, state]) => name === "C" && state === "ended"), "it was not closed, so its last words stay"));
    // Past has the conversations of three tools only.
    await run(`paths.gemini = "/h/bin/gemini"; rest(["G", 30, 300, { tool: "gemini" }])`);
    assert.equal((await asked("G"))[0], "Past has no conversations of this tool. The tool itself may have kept this one.");
    await decide(false);
  });

  await scene("all idle agents are closed with one yes, which says what that frees and ends", async () => {
    await run(`${resting} openedByApp(1); openedByApp(2); openedByApp(3); rest(["A", 90, 900], ["B", 40, 640, { runs: ["next-server", "git"] }], ["C", 20, 300, { runs: ["git"] }]); ${automation}`);
    const all = `$$("#idle-list .add button")[0]`;
    await shows(() => run(`return [${all}.checkVisibility(), ${all}.textContent]`), [true, "Close all"]);
    await run(`${all}.click()`);
    assert.deepEqual(await question("Close all 3 idle agents?"), ["This frees about 1.8 GB of memory. The conversations are kept and can be continued from Past. They still run what they started: next-server, git. Closing usually ends that too.", "Close"].with(1, "Close all"));
    await decide(false);
    assert.deepEqual(await called("stop"), [], "Cancel means no");
    const since = await run(`return idles.map((one) => one.told.since)`);
    await run(`${all}.click()`);
    await question("Close all 3 idle agents?");
    // One has got something to do since the question came. It goes on, and the page says so.
    await run(`idles[1].seen.status = "busy"; board()`);
    await decide(true);
    await shows(() => called("stop"), ["A", "C"].map((name, i) => ({ key: "claude:" + name, remove: false, force: false, window: false, since: since[i * 2] })));
    await shows(() => run(`return $$("#notice")[0].textContent`), "B: Its state has just changed, so nothing was done. Please look again.");
    await run(`idles.splice(1); tell(); board()`);
    await shows(() => run(`return [$$("#idle-list .pref").length, ${all}.checkVisibility()]`), [1, false], "for one there is its own button");
  });

  await scene("what an idle agent still runs is named in its line and in the question", async () => {
    const long = "a-program-with-a-name-of-sixty-characters-and-without-a-spac";
    assert.equal(long.length, 60);
    await run(`${resting} for (let id = 1; id <= 5; id++) openedByApp(id);
      rest(["none", 95, 900], ["one", 95, 900, { runs: ["next-server"] }], ["three", 95, 900, { runs: ["node", "git", "tail"] }], ["five", 95, 0, { runs: ["node", "git", "tail", "sleep", "make"] }], ["strange", 95, 900, { runs: ["${long}", "<b>x</b>"] }]);
      ${automation}`);
    const lines = async () => (await idleList()).map(([, line]) => line.split(" · ").slice(2));
    await shows(lines, [["900_MB"], ["900_MB", "runs next-server"], ["900_MB", "runs node, git_+1"], ["runs node, git_+3"], ["900_MB", `runs ${long}, <b>x</b>`]]);
    /** What the question about this one says, once it is open. */
    const asks = async (name, title = `Close “${name}”?`) => { await closeOf(name); return (await question(title))[0]; };
    const kept = "The conversation is kept and can be continued from Past.";
    for (const [name, runs] of [["none", ""], ["one", "next-server"], ["three", "node, git, tail"], ["five", "node, git, tail and 2 more"], ["strange", `${long}, <b>x</b>`]]) {
      assert.equal(await asks(name), runs ? `${kept} It still runs what it started: ${runs}. Closing usually ends that too.` : kept);
      await decide(false);
    }
    for (const width of [560, 861, 1280]) {
      await resize(width);
      await asks("strange");
      await shows(() => run(`return ["#settings-body", "#idle-list .pref:last-child", "#confirm", "#confirm-text"].filter((what) => $$(what)[0].scrollWidth > $$(what)[0].clientWidth)`), [], `${width}`);
      await decide(false);
    }
    await send("Emulation.clearDeviceMetricsOverride");
    assert.equal(await run(`return $$("#idle-list p b, #confirm b").length`), 0, "a name is never HTML");
    await run(`settings.lang = "zh"; board()`);
    await shows(lines, [["900_MB"], ["900_MB", "仍在執行 next-server"], ["900_MB", "仍在執行 node、git_+1"], ["仍在執行 node、git_+3"], ["900_MB", `仍在執行 ${long}、<b>x</b>`]]);
    assert.equal(await asks("five", "關閉「five」？"), "對話會保留，可以在「以前的對話」繼續。它啟動的程式仍在執行：node、git、tail 和另外 2 個。關閉後通常會一併結束。");
    await decide(false);
  });

  await scene("before an agent is forced to end the page says that what it started ends with it", async () => {
    await run(`${resting} openedByApp(1, "shell"); openedByApp(2, "shell"); rest(["with", 90, 900, { runs: ["next-server"] }], ["without", 80, 640]); board({ id: "other", job: "x" });
      replies.stop = () => Promise.reject("stillRunning"); ${automation}`);
    const plainly = "It did not end by itself within 6 seconds. Force it to end? Unsaved work can be lost.";
    const more = `${plainly} What it started ends with it.`;
    for (const [lang, close, still, name, text] of [["en", "Close “with”?", "It does not respond", "with", more], ["en", "Close “without”?", "It does not respond", "without", plainly],
      ["zh", "關閉「with」？", "它沒有回應", "with", "它在 6 秒內沒有自行結束。要強制結束嗎？未儲存的工作可能會失去。它啟動的程式也會一併結束。"]]) {
      await run(`settings.lang = "${lang}"; board({ id: "other", job: "x" })`);
      await closeOf(name);
      await question(close);
      await decide(true);
      assert.equal((await question(still))[0], text, `${name}, ${lang}`);
      await decide(false);
    }
    // The same agent, with Stop on the board. Of one that is not idle for long the app does not know what it runs.
    await run(`settings.lang = "en"; board({ id: "other", job: "x" }); $$("#settings-done")[0].click()`);
    for (const [name, text] of [["with", more], ["other", plainly]]) {
      await run(`const row = () => $$(".row").find((n) => n.querySelector(".name").textContent === "${name}"); await till(() => row()?.checkVisibility()); row().querySelector(".end").click()`);
      await question(`Stop “${name}”?`);
      await decide(true);
      assert.equal((await question("It does not respond"))[0], text, `${name}, from the board`);
      await decide(false);
    }
    // It works again by the second yes. It was asked to end once, so "nothing was done" would not be true.
    await run(`replies.stop = ({ force }) => Promise.reject(force ? "changed" : "stillRunning"); ${automation}`);
    for (const [lang, close, still, said] of [["en", "Close “with”?", "It does not respond", "with: It has begun to work again, so it was not forced to end."], ["zh", "關閉「with」？", "它沒有回應", "with：它又開始執行了，所以沒有強制結束。"]]) {
      await run(`settings.lang = "${lang}"; board({ id: "other", job: "x" })`);
      await closeOf("with");
      await question(close);
      await decide(true);
      await question(still);
      await decide(true);
      await shows(() => run(`return $$("#notice")[0].checkVisibility() && $$("#notice")[0].textContent`), said);
    }
  });

  await scene("that an agent did not end by itself is said also when another question is open by then", async () => {
    await run(`push({ id: "A", job: "a" }, { id: "B", job: "b" }); replies.stop = () => new Promise((_, no) => { window.late = () => no("stillRunning"); }); $$(".row .end")[0].click()`);
    await question("Stop “A”?");
    await decide(true);
    await run(`await till(() => window.late); $$(".row .end")[1].click()`);
    await question("Stop “B”?");
    await run(`late()`);
    await until(async () => assert.match(await run(`return $$("#notice")[0].checkVisibility() ? $$("#notice")[0].textContent : ""`), /It is still running and could not be ended\.$/));
    await question("Stop “B”?");
    await decide(false);
    assert.deepEqual((await called("stop")).map(({ key, force }) => [key, force]), [["claude:A", false]], "and nobody was forced to end");
  });

  /** What was refused, at the top of the window and in the panel. */
  const refusals = () => run(`const words = (what) => ($$(what)[0].checkVisibility() ? $$(what)[0].textContent : ""); return [words("#notice"), words("#side-error")]`);
  const cannot = "This session cannot be continued here.";
  await scene("what was refused is said in the panel of its conversation, and is over once the user has left that", async () => {
    const both = `push({ id: "A", job: "a" }, { id: "B", job: "b" })`;
    await run(`${both}; replies.open_here = async () => { throw "cannotContinue"; }`);
    for (const leaves of [`$$(".row .name")[1].click()`, `$$("#side-close")[0].click()`]) {
      await run(`await goOn(0)`);
      await shows(refusals, ["", cannot]);
      await run(both);
      assert.deepEqual(await refusals(), ["", cannot], "as long as the user stays there");
      await run(leaves);
      await shows(refusals, ["", ""], leaves);
    }
    await run(`$$(".row .name")[0].click()`);
    await shows(() => run(`return $$("#side-name")[0].textContent`), "A");
    assert.deepEqual(await refusals(), ["", ""], "nor is it there again");
  });

  await scene("a refusal that comes when another conversation is on the screen says whose it is", async () => {
    const both = `push({ id: "A", job: "a" }, { id: "B", job: "b" })`;
    /** The user wants to go on with A here, and is at B when the answer comes. */
    const refuses = (why, meanwhile = "") => run(`${both}; window.late = null; replies.open_here = () => new Promise((_, no) => { late = () => no("${why}"); }); await goOn(0); await till(() => late); $$(".row .name")[1].click(); ${meanwhile}; late()`);
    await refuses("cannotContinue");
    await shows(refusals, [`A: ${cannot}`, ""]);
    await run(`$$(".row .name")[0].click()`);
    await shows(refusals, ["", `A: ${cannot}`], "and moves to its panel");
    await run(`$$(".row .name")[1].click()`);
    await shows(refusals, ["", ""], "and has been seen there");
    await refuses("cannotContinue", `push({ id: "B", job: "b" })`);
    await shows(refusals, [`A: ${cannot}`, ""], "also when it is on the board no more");
    await refuses("accountsUnread", `window.unread = true; ${both}`);
    await shows(refusals, ["A: The accounts and the rules for folders could not be read, so nothing was done. Please try again in a moment.", ""]);
    await run(`unread = false; ${both}`);
    await shows(refusals, ["", ""], "they can be read now");
  });

  await scene("of two idle agents with the same name the list and the question say which is which", async () => {
    const x = "/h/<img src=x onerror=window.hacked=1>/shop";
    await run(`${resting} for (let id = 1; id <= 5; id++) openedByApp(id);
      rest(["1", 90, 0, { name: "", cwd: "/h/one/shop" }], ["2", 80, 0, { name: "", cwd: "${x}" }], ["3", 70, 0, { name: "", cwd: "/w/api" }], ["4", 60, 0, { name: "", cwd: "/w/api", tool: "codex" }], ["5", 50, 0, { name: "docs", cwd: "/w/docs" }]);
      ${automation}`);
    const [one, other] = ["~/one/shop", x.replace("/h", "~")];
    await shows(async () => (await idleList()).map(([name, line]) => [name, line.replace(/ · idle.*/, "")]), [["shop", `Claude Code · ${one}`], ["shop", `Claude Code · ${other}`], ["api", "Claude Code"], ["api", "Codex"], ["docs", "Claude Code"]], "the folder only where it says something");
    const names = [`shop · ${one}`, `shop · ${other}`, "api · Claude Code", "api · Codex", "docs"];
    await shows(() => run(`return $$("#idle-list .rows button").map((n) => n.getAttribute("aria-label"))`), names.map((name) => `Close ${name}`));
    for (const [i, name] of names.entries()) {
      await closeOf(i);
      await question(`Close “${name}”?`);
      assert.equal(await run(`return $$("#idle-list img, #confirm img").length`), 0, "a folder is never HTML");
      await decide(false);
    }
    // The message as well, and one that works counts too: the user sees it on the board.
    await run(`idles[1].seen.status = "busy"; board(); replies.stop = () => Promise.reject("notInstalled")`);
    await shows(idleNames, ["shop", "api", "api", "docs"]);
    await closeOf(0);
    await question(`Close “${names[0]}”?`);
    await decide(true);
    await shows(() => run(`return $$("#notice")[0].textContent`), `shop · ${one}: This tool was not found on this computer.`);
    // A long folder has room in the line and in the question.
    const long = `/w/${"folder".repeat(30)}/shop`;
    await run(`idles[0].seen.cwd = "${long}"; board()`);
    await until(async () => assert.ok((await idleList())[0][1].includes(long), "the line has the long folder"));
    for (const width of [560, 1280]) {
      await resize(width);
      await closeOf(0);
      await question(`Close “shop · ${long}”?`);
      await shows(() => run(`return ["#settings-body", "#idle-list .pref", "#confirm", "#confirm-h"].filter((what) => $$(what)[0].scrollWidth > $$(what)[0].clientWidth)`), [], `${width}`);
      await decide(false);
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a folder or a program with quotation marks in its name leaves every Close button in its place", async () => {
    const marked = [`「${"資料夾".repeat(20)}」`, `“${"folder".repeat(20)}”`];
    await run(`${resting} openedByApp(1); openedByApp(2); openedByApp(3); openedByApp(9);
      replies.activity = async () => ${JSON.stringify(marked)}.map((name) => ({ at: Date.now(), kind: "unsent", name, tool: "claude", folder: "/w/" + name, why: name }));
      on.noted({ payload: null });
      window.named = (folder, runs) => { rest(["1", 90, 900, { name: "", cwd: "/w/" + folder + "/shop" }], ["2", 80, 640, { name: "", cwd: "/w/shop" }], ["three", 70, 300, { runs: [runs, "git"] }]); board({ id: "beside", terminal: 9 }); };
      named("old", "node"); ${automation}`);
    /** Of each Close: how far it is from the right end of the lines, how wide it is, and whether it can be seen in full. */
    const buttons = () => run(`const body = $$("#settings-body")[0], end = body.getBoundingClientRect().left + body.clientWidth, right = $$("#idle-list .rows")[0].getBoundingClientRect().right;
      return $$("#idle-list .rows button").map((n) => { const r = n.getBoundingClientRect(); return [Math.round(right - r.right), Math.round(r.width), r.right <= end && n.scrollWidth <= n.clientWidth]; })`);
    const wide = (...what) => run(`return ${JSON.stringify(what)}.filter((what) => $$(what).some((n) => n.scrollWidth > n.clientWidth))`);
    const place = await until(async () => { const all = await buttons(); assert.equal(all.length, 3); return all; });
    assert.ok(place.every(([, , whole]) => whole));
    for (const beside of [false, true]) {
      if (beside) await run(`$$("#settings-done")[0].click(); $$(".row .name").find((n) => n.textContent === "beside").click(); await till(() => $$("#side-name")[0].checkVisibility()); ${automation}`);
      for (const width of [560, 861, 1280]) {
        await resize(width);
        for (const name of marked) for (const [folder, program] of [[name, "node"], ["old", name]]) {
          await run(`named("${folder}", "${program}")`);
          const where = `${width}, ${beside ? "beside an agent" : "alone"}, ${program === name ? "a program" : "a folder"}: ${name.slice(0, 4)}`;
          await until(async () => assert.ok((await idleList()).some(([, line]) => line.includes(name)), `the line has the name: ${where}`));
          await shows(buttons, place, where);
          assert.deepEqual(await wide("#settings-body", "#idle-list .rows", "#did .rows"), [], where);
        }
      }
    }
    // The question has these names too.
    await resize(560);
    for (const name of marked) {
      await run(`named("${name}", "${name}")`);
      for (const [i, title] of [`Close “shop · /w/${name}/shop”?`, , "Close “three”?"].entries()) if (title) {
        await until(async () => assert.ok((await idleList())[i][1].includes(name)));
        await closeOf(i);
        await question(title);
        await shows(() => wide("#confirm", "#confirm-h", "#confirm-text"), [], title);
        await decide(false);
      }
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("who closes one idle agent after the other with the keyboard goes on from the next line", async () => {
    await run(`${resting} for (let id = 1; id <= 5; id++) openedByApp(id);
      rest(["a", 90, 900], ["b", 80, 640], ["c", 70, 300], ["d", 60, 300], ["e", 50, 300]);
      window.one = (name) => idles.find((one) => one.seen.id === name);
      window.busy = (name) => { one(name).seen.status = "busy"; board(); };
      window.gone = (name) => { const { terminal } = one(name).seen; idles = idles.filter((other) => other !== one(name)); on["terminal-ended"]({ payload: terminal }); tell(); board(); };
      window.go = (name) => $$("#idle-list .pref").find((n) => n.querySelector("b").textContent === name).querySelector("button").focus();
      await till(() => $$(".row .name").length === 5); $$(".row .name").find((n) => n.textContent === "a").click(); await till(() => $$("#side-name")[0].textContent === "a"); ${automation}`);
    await shows(idleNames, ["a", "b", "c", "d", "e"]);
    const enter = () => send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13 });
    /** Where the keyboard is: at which agent, or at what else. */
    const at = () => run(`const has = document.activeElement; return has === document.body ? "nowhere" : (has.closest("#idle-list .pref")?.querySelector("b") ?? has).textContent`);
    /** Enter on Close, and then on yes. */
    const byKeys = async (name) => {
      await enter();
      await question(`Close “${name}”?`);
      await run(`$$("#confirm-yes")[0].focus()`);
      await closes(enter);
      await until(async () => assert.equal((await called("stop")).at(-1)?.key, `claude:${name}`));
    };
    await run(`go("b")`);
    await byKeys("b");
    await shows(at, "b", "until it has ended");
    await run(`gone("b")`);
    await shows(at, "c", "the next one");
    await enter();
    await question("Close “c”?");
    await run(`busy("c")`);
    await shows(idleNames, ["a", "d", "e"]);
    await closes(() => strike("Escape", 27));
    await shows(at, "d", "it has begun to work while the question was open");
    await run(`go("e"); busy("e")`);
    await shows(at, "d", "there is none after it");
    await run(`gone("d")`);
    await shows(at, "a");
    await byKeys("a");
    await run(`gone("a")`);
    await shows(at, "Idle terminals", "none is left, and its terminal was the one in the panel");
    // Who is somewhere else stays there.
    await run(`rest(["f", 90, 900], ["g", 80, 640])`);
    await shows(idleNames, ["f", "g"]);
    await run(`$$("#settings-done")[0].focus(); gone("f")`);
    await shows(idleNames, ["g"]);
    assert.equal(await at(), "Done");
  });

  // The browser says with its next frame that a dialog has closed. By then the user can be at the next question. Here
  // that word is held, so each of these orders is exact, however fast this computer is.
  await scene("each question gets the answer that was given to it, once, whenever the browser says that it has closed", async () => {
    await send("Emulation.setUserAgentOverride", { userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)", platform: "MacIntel" });
    await run(`window.old = true`);
    await send("Page.reload");
    await until(async () => assert.ok(await run(`return !window.old && Boolean(window.on?.["quit-asked"])`), "the page is there again"));
    await run(`window.ends = []; window.ended = 0;
      addEventListener("close", (event) => { if (event.told) return; event.stopImmediatePropagation(); ends.push(event.target); ended++; }, true);
      /** The browser says it now of the one that closed first. */
      window.tellOne = () => { const event = new Event("close"); event.told = true; ends.shift().dispatchEvent(event); };`);
    /** Ends the open question, until the browser would have said so. */
    const ends = async (act) => {
      const before = await run(`return ended`);
      await act();
      await run(`await till(() => ended === ${before + 1})`);
    };
    const presses = (value) => ends(() => run(`$$('dialog[open] button[value="${value}"]')[0].click()`));
    const idle = (name) => async () => { await closeOf(name); await question(`Close “${name}”?`); };
    const steps = {
      A: idle("A"), B: idle("B"), C: idle("C"),
      // One that waits in the line, and has a first message.
      L: async () => { await run(`$$("#queue button")[1].click()`); await question("Take “Claude Code, /w/line” out of the line?"); },
      quits: async () => { await run(`on["quit-asked"]({ payload: { open: 3, waiting: 0 } })`); await question("Quit Bellboard and close 3 terminals?"); },
      closes: async () => { await run(`on["close-asked"]({ payload: "ask" })`); await until(async () => assert.ok(await run(`return $$("#closing")[0].open`))); },
      yes: () => presses("yes"), no: () => presses(""), quit: () => presses("quit"), stay: () => presses("stay"),
      escape: () => ends(() => strike("Escape", 27)),
      told: () => run(`tellOne()`),
    };
    /** What the page has asked the app to do since: whom to stop, to quit, or to hide the window. */
    const done = async () => { await called("stop"); return run(`return calls.flatMap(([c, { key }]) => (c === "stop" ? [key.split(":")[1]] : c === "queue_remove" ? ["L"] : c === "quit" || c === "hide" ? [c] : [])).join(" ")`); };
    const play = async (order, expected) => {
      await run(`calls.length = 0`);
      for (const step of order.split(" ")) await steps[step]();
      assert.equal(await done(), expected, order);
      assert.deepEqual(await run(`return [ends.length, $$("dialog[open]").length]`), [0, 0], `${order}: nothing is left`);
    };

    // The box in the question is a part of the answer. The next question has it ticked again.
    await run(`openedByApp(1); openedByApp(2); openedByApp(3); push({ id: "one" }, { id: "two" }); await till(() => $$(".row .end").length === 2)`);
    const stops = async (i, name) => { await run(`$$(".row .end")[${i}].click()`); await question(`Stop “${name}”?`); return run(`return [$$("#confirm-check")[0].checkVisibility(), $$("#confirm-box")[0].checked]`); };
    const box = () => run(`$$("#confirm-box")[0].click()`);
    for (const [first, then] of [[true, false], [false, true]]) {
      await run(`calls.length = 0`);
      assert.deepEqual(await stops(0, "one"), [true, true]);
      if (!first) await box();
      await steps.yes();
      assert.deepEqual(await stops(1, "two"), [true, true]);
      if (!then) await box();
      await steps.no();
      await steps.told();
      await steps.told();
      assert.deepEqual((await called("stop")).map((c) => [c.key, c.window]), [["claude:one", first]]);
    }

    await run(`${resting} rest(["A", 90, 900], ["B", 80, 640], ["C", 70, 300]); on.auto({ payload: { idle: idles.map((one) => one.told), queue: [{ id: 1, tool: "claude", folder: "/w/line", account: null, since: Date.now(), why: "most", schedule: null, phone: false, first: "go on" }], load: null, held: "most", working: 3 } }); ${automation}`);
    for (const [order, expected] of [
      // One question after the other, as it is on a fast computer.
      ["A yes told", "A"], ["A no told", ""], ["A escape told", ""], ["A no told A yes told", "A"], ["A no told B yes told", "B"], ["A yes told B no told", "A"],
      // The second one comes before the browser has said that the first one has closed,
      ["A no B yes told told", "B"], ["A escape B yes told told", "B"], ["A yes B no told told", "A"], ["A yes B escape told told", "A"], ["A yes B yes told told", "A B"], ["A no B no told told", ""], ["A no A yes told told", "A"],
      // which it does while the second one is open.
      ["A no B told yes told", "B"], ["A escape B told yes told", "B"], ["A yes B told no told", "A"], ["A yes B told escape told", "A"], ["A yes B told yes told", "A B"], ["A no B told no told", ""], ["A no A told yes told", "A"],
      ["A no B yes C no told told told", "B"], ["A yes B no C yes told told told", "A C"], ["A no B no C told yes told told", "C"], ["A yes B told no C told yes told", "A C"],
      // About other things than the first one.
      ["L yes told", "L"], ["L no told", ""], ["L no A yes told told", "A"], ["L yes A no told told", "L"], ["A no L told yes told", "L"], ["A yes L told no told", "A"], ["L no L yes told told", "L"], ["L yes quits told no told", "L"], ["closes no L yes told told", "L"],
      ["A no quits yes told told", "quit"], ["A yes quits told no told", "A"], ["quits no A yes told told", "A"], ["quits yes A told no told", "quit"],
      // The one about the window that closes has a dialog of its own.
      ["closes stay told", "hide"], ["closes no told", ""], ["closes no closes quit told told", "quit"], ["closes no closes told quit told", "quit"], ["closes stay closes told no told", "hide"], ["closes stay closes told quit told", "hide quit"], ["closes no A yes told told", "A"], ["A no closes quit told told", "quit"],
    ]) await play(order, expected);
    await send("Emulation.setUserAgentOverride", { userAgent: "" });
  });

  await scene("two questions within one frame: the Cancel to the first is not the yes to the second", async () => {
    await run(`${resting} openedByApp(1); openedByApp(2); rest(["A", 90, 900], ["B", 80, 640]); ${automation}`);
    await shows(idleNames, ["A", "B"]);
    const both = (first, second) => run(`calls.length = 0; const [a, b] = $$("#idle-list button"), press = (value) => $$('#confirm button[value="' + value + '"]')[0].click();
      await framed(); a.click(); press("${first}"); b.click(); press("${second}"); await framed()`);
    for (const [first, second, expected] of [["", "yes", ["claude:B"]], ["yes", "", ["claude:A"]], ["yes", "yes", ["claude:A", "claude:B"]], ["", "", []]]) {
      await both(first, second);
      assert.deepEqual((await called("stop")).map((c) => c.key), expected, `"${first}", then "${second}"`);
    }
  });

  await scene("Settings has a log of what Bellboard did by itself, in words", async () => {
    await run(`const at = (days) => { const day = new Date(); day.setHours(9, 5, 0, 0); day.setDate(day.getDate() - days); return day.getTime(); };
      window.entry = (days, kind, more) => ({ at: at(days), kind, name: "fix it", tool: "claude", folder: "/h/shop", why: "", ...more });
      push(); ${automation}`);
    const log = () => run(`return $$("#did .did").map((n) => [...n.querySelectorAll(".at, p")].map((part) => part.textContent))`);
    const words = () => run(`return $$("#did > h3, #did > .small").filter((n) => n.checkVisibility()).map((n) => n.textContent)`);
    await shows(async () => [await log(), await words()], [[], ["What Bellboard did by itself", "Nothing yet."]]);
    const x = "<img src=x onerror=window.hacked=1>";
    await run(`replies.activity = async () => [entry(0, "unsent", { why: "asking" }), entry(1, "later", { name: "", tool: "codex", folder: "/w/api", why: "code" }), entry(40, "unsent", { name: "${x}", why: "a.newer code" })];
      on.noted({ payload: null })`);
    const [first, second, third] = await until(async () => { const lines = await log(); assert.equal(lines.length, 3, "the page asks for it again when there is something new"); return lines; });
    assert.deepEqual(first, ["Today 09:05", 'The first message for "fix it" was not sent. The agent was asking a question.', "Claude Code · ~/shop"]);
    assert.deepEqual(second, ["Yesterday 09:05", "api", "Codex · /w/api"], "of a kind that this page has no words for");
    assert.match(third[0], /^\w{3} \d{1,2} 09:05$/);
    assert.deepEqual([third[1], await run(`return [$$("#settings-body img").length, window.hacked ?? 0]`)], [`The first message for "${x}" was not sent. a.newer code`, [0, 0]]);
    assert.deepEqual(await words(), ["What Bellboard did by itself"]);
    await run(`window.changes = 0; new MutationObserver((all) => { changes += all.length; }).observe($$("#did")[0], { subtree: true, childList: true, characterData: true, attributes: true }); push(); push({ id: "A" })`);
    await shows(() => run(`return $$(".row .name").map((n) => n.textContent)`), ["A"], "the page has been drawn");
    assert.deepEqual([await run(`return changes`), (await called("activity")).length], [0, 2], "it is neither drawn nor asked for with the page");
    await run(`settings.lang = "zh"; push()`);
    await shows(async () => [(await log())[0], await words()], [["今日 09:05", "給「fix it」的第一則訊息沒有送出。當時 agent 正在提問。", "Claude Code · ~/shop"], ["Bellboard 自行做過的事"]]);
  });

  await scene("the log says what became of the agents that waited, with the last words of one that nobody has seen", async () => {
    const x = "<img src=x onerror=window.hacked=1>";
    const last = [`  ${x}`, "", "Please sign in: run /login", "a word ".repeat(60)].join("\n");
    await run(`window.entry = (kind, why, more) => ({ at: Date.now(), kind, name: "", tool: "claude", folder: "/h/shop", why, ...more });
      replies.activity = async () => [entry("started", "queue"), entry("skipped", "noFolder"), entry("skipped", "notInstalled"), entry("skipped", "noAccount"), entry("skipped", "tooLong"), entry("skipped", "failed"),
        entry("ended", ${JSON.stringify(last)}), entry("ended", "gone"), entry("ended", "")];
      push(); on.noted({ payload: null }); ${automation}`);
    const log = () => run(`return $$("#did .did").map((n) => [n.querySelector("p").textContent, n.querySelector("pre")?.textContent ?? null])`);
    const seen = '"shop" ended before its terminal was ever shown.';
    await shows(log, [['"shop" was started. It had waited in line until there was room.', null], ...["Its folder was not there.", "Its tool was not found.", "The folder of its account was not there.", "Its first message was too long.", "Its terminal could not be opened."].map((why) => [`"shop" was not started. ${why}`, null]),
      [`${seen} The last of what stood in it:`, last], [`${seen} The last of what stood in it:`, "gone"], [seen, null]], "what a program has written is never one of the app's own codes");
    assert.deepEqual(await run(`const node = $$("#did pre")[0], { fontFamily, whiteSpace } = getComputedStyle(node); return [$$("#did img").length, window.hacked ?? 0, fontFamily === getComputedStyle($$("#terms")[0]).getPropertyValue("--code").trim() || /mono/i.test(fontFamily), whiteSpace]`), [0, 0, true, "pre-wrap"], "in the type of a terminal, and never HTML");
    for (const width of [560, 1280]) {
      await resize(width);
      await shows(() => run(`return ["#settings-body", "#did .rows", "#did pre"].filter((what) => $$(what)[0].scrollWidth > $$(what)[0].clientWidth)`), [], `${width}`);
    }
    await send("Emulation.clearDeviceMetricsOverride");
    await run(`settings.lang = "zh"; push()`);
    await shows(async () => (await log()).map(([words]) => words).filter((_, i) => [0, 1, 6].includes(i)), ["開啟了「shop」。它一直輪候，直至有空位。", "沒有開啟「shop」。當時找不到它的資料夾。", "「shop」的 Terminal 還未顯示過，它便已結束。它最後的畫面是："]);
  });

  await scene("the log names the account that an agent was started with, and none where it knows none", async () => {
    await run(`${accounts} const entry = (kind, more) => ({ at: Date.now(), kind, name: "", tool: "claude", folder: "/h/shop", why: "", ...more });
      replies.activity = async () => [entry("started", { why: "schedule", account: "work" }), entry("started", { why: "queue", account: "" }), entry("started", { why: "schedule" }), entry("skipped", { why: "noFolder" }), entry("started", { why: "queue", tool: "codex", account: "" })];
      push(); on.noted({ payload: null }); ${automation}`);
    const about = () => run(`return $$("#did .did").map((n) => n.lastElementChild.lastElementChild.textContent)`);
    await shows(about, ["Claude Code · work · ~/shop", "Claude Code · usual account · ~/shop", "Claude Code · ~/shop", "Claude Code · ~/shop", "Codex · ~/shop"], "the third is from an older version, and of Codex there is only one account");
    // The list is seldom drawn. That there is only one account now is a reason to.
    await run(`madeAccounts.splice(1, 1); push()`);
    await shows(async () => (await about()).slice(0, 2), ["Claude Code · work · ~/shop", "Claude Code · ~/shop"], "that of an account which is gone is still said, and with one there is nothing to tell apart");
  });

  // ---- the line for new agents

  /** `news({ … })`: what the app says of its line now. `waits([folder, more], …)`: these wait in it. `holds(why, more)`: from
   *  now on the app holds each new agent and has the user asked, and puts it in the line when they want that. */
  const full = `window.now = { idle: [], queue: [], load: null, held: null, working: 0 };
    replies.get_auto = async () => structuredClone(now);
    window.news = (more) => { Object.assign(now, more); on.auto({ payload: structuredClone(now) }); };
    window.given = 0;
    window.waiting = ([folder, more]) => ({ id: ++given, tool: "claude", folder, account: null, since: Date.now() - 125_000, why: "most", schedule: null, phone: false, ...more });
    window.waits = (...list) => news({ held: "most", queue: list.map(waiting) });
    window.holds = (held, more) => {
      Object.assign(now, { held, working: 3, ...more });
      replies.open_here = async ({ what, line }) => {
        if (line === false) return ++made;
        if (!line) throw "held";
        const { tool, folder, account, phone, first } = what.new;
        news({ queue: [...now.queue, waiting([folder.replace("~", "/h"), { tool, account: account || null, why: held, phone, ...(first && { first }) }])] });
        throw "queued";
      };
    };
    settings.mostWorking = 3;`;
  const pressEnter = (more) => send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13, ...more });
  /** Opens the dialog for this folder and presses Open there. */
  const opens = (folder = "/w/shop") => run(`$$(".bar [data-new]")[0].click(); $$("#folder")[0].value = "${folder}"; $$("#new-start")[0].click()`);
  /** The foot of that dialog: whether it is open, why the app would hold the agent, the buttons, and what has the focus. */
  const foot = () => run(`const why = $$("#held-why")[0]; return [$$("#new")[0].open, why.checkVisibility() ? why.textContent : "", $$("#new-foot .actions button").filter((n) => n.checkVisibility()).map((n) => n.textContent), document.activeElement.id]`);
  const heldFor = (why) => [true, why, ["Cancel", "Start anyway", "Wait in line"], "held-wait"];
  const over = "3 agents are working, your limit is 3.";
  /** What the page has asked the app to open, by what it said about the line. */
  const answers = async () => (await called("open_here")).map((c) => c.line);
  /** Those in the line, as it is on the screen: the folder, the marks beside it, and what is under them. */
  const inLine = () => run(`return $$("#queue .pref").filter((n) => n.checkVisibility()).map((n) => [n.querySelector("b").textContent, [...n.querySelectorAll(".tag")].filter((tag) => tag.checkVisibility()).map((tag) => tag.textContent), n.querySelector(".small").textContent.replaceAll("\\u00a0", " ")])`);
  const whoWaits = async () => (await inLine()).map(([folder]) => folder);
  /** What the bar says of them, or null. */
  const barSays = () => run(`const node = $$("#in-line")[0]; return node.checkVisibility() ? node.textContent : null`);
  /** Whether all of something can be seen: nothing cuts it off, and nothing lies over it. */
  const sees = `const sees = (node) => { const { left, right, top, bottom } = node.getBoundingClientRect(), [x, y] = [(left + right) / 2, (top + bottom) / 2];
    return [[left + 1, y], [right - 1, y], [x, top + 1], [x, bottom - 1]].every(([x, y]) => node.contains(document.elementFromPoint(x, y))); };`;

  await scene("a new agent that would be held is a question in the dialog, and nothing starts before the answer", async () => {
    await run(`${full}paths.antigravity = "/h/bin/agy"; holds("most"); push({ id: "A" })`);
    await opens();
    await shows(foot, heldFor(over));
    assert.deepEqual(await answers(), [null]);
    assert.deepEqual(await run(`const [has, why] = [document.activeElement, $$("#held-why")[0]]; return [$$(".term").length, $$("#side")[0].checkVisibility(), document.getElementById(has.getAttribute("aria-describedby")) === why, $$("#held-anyway")[0].getAttribute("aria-describedby")]`), [0, false, true, "held-why"], "nothing has moved behind it, and who cannot see it hears why");
    // In a field Enter means Open, and that is no answer.
    await run(`$$("#folder")[0].focus()`);
    await pressEnter();
    await run(`$$("#new-form")[0].requestSubmit()`);
    assert.deepEqual([await answers(), await foot()], [[null], [...heldFor(over).slice(0, 3), "folder"]]);
    await run(`$$("#held-anyway")[0].focus()`);
    await strike("Escape", 27);
    await shows(async () => [(await foot())[0], await whoWaits(), await answers()], [false, [], [null]], "Escape is neither of the two");
    await run(`$$(".bar [data-new]")[0].click()`);
    await shows(foot, [true, "", ["Cancel", "Open Claude Code"], "folder"], "the next time it begins anew");
    await click("#new-cancel");

    for (const [held, more, lang, words] of [["memory", { load: { cpu: 20, mem: 92 } }, "en", "Memory is nearly full (92%)."], ["cpu", { load: { cpu: 88, mem: 50 } }, "en", "The processor is busy (88%)."], ["most", { working: 1 }, "en", "1 agent is working, your limit is 3."],
      ["most", {}, "zh", "有 3 個 agent 正在執行，你的上限是 3 個。"], ["memory", { load: { cpu: 20, mem: 92 } }, "zh", "記憶體快要用盡（92%）。"], ["cpu", { load: { cpu: 88, mem: 50 } }, "zh", "處理器正忙（88%）。"]]) {
      await run(`holds("${held}", ${JSON.stringify(more)}); settings.lang = "${lang}"; push({ id: "A" })`);
      await opens();
      await shows(async () => (await foot()).slice(1), [words, lang === "en" ? heldFor("")[2] : ["取消", "仍要開啟", "加入輪候"], "held-wait"]);
      await strike("Escape", 27);
    }

    // Wait in line: the same agent, with all that the user has chosen for it.
    await run(`holds("most"); settings.lang = "en"; push({ id: "A" }); calls.length = 0; $$(".bar [data-new]")[0].click(); $$("#folder")[0].value = "~/shop"; $$("#first")[0].value = "fix it"; $$("#phone")[0].click(); $$("#new-start")[0].click()`);
    await shows(foot, heldFor(over));
    await pressEnter();
    await shows(async () => [(await foot())[0], await inLine(), await barSays()], [false, [["~/shop", ["Claude Code", "On the phone"], "waiting for 2 min · starts when fewer than 3 are working"]], "1 in line"]);
    const [asked, given] = await called("open_here");
    assert.deepEqual([asked.line, given.line, given.what], [null, true, asked.what]);
    assert.deepEqual(given.what, { new: { tool: "claude", folder: "~/shop", account: "", phone: true, first: "fix it" } });
    assert.deepEqual(await run(`return [$$("#side")[0].checkVisibility(), $$("#first")[0].value, JSON.parse(localStorage.getItem("folders"))[0]]`), [false, "", "/h/shop"], "it has the message now");

    // Start anyway: as every other start.
    await run(`calls.length = 0`);
    await opens();
    await shows(foot, heldFor(over));
    await click("#held-anyway");
    await terminalHasKeys();
    assert.deepEqual([await answers(), (await foot())[0], await whoWaits()], [[null, false], false, ["~/shop"]]);
    await run(`localStorage.clear()`);
  });

  await scene("whatever the user changes in the dialog takes the question back, and the box for the phone goes with the answer", async () => {
    await run(`${full}localStorage.setItem("folders", '["/w/old"]'); window.old = true`);
    await send("Page.reload");
    await until(async () => assert.ok(await run(`return !window.old && Boolean(window.on?.["quit-asked"])`), "the page is there again"));
    await run(`${accounts} ${full} holds("most"); push({ id: "A" })`);
    const usual = (tool = "Claude Code") => [true, "", ["Cancel", `Open ${tool}`]];
    await opens();
    for (const [change, tool, back = ""] of [
      [async () => { await run(`$$("#folder")[0].focus()`); await press("x"); }],
      [async () => { await run(`$$("#first")[0].focus()`); await press("x"); }],
      [() => run(`$$("#tools input")[1].click()`), "Codex", `$$("#tools input")[0].click()`],
      [() => run(`$$("#outside")[0].click()`), undefined, `$$("#outside")[0].click()`],
      [() => run(`$$("#folders button")[0].click()`)],
      [() => run(`const node = $$("#account")[0]; node.value = "work"; node.dispatchEvent(new Event("input", { bubbles: true })); node.dispatchEvent(new Event("change", { bubbles: true }))`)],
    ]) {
      await shows(foot, heldFor(over), `before ${change}`);
      await change();
      await shows(async () => (await foot()).slice(0, 3), usual(tool), String(change));
      await run(`${back}; $$("#new-start")[0].click()`);
    }
    await shows(foot, heldFor(over));
    assert.deepEqual((await answers()).filter((one) => one !== null), [], "a change is no answer");
    await click("#phone");
    await shows(async () => (await foot()).slice(0, 2), [true, over], "who may see it does not change whether there is room");
    await click("#held-wait");
    await shows(async () => [(await foot())[0], (await called("open_here")).at(-1).what.new.phone, (await inLine())[0]?.[1]], [false, true, ["Claude Code · work", "On the phone"]]);
    await run(`localStorage.clear()`);
  });

  await scene("neither the second half of a double click nor a key that is held down answers the question", async () => {
    await run(`${full}holds("most"); push({ id: "A" })`);
    await opens();
    await shows(foot, heldFor(over));
    // "Wait in line" stands where Open was.
    const [x, y] = await run(`const r = $$("#held-wait")[0].getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]`);
    for (const type of ["mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 2 });
    for (let i = 0; i < 3; i++) await pressEnter({ autoRepeat: true });
    assert.deepEqual([await answers(), await foot()], [[null], heldFor(over)]);
    await click("#held-wait");
    await shows(whoWaits, ["/w/shop"], "and a click does");
    assert.deepEqual(await answers(), [null, true]);
  });

  await scene("what the app says when it is asked counts, and not what the page knows", async () => {
    // Between the refusal and the page's question why, there was room.
    await run(`${full}window.refusals = 2; replies.open_here = async () => { if (refusals-- > 0) throw "held"; return ++made; }; push({ id: "A" })`);
    await opens();
    await terminalHasKeys();
    assert.deepEqual([await answers(), (await foot())[0]], [[null, null, null], false], "it is asked again");
    // It never says why. Then it is an error like others, and not a circle.
    await run(`refusals = 1e9; calls.length = 0`);
    await opens();
    await until(async () => assert.equal(await run(`return $$("#new")[0].open && $$("#new-error")[0].textContent`), "Could not open a terminal."));
    assert.ok((await answers()).length < 10);
    await click("#new-cancel");
    // The page has not heard yet that the user wants to be warned, and has made room for the terminal already.
    await run(`holds("memory", { load: { cpu: 20, mem: 92 } }); settings.mostWorking = 0; push({ id: "A" }); $$(".row .name")[0].click(); calls.length = 0`);
    await opens();
    await shows(foot, heldFor("Memory is nearly full (92%)."));
    assert.equal(await run(`return $$("#side-name")[0].textContent`), "A", "what was there before is there again");
    await strike("Escape", 27);
    // What is wrong with it is said as always, also with the answer.
    await run(`holds("most"); settings.mostWorking = 3; push({ id: "A" })`);
    await opens();
    await shows(foot, heldFor(over));
    await run(`replies.open_here = async () => { throw "noFolder"; }`);
    await click("#held-wait");
    await until(async () => assert.match(await run(`return $$("#new-error")[0].textContent`), /was not found/));
    assert.deepEqual(await foot(), [true, "", ["Cancel", "Open Claude Code"], "folder"]);
    // Whoever has closed the dialog while the app was looking is not asked any more.
    await run(`replies.open_here = () => new Promise((_, no) => { window.refuse = () => no("held"); }); $$("#new-start")[0].click(); await till(() => window.refuse)`);
    await strike("Escape", 27);
    await run(`refuse(); await till(() => !$$("#new-start")[0].disabled)`);
    assert.equal((await foot())[0], false, "and can begin again");
  });

  await scene("where the system has a word of its own for the memory, the question says that and no number", async () => {
    await run(full);
    for (const [held, load, lang, words] of [["memory", { cpu: 20, mem: 40, pressure: 2 }, "en", "macOS says that memory is under pressure."], ["memory", { cpu: 20, mem: 95, pressure: 4 }, "en", "macOS says that memory is under pressure."], ["cpu", { cpu: 88, mem: 95, pressure: 1 }, "en", "The processor is busy (88%)."],
      ["memory", { cpu: 20, mem: 40, pressure: 2 }, "zh", "macOS 表示記憶體壓力偏高。"], ["cpu", { cpu: 88, mem: 95, pressure: 1 }, "zh", "處理器正忙（88%）。"]]) {
      await run(`holds("${held}", { load: ${JSON.stringify(load)} }); settings.lang = "${lang}"; push({ id: "A" })`);
      await opens();
      await shows(async () => (await foot())[1], words, `${held}, ${lang}`);
      await strike("Escape", 27);
    }
  });

  await scene("in every window the question is in sight as a whole, with the words for the phone", async () => {
    await run(`localStorage.setItem("folders", JSON.stringify(Array.from({ length: 6 }, (_, i) => "/w/some-project-" + i))); localStorage.setItem("tool", "claude"); window.old = true`);
    await send("Page.reload");
    await until(async () => assert.ok(await run(`return !window.old && Boolean(window.on?.["quit-asked"])`)));
    await run(`${full}madeAccounts = [{ id: "claude", tool: "claude", name: "", email: "me@example.com", plan: "", limits: [], chosen: true, signedIn: true, at: 1 }]; paths = Object.fromEntries(["claude", "codex", "antigravity", "grok", "gemini", "copilot"].map((id) => [id, "/h/bin/" + id]))`);
    for (const lang of ["en", "zh"]) for (const [width, height] of [[560, 420], [1000, 600], [1280, 820]]) for (const on of [true, false]) {
      await resize(width, height);
      for (const [held, more = ""] of [["most"], ["memory"], ["memory", ", pressure: 2"], ["cpu"]]) {
        const where = `${width}x${height} ${lang}, ${held}${more}, ${on}`;
        await run(`holds("${held}", { working: 24, load: { cpu: 100, mem: 100${more} } }); settings.lang = "${lang}"; settings.phoneNew = ${on}; push({ id: "a" })`);
        await opens();
        await shows(() => run(`${sees} const parts = ["#held-why", "#held-anyway", "#held-wait", "#new-cancel", "#phone-check", ...(${on} ? ["#phone-hint"] : [])].map((what) => $$(what)[0]);
          return [parts.map((n) => Boolean(n.textContent) && sees(n)), document.activeElement.id, $$("#held-why, #new-foot .actions button").filter((n) => n.checkVisibility() && n.scrollWidth > n.clientWidth).length]`), [Array(on ? 6 : 5).fill(true), "held-wait", 0], where);
        // What was asked for can still be reached above it.
        await run(`$$("#folder")[0].focus()`);
        await shows(() => run(`${sees} return sees(document.activeElement)`), true, `${where}: the folder`);
        await strike("Escape", 27);
      }
    }
    await run(`localStorage.clear()`);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("after Wait in line the line is on the screen, wherever the user was", async () => {
    await run(`${full}holds("most"); openedByApp(1); window.board = () => push({ id: "A", terminal: 1 }, ...Array.from({ length: 30 }, (_, i) => ({ id: "b" + i }))); board()`);
    const waits = async (why) => {
      await opens();
      await shows(foot, heldFor(over));
      const before = (await run(`return now.queue.length`));
      await click("#held-wait");
      await until(async () => assert.deepEqual(await run(`${sees} const line = $$("#queue .pref").at(-1); return [now.queue.length, Boolean(line) && sees(line.querySelector("b"))]`), [before + 1, true], why));
    };
    await run(`$$("#main")[0].scrollTop = 1e4`);
    await waits("far down on the board");
    await run(`on["settings-asked"]({ payload: "general" })`);
    await waits("in Settings");
    await run(`$$("#past-toggle")[0].click()`);
    await shows(whoWaits, [], "the board and all that belongs to it make way for Past");
    await waits("in Past");
    await run(`$$(".row .name")[0].click(); await till(() => $$("#side-name")[0].checkVisibility()); $$("#side-wide")[0].click()`);
    await waits("at a terminal in the whole window");
    await resize(700);
    await run(`$$(".row .name")[0].click(); await till(() => $$("#side-name")[0].checkVisibility())`);
    assert.deepEqual(await whoWaits(), [], "in a narrow window the panel covers the board");
    await waits("in a narrow window");
    // The word in the bar leads there too.
    await run(`$$(".row .name")[0].click(); await till(() => $$("#side-name")[0].checkVisibility())`);
    assert.equal(await barSays(), "5 in line");
    await click("#in-line");
    await shows(async () => (await whoWaits()).length, 5);
    await run(`localStorage.clear()`);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("the one that has just come is on the screen, also when the page hears of the line only after the answer", async () => {
    await run(`${full}holds("most"); push({ id: "A" }, ...Array.from({ length: 30 }, (_, i) => ({ id: "b" + i }))); waits(...Array.from({ length: 9 }, (_, i) => ["/w/shop-" + i]));
      const opens = replies.open_here, tells = news;
      replies.open_here = async (args) => {
        if (args.line) window.news = (more) => { Object.assign(now, more); setTimeout(tells, 150, {}); };
        try { return await opens(args); } finally { window.news = tells; }
      }`);
    await resize(1000, 420);
    for (const [name, queued] of [["first", 10], ["second", 11]]) {
      await run(`$$("#main")[0].scrollTop = 0`); // from below, the last one before it would bring it along
      await opens(`/w/${name}`);
      await shows(foot, heldFor(over));
      await click("#held-wait");
      await until(async () => assert.deepEqual(await run(`${sees} const line = $$("#queue .pref").at(-1); return [$$("#queue .pref").length, line.querySelector("b").textContent, sees(line.querySelector("b"))]`), [queued, `/w/${name}`, true]));
    }
    await run(`localStorage.clear()`);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("what the app has told of the line in the meantime is newer than an answer that comes late", async () => {
    await run(`${full}push({ id: "A" }); waits(["/w/old"]); holds("most"); replies.get_auto = () => { const old = structuredClone(now); return new Promise((done) => { window.late = () => done(old); }); }`);
    await opens();
    await run(`await till(() => window.late); news({ queue: [...now.queue.slice(1), waiting(["/w/new"])] }); late()`);
    await shows(foot, heldFor(over), "the answer is what the page has waited for");
    assert.deepEqual(await whoWaits(), ["/w/new"]);
  });

  await scene("who closes the dialog while the agent is on its way sees it all the same, unless they have gone somewhere else", async () => {
    await run(`${full}push({ id: "A" }, { id: "B", status: "busy" }); window.slowly = () => { replies.open_here = () => new Promise((done, no) => { window.finish = () => done(++made); window.queue = () => no("queued"); }); }`);
    const side = () => run(`return $$("#side")[0].checkVisibility() ? [$$("#side-name")[0].textContent, $$("#side-tool")[0].textContent] : null`);
    const leaves = async (line) => {
      await run(`window.finish = null; slowly()`);
      if (line) await click(line);
      else await opens();
      await run(`await till(() => window.finish)`);
      await strike("Escape", 27);
      await until(async () => assert.equal((await foot())[0], false));
    };
    await leaves();
    await run(`finish()`);
    await terminalHasKeys();
    assert.equal(await run(`return $$("#new")[0].open`), false, "its terminal, as after every start");
    // They look at another one by now, or at Settings.
    await leaves();
    await run(`$$(".row .name")[1].click(); finish(); await till(() => !$$("#new-start")[0].disabled)`);
    assert.equal(await run(`return $$("#side-name")[0].textContent`), "B");
    await run(`$$("#side-close")[0].click()`);
    await leaves();
    await run(`on["settings-asked"]({ payload: "general" }); finish(); await till(() => !$$("#new-start")[0].disabled)`);
    assert.deepEqual(await run(`return [$$("#settings-body")[0].checkVisibility(), $$("#side")[0].checkVisibility()]`), [true, false]);
    await run(`$$("#settings-done")[0].click()`);
    // One that waits in the line now. The terminal in the whole window makes way for that.
    await run(`$$(".row .name")[1].click(); await till(() => $$("#side-name")[0].checkVisibility()); $$("#side-wide")[0].click(); holds("most")`);
    await opens("/w/new");
    await shows(foot, heldFor(over));
    await leaves("#held-wait");
    await run(`news({ queue: [waiting(["/w/new"])] }); queue(); await till(() => !$$("#new-start")[0].disabled)`);
    await until(async () => assert.deepEqual(await run(`${sees} return [$$("#queue .pref").length, sees($$("#queue b")[0])]`), [1, true]));
    await run(`localStorage.clear()`);
  });

  await scene("who has closed the dialog and goes on with the agent on the screen keeps it, and the new one is a tab beside it", async () => {
    await run(`${full}push({ id: "A", job: "a" }); await bring(0); push({ id: "A", terminal: 1 }); replies.open_here = () => new Promise((done) => { window.finish = () => done(++made); })`);
    const seen = () => run(`return [$$("#side-name")[0].textContent, $$("#side-tabs [role=tab]").length, $$("#say-text")[0].value]`);
    for (const [where, begin, tabs, typed, draft] of [
      ["in its terminal", terminalHasKeys, 2, ["a", "b", "c", "d"], ""],
      ["in the message box", () => run(`$$("#say-text")[0].focus()`), 3, [], "abcd"],
    ]) {
      await run(`calls.length = 0; window.finish = null`);
      await opens();
      await run(`await till(() => window.finish)`);
      await strike("Escape", 27);
      await until(async () => assert.equal((await foot())[0], false));
      await begin();
      await press("ab");
      await run(`finish(); await till(() => !$$("#new-start")[0].disabled); await framed()`);
      await press("cd");
      await shows(seen, ["A", tabs, draft], where);
      assert.deepEqual((await called("terminal_type")).map(({ id, text }) => [id, text]), typed.map((key) => [1, key]), where);
    }
    await run(`localStorage.clear()`);
  });

  /** An agent that asks for something, and nothing in the panel. The app opens a new one only with `finish()`. */
  const oneAsks = `${full}openedByApp(1); show(0, "npm test"); made = 1; replies.open_here = () => new Promise((done) => { window.finish = () => done(++made); });
    window.card = () => push({ id: "A", since: 1, terminal: 1, ...asks("t" + performance.now(), "Bash", "npm test") })`;
  const [toAllow, cardGoes] = [`$$(".ask .btn.go")[0].focus()`, `push({ id: "A", terminal: 1 })`];
  /** The user starts an agent and closes the dialog, and then the agent comes. Something happens `before` the dialog opens,
   *  `behind` it, and `after` it. Until the new terminal is on the screen and could have taken the keys. */
  const leavesDialog = async ({ before = "", behind = "", after = "" }, width = 1280) => {
    await resize(width);
    await run(`calls.length = 0; window.finish = null; card(); ${before}`);
    await opens();
    await run(`await till(() => window.finish); ${behind}`);
    await strike("Escape", 27);
    await until(async () => assert.equal((await foot())[0], false));
    // The answer of the app comes by itself, and not within what the page does for something else.
    await run(`${after}; setTimeout(finish); await till(() => $$("#side")[0].checkVisibility()); await framed(); await framed()`);
  };

  await scene("a terminal that opens by itself once the dialog is closed takes the keys from nothing that has them, or had them until it went", async () => {
    // Enter or a space can be the answer to what its tool asks first.
    await run(oneAsks);
    const space = async () => { for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key: " ", code: "Space", windowsVirtualKeyCode: 32, ...(type === "keyDown" && { text: " " }) }); };
    const toName = `$$(".row .name")[0].focus()`;
    // They were away for ten minutes, and "b" has finished. Its line can be pressed for as long as it is there.
    const recap = `const real = Date.now, left = real() - 600_000; Date.now = () => left; dispatchEvent(new Event("blur")); Date.now = real;
      window.events = [{ at: left + 500, kind: "finished", key: "claude:b", tool: "claude", name: "b", cwd: "/w", text: "" }]; push({ id: "A", terminal: 1 }, { id: "b" }); dispatchEvent(new Event("focus"))`;
    for (const [what, steps, key, width] of [
      ["Allow once", { after: toAllow }, pressEnter],
      ["the name of a row", { after: toName }, space],
      ["the name of a row, and the panel covers the board", { after: toName }, space, 860],
      ["Allow once, and its card goes", { after: `${toAllow}; ${cardGoes}` }, pressEnter],
      ["Allow once, and its card goes behind the dialog", { before: toAllow, behind: cardGoes }, pressEnter],
      ["what has finished, and its agent goes", { before: recap, after: `$$(".recap-line")[0].focus(); ${cardGoes}; await till(() => document.activeElement === document.body)` }, pressEnter],
      ["a switch in Settings", { before: `on["settings-asked"]({ payload: "automation" })`, after: `$$("#limit [role=switch]")[0].focus()` }, space],
    ]) {
      await leavesDialog(steps, width);
      await key();
      assert.deepEqual(await called("terminal_type"), [], what);
      await run(`$$("#side-close")[0].click()`);
    }
    await run(`localStorage.clear()`);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("who has closed the dialog and is at nothing has the keys in the new terminal, also in a narrow window", async () => {
    await run(oneAsks);
    for (const [what, steps, width] of [
      ["they have done nothing", {}],
      ["the panel covers the board", {}, 860],
      ["they have left a button, and it is still there", { after: `$$(".bar [data-new]")[0].focus(); document.activeElement.blur()` }],
      ["what had the keys went before the dialog came", { before: `${toAllow}; ${cardGoes}` }],
    ]) {
      await leavesDialog(steps, width);
      await terminalHasKeys();
      await press("a");
      assert.deepEqual((await called("terminal_type")).map(({ id, text }) => [id, text]), [[await run(`return made`), "a"]], what);
      await run(`$$("#side-close")[0].click(); await till(() => document.activeElement === document.body)`);
    }
    await run(`localStorage.clear()`);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("who waits in the dialog has the new agent on the screen and the keys in its terminal, whatever was there before", async () => {
    await run(`${full}push({ id: "A", job: "a" }); await bring(0); push({ id: "A", terminal: 1 }); replies.open_here = () => new Promise((done) => { window.finish = () => done(++made); })`);
    await run(`$$(".bar [data-new]")[0].focus()`); // it gets the focus back when the dialog closes, as after a click on it
    await opens();
    await run(`await till(() => window.finish); finish(); await till(() => !$$("#new")[0].open)`);
    await terminalHasKeys();
    await press("a");
    assert.deepEqual((await called("terminal_type")).map(({ id, text }) => [id, text]), [[2, "a"]]);
    await run(`localStorage.clear()`);
  });

  await scene("a click that comes just when the panel opens by itself, or makes room for the board, answers nothing", async () => {
    // The board gets narrower with the panel, and the cards higher: another command can come to where the pointer is.
    await run(`${full}openedByApp(1); openedByApp(2); show(0, "git push --force"); show(1, "npm test"); made = 2;
      push({ id: "A", since: 1, terminal: 1, ...asks("ta", "Bash", "git push --force") }, { id: "B", since: 2, terminal: 2, ...asks("tb", "Bash", "npm test") });
      replies.open_here = () => new Promise((done) => { window.finish = () => done(++made); }); window.allow = () => $$(".ask .btn.go")[0].click()`);
    await opens();
    await run(`await till(() => window.finish)`);
    await strike("Escape", 27);
    await until(async () => assert.equal((await foot())[0], false));
    await run(`await wait(700); finish(); await till(() => $$("#side")[0].checkVisibility()); allow()`);
    assert.deepEqual(await called("answer"), [], "it was meant for what stood there before");
    await run(`$$("#side-wide")[0].click(); await till(() => !$$(".ask .btn.go")[0].checkVisibility()); await wait(700); $$("#side-wide")[0].click(); await till(() => $$(".ask .btn.go")[0].checkVisibility()); allow()`);
    assert.deepEqual(await called("answer"), [], "nothing stood there before");
    await run(`await wait(700); allow()`);
    await shows(() => called("answer"), [{ key: "claude:A", ask: "ta", choice: 1 }], "once it can have been read, it works");
    await run(`localStorage.clear()`);
  });

  await scene("those that wait stand above the board, each with what it waits for, and stay as they are under the mouse", async () => {
    await run(`${full}push({ id: "A" })`);
    const there = () => run(`return $$("#queue")[0].checkVisibility()`);
    await shows(async () => [await there(), await barSays()], [false, null], "nobody waits");
    await run(`waits(["/h/projects/shop"], ["/w/<b>api</b>", { account: "<i>work</i>", why: "memory", phone: true }], ["/w/x", { tool: "codex", why: "cpu" }])`);
    const all = [["~/projects/shop", ["Claude Code"], "waiting for 2 min · starts when fewer than 3 are working"], ["/w/<b>api</b>", ["Claude Code · <i>work</i>", "On the phone"], "waiting for 2 min · starts when more memory is free"], ["/w/x", ["Codex"], "waiting for 2 min · starts when the processor is less busy"]];
    await shows(async () => [await inLine(), await barSays()], [all, "3 in line"]);
    assert.deepEqual(await run(`const box = (what) => $$(what)[0].getBoundingClientRect(); return [box("#queue").bottom <= box("#board .project").top, $$("#main > #queue").length, $$("#queue h3")[0].textContent, $$("#queue b b, #queue i").length, $$("#queue .pref b").map((n) => n.title), $$("#in-line")[0].title]`), [true, 1, "In line", 0, ["/h/projects/shop", "/w/<b>api</b>", "/w/x"], "New agents that wait until there is room. Click to see them."]);
    assert.deepEqual(await run(`return $$("#queue button").map((n) => [n.textContent, n.getAttribute("aria-label")]).slice(0, 4)`), [["Start now", "Start now: number 1, Claude Code, ~/projects/shop"], ["Remove", "Remove: number 1, Claude Code, ~/projects/shop"], ["Start now", "Start now: number 2, Claude Code · <i>work</i>, /w/<b>api</b>"], ["Remove", "Remove: number 2, Claude Code · <i>work</i>, /w/<b>api</b>"]], "which one it is, for who cannot see the line");
    // The first one has its turn, and the others wait for something else now.
    await run(`window.kept = $$("#queue button")[3]; kept.focus(); news({ queue: now.queue.slice(1).map((one) => ({ ...one, why: "most" })) })`);
    await shows(async () => (await inLine()).map(([folder, , words]) => [folder, words.split(" · ")[1]]), [["/w/<b>api</b>", "starts when fewer than 3 are working"], ["/w/x", "starts when fewer than 3 are working"]]);
    assert.equal(await run(`return kept === $$("#queue button")[1] && document.activeElement === kept`), true, "the same button, with the focus");
    await run(`settings.mostWorking = 1; push({ id: "A" })`);
    await shows(async () => (await inLine())[0][2], "waiting for 2 min · starts when no other agent is working");
    await run(`news({ held: null })`);
    await shows(async () => (await inLine())[0][2], "waiting for 2 min · starts in a moment", "there is room");
    await run(`settings.lang = "zh"; settings.mostWorking = 3; push({ id: "A" }); news({ held: "most" })`);
    await shows(async () => [(await inLine())[0], await barSays()], [["/w/<b>api</b>", ["Claude Code · <i>work</i>", "會連接手機"], "已等了 2 分鐘 · 少於 3 個 agent 執行時便會開啟"], "2 個輪候中"]);
    await run(`news({ queue: [] })`);
    await shows(async () => [await there(), await barSays()], [false, null], "nobody waits any more");
  });

  await scene("one of the line starts at once or leaves it with one click, and is asked about only when something is lost", async () => {
    await run(`${full}push({ id: "A" }); waits(["/w/one"], ["/w/two", { first: "mend <i>it</i>" }], ["/w/three"])`);
    const button = (folder, i) => run(`const line = () => $$("#queue .pref").find((n) => n.querySelector("b").textContent === "${folder}"); await till(line); line().querySelectorAll("button")[${i}].click()`);
    const said = () => run(`return $$("#notice")[0].checkVisibility() ? $$("#notice")[0].textContent : ""`);
    const dialogs = () => run(`return $$("dialog[open]").length`);
    await button("/w/one", 0);
    assert.deepEqual([await called("queue_start"), await dialogs()], [[{ id: 1 }], 0], "the line beside it says already what that goes over");
    await button("/w/three", 1);
    assert.deepEqual([await called("queue_remove"), await dialogs()], [[{ id: 3 }], 0], "nothing is lost with it");
    await button("/w/two", 1);
    assert.deepEqual(await question("Take “Claude Code, /w/two” out of the line?"), ["It will not start, and the first message that you typed for it is lost: “mend <i>it</i>”", "Remove"]);
    await decide(false);
    assert.equal((await called("queue_remove")).length, 1, "Cancel means no");
    await button("/w/two", 1);
    await question("Take “Claude Code, /w/two” out of the line?");
    await decide(true);
    await shows(async () => (await called("queue_remove")).slice(1), [{ id: 2 }]);
    // It had its turn while the question was open.
    await button("/w/two", 1);
    await question("Take “Claude Code, /w/two” out of the line?");
    await run(`news({ queue: now.queue.filter((one) => one.id !== 2) })`);
    await decide(true);
    await shows(said, "Claude Code, /w/two: It had already left the line.");
    assert.equal((await called("queue_remove")).length, 2);
    // What stands in the way of a start is said, and it keeps its place.
    await run(`replies.queue_start = async () => { throw "noFolder"; }`);
    await button("/w/one", 0);
    await shows(async () => [await said(), await whoWaits()], ["Claude Code, /w/one: Its folder was not found.", ["/w/one", "/w/three"]], "about now, and not in the words of the log");
    await run(`replies.queue_start = async () => { throw "failed"; }`);
    await button("/w/one", 0);
    await shows(said, "Claude Code, /w/one: Its terminal could not be opened.", "what did not work, and not only that something did not");
    await run(`settings.lang = "zh"; push({ id: "A" })`);
    await button("/w/one", 0);
    await shows(said, "Claude Code, /w/one：未能開啟它的 Terminal。");
    await run(`settings.lang = "en"; push({ id: "A" }); replies.queue_start = async () => { throw "off"; }`);
    await button("/w/one", 0);
    await shows(said, "Claude Code, /w/one: Its schedule was changed or deleted at that moment, so it was not started.");
    // The app has begun with it already.
    await run(`replies.queue_start = async () => { throw "gone"; }`);
    await button("/w/one", 0);
    await shows(said, "", "that is no news");
    await run(`settings.lang = "zh"; news({ queue: [waiting(["/w/two", { first: "修好它" }])] }); push({ id: "A" })`);
    await button("/w/two", 1);
    assert.deepEqual(await question("不再輪候開啟「Claude Code, /w/two」？"), ["它不會開啟，你為它輸入的第一則訊息亦會失去：「修好它」", "移走"]);
    await decide(false);
  });

  await scene("one of the line that did not start stays there, and says why and no longer when", async () => {
    await run(`${full}push({ id: "A" }); waits(["/w/one", { first: "mend it", failed: "noFolder" }], ["/w/two"], ["/w/three", { failed: "failed" }])`);
    const says = async () => (await inLine()).map(([, , words]) => words.split(" · ")[1]);
    await shows(says, ["did not start: Its folder was not found.", "starts when fewer than 3 are working", "did not start: Its terminal could not be opened."]);
    const colors = await run(`return $$("#queue .pref .small").map((n) => getComputedStyle(n).color)`);
    assert.deepEqual([colors.length, colors[0] === colors[2], colors[0] === colors[1]], [3, true, false], `it looks like a warning: ${colors}`);
    await run(`news({ held: null })`);
    await shows(says, ["did not start: Its folder was not found.", "starts in a moment", "did not start: Its terminal could not be opened."], "the app does not try it again by itself");
    assert.deepEqual(await run(`return $$("#queue .pref")[0].querySelector(".begins").textContent + $$("#queue button").slice(0, 2).map((n) => ", " + n.textContent + (n.disabled ? " (off)" : "")).join("")`), "mend it, Start now, Remove");
    await run(`await wait(700); $$("#queue button")[0].click()`);
    await shows(() => called("queue_start"), [{ id: 1 }], "the user can");
    await run(`settings.lang = "zh"; push({ id: "A" })`);
    await shows(says, ["沒有開啟：找不到它的資料夾。", "即將開啟", "沒有開啟：未能開啟它的 Terminal。"]);
  });

  await scene("those that wait for the same folder are told apart by their place, and by how their first message begins", async () => {
    const [long, deep] = ["mend the <b>login</b> page & then ".repeat(4).slice(0, 119) + "…", `/w/${"a-folder-with-a-long-name/".repeat(6)}shop`];
    await run(`${full}openedByApp(9); push({ id: "beside", terminal: 9 }); waits(["/w/shop", { first: "go on" }], ["/w/shop", { first: ${JSON.stringify(long)} }], ["/w/shop"], ["/w/shop"], [${JSON.stringify(deep)}, { first: ${JSON.stringify(long)}, account: "work", phone: true }])`);
    const seen = () => run(`return $$("#queue .pref").map((n) => [".place", ".begins"].map((what) => { const part = n.querySelector(what); return part.checkVisibility() ? part.textContent : null; }))`);
    await shows(seen, [["1", "go on"], ["2", long], ["3", null], ["4", null], ["5", long]]);
    assert.deepEqual(await run(`return [$$("#queue .begins *").length, $$("#queue .begins")[1].title]`), [0, long], "it is text that somebody typed");
    assert.deepEqual(await run(`return $$("#queue button").slice(4, 8).map((n) => n.getAttribute("aria-label"))`), ["Start now: number 3, Claude Code, /w/shop", "Remove: number 3, Claude Code, /w/shop", "Start now: number 4, Claude Code, /w/shop", "Remove: number 4, Claude Code, /w/shop"]);
    // It is one row, and is cut where it does not fit.
    const [short, cut] = [1, 2].map((n) => `$$("#queue .begins")[${n - 1}]`);
    for (const beside of [false, true]) {
      if (beside) await run(`$$(".row .name")[0].click(); await till(() => $$("#side-name")[0].checkVisibility())`);
      for (const width of beside ? [900, 1280] : [560, 861]) {
        await resize(width);
        await shows(() => run(`const [short, cut] = [${short}, ${cut}], right = $$("#queue .rows")[0].getBoundingClientRect().right;
          return [short.offsetHeight === cut.offsetHeight, short.scrollWidth > short.clientWidth, cut.scrollWidth > cut.clientWidth, $$("#main, #queue .rows, #queue .pref").filter((n) => n.scrollWidth > n.clientWidth).length, $$("#queue .pref *").filter((n) => n.getBoundingClientRect().right > right).length]`), [true, false, true, 0, 0], `${width}, ${beside ? "beside an agent" : "alone"}`);
      }
    }
    // The question says which of them it is about.
    await run(`$$("#queue button")[3].click()`);
    assert.equal((await question("Take “Claude Code, /w/shop” out of the line?"))[0], `It will not start, and the first message that you typed for it is lost: “${long}”`);
    await decide(false);
    // Who had its turn leaves its place to the next one.
    await run(`news({ queue: now.queue.slice(1) })`);
    await shows(seen, [["1", long], ["2", null], ["3", null], ["4", long]]);
    await run(`settings.lang = "zh"; push({ id: "beside", terminal: 9 })`);
    await shows(() => run(`return $$("#queue button").slice(2, 4).map((n) => n.getAttribute("aria-label"))`), ["立即開啟：第 2 個，Claude Code, /w/shop", "移走：第 2 個，Claude Code, /w/shop"]);
    await run(`localStorage.clear()`);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a click in the line never reaches the agent that has moved under the pointer", async () => {
    await run(`${full}push({ id: "A" }); waits(["/w/one"], ["/w/two"], ["/w/three"])`);
    await shows(whoWaits, ["/w/one", "/w/two", "/w/three"]);
    // It takes no click for 600 ms after a change. That is a time, and nothing on the page says when it is over.
    await run(`await wait(700)`);
    const hit = await run(`const { x, y, width, height } = $$("#queue button")[1].getBoundingClientRect();
      news({ queue: now.queue.slice(1) });
      const node = document.elementFromPoint(x + width / 2, y + height / 2).closest("button");
      node.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 }));
      return node.getAttribute("aria-label")`);
    assert.equal(hit, "Remove: number 1, Claude Code, /w/two");
    assert.deepEqual(await called("queue_remove"), [], "nobody has meant that one");
    await run(`await wait(700)`);
    await click("#queue button:nth-child(2)");
    await shows(() => called("queue_remove"), [{ id: 2 }], "once it can have been read, it works");
  });

  await scene("a click gives no other answer than the one it was meant for when what is under the cards goes, and they slide down", async () => {
    const [push, test] = ["git push --force origin main", "npm test"];
    await run(`${full}openedByApp(1); openedByApp(2); show(0, "${push}"); show(1, "${test}");
      window.cards = (others) => push({ id: "A", since: 1, terminal: 1, ...asks("ta", "Bash", "${push}") }, { id: "B", since: 2, terminal: 2, ...asks("tb", "Bash", "${test}") }, ...Array.from({ length: others }, (_, i) => ({ id: "b" + i })));
      window.allow = (command) => $$(".ask").find((n) => n.querySelector(".request").textContent === command).querySelector(".btn.go");
      window.apart = () => allow("${test}").getBoundingClientRect().top - allow("${push}").getBoundingClientRect().top`);
    const waits = `waits(["/w/${"a-folder-with-a-long-name/".repeat(6)}", { first: "go on" }])`;
    for (const [what, before, change] of [["the one in the line starts", `cards(0); ${waits}`, `news({ queue: [] })`], ["the last rows of the board go", `cards(12)`, `cards(0)`]]) {
      // The page is scrolled to its end, and that is as far as the cards are apart: so one comes to where the other was.
      await resize(560, 420);
      await run(`${before}; await till(() => $$(".ask .btn.go").length === 2)`);
      await resize(560, await run(`const main = $$("#main")[0]; return Math.round(innerHeight + main.scrollHeight - main.clientHeight - apart())`));
      await run(`$$("#main")[0].scrollTop = 1e4; await framed(); await wait(700)`);
      const hit = await run(`const { x, y, width, height } = allow("${test}").getBoundingClientRect();
        ${change};
        const node = document.elementFromPoint(x + width / 2, y + height / 2).closest("button");
        node.click();
        return [node.textContent, node.closest(".ask").querySelector(".request").textContent]`);
      assert.deepEqual(hit, ["Allow once", push], `${what}, and another command is under the pointer`);
      assert.deepEqual(await called("answer"), [], `${what}: nobody has meant that one`);
    }
    await run(`await wait(700); allow("${push}").click()`);
    await shows(() => called("answer"), [{ key: "claude:A", ask: "ta", choice: 1 }], "once it can have been read, it works");
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a click just when the page goes to the line answers nothing and starts nothing", async () => {
    await run(`${full}openedByApp(1); openedByApp(2); show(0, "git push --force"); show(1, "npm test");
      push({ id: "A", since: 1, terminal: 1, ...asks("ta", "Bash", "git push --force") }, { id: "B", since: 2, terminal: 2, ...asks("tb", "Bash", "npm test") }); waits(["/w/a"])`);
    await resize(900, 420);
    await shows(whoWaits, ["/w/a"]);
    // Nothing else has changed: the page is only at another place, and so is all that is on it.
    const both = `$$("#queue button")[0].dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 })); $$(".ask .btn.go")[0].click()`;
    assert.ok(await run(`await framed(); await wait(700); const main = $$("#main")[0], before = main.scrollTop; $$("#in-line")[0].click(); const after = main.scrollTop; ${both}; return after > before`), "the line was under the edge");
    assert.deepEqual([await called("answer"), await called("queue_start")], [[], []]);
    await run(`await wait(700); ${both}`);
    await shows(async () => [(await called("answer")).length, (await called("queue_start")).length], [1, 1], "once it can have been read, it works");
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("Enter that is held down starts one of the line, or takes one out, and not all of them", async () => {
    for (const [i, command] of ["queue_start", "queue_remove"].entries()) {
      await run(`${full}push({ id: "A" }); waits(["/w/a"], ["/w/b"], ["/w/c"]); replies.${command} = async ({ id }) => news({ queue: now.queue.filter((one) => one.id !== id) })`);
      await shows(whoWaits, ["/w/a", "/w/b", "/w/c"]);
      await run(`$$("#queue button")[${i}].focus()`);
      await pressEnter();
      await shows(whoWaits, ["/w/b", "/w/c"]);
      for (let n = 0; n < 4; n++) await pressEnter({ autoRepeat: true });
      assert.deepEqual([(await called(command)).length, await whoWaits()], [1, ["/w/b", "/w/c"]], command);
      await pressEnter();
      await shows(whoWaits, ["/w/c"], "one press more, one more of them");
    }
    // Also while the app takes its time, and the same button is still there.
    await run(`waits(["/w/a"], ["/w/b"]); calls.length = 0; replies.queue_start = () => new Promise(() => {})`);
    await shows(whoWaits, ["/w/a", "/w/b"]);
    await run(`$$("#queue button")[0].focus()`);
    await pressEnter();
    for (let n = 0; n < 4; n++) await pressEnter({ autoRepeat: true });
    assert.equal((await called("queue_start")).length, 1);
    // Nor does it say yes to the question that it has brought.
    await run(`waits(["/w/a", { first: "go on" }], ["/w/b"]); calls.length = 0`);
    await shows(whoWaits, ["/w/a", "/w/b"]);
    await run(`$$("#queue button")[1].focus()`);
    await pressEnter();
    await question("Take “Claude Code, /w/a” out of the line?");
    for (let n = 0; n < 4; n++) await pressEnter({ autoRepeat: true });
    assert.deepEqual([await called("queue_remove"), await whoWaits()], [[], ["/w/a", "/w/b"]]);
    await run(`$$("#confirm")[0].close()`);
    // The same for the list of idle agents: it has the same buttons.
    await run(`${resting} push(); ${automation}; rest(["one", 134, 2150], ["two", 12, 640]); replies.stop = async ({ key }) => { idles = idles.filter((one) => one.told.key !== key); tell(); }`);
    await shows(idleNames, ["one", "two"]);
    await run(`$$("#idle-list button")[0].focus()`);
    for (let n = 0; n < 3; n++) await pressEnter({ autoRepeat: true });
    assert.equal(await run(`return $$("dialog[open]").length`), 0, "a key that came down somewhere else");
  });

  await scene("Enter that is held down opens no dialog when the last one of the line has gone, and starts nothing in it", async () => {
    await run(`${full}localStorage.setItem("folders", '["/w/other"]'); push({ id: "A" })`);
    /** The focus goes to "New agent" in the bar, with the key still down. */
    const goesOn = async (why, lines) => {
      await shows(() => run(`return document.activeElement.matches(".bar [data-new]")`), true, why);
      for (let n = 0; n < 3; n++) await pressEnter({ autoRepeat: true });
      assert.deepEqual([(await foot())[0], await answers()], [false, lines], why);
    };
    for (const [i, command] of ["queue_start", "queue_remove"].entries()) {
      await run(`waits(["/w/a"]); replies.${command} = async () => news({ held: null, queue: [] })`);
      await shows(whoWaits, ["/w/a"]);
      await run(`$$("#queue button")[${i}].focus()`);
      await pressEnter();
      await goesOn(command, []);
    }
    await run(`holds("most")`);
    await opens();
    await shows(foot, heldFor(over));
    await pressEnter();
    await goesOn("Wait in line", [null, true]);
    // A press of its own opens the dialog, and starts nothing in it while it is held.
    await pressEnter();
    await shows(foot, [true, "", ["Cancel", "Open Claude Code"], "folder"]);
    for (let n = 0; n < 3; n++) await pressEnter({ autoRepeat: true });
    assert.deepEqual([await answers(), await run(`return $$("#folder")[0].value`)], [[null, true], "/w/shop"], "there is a folder, so it could have started");
    await pressEnter();
    await shows(foot, heldFor(over), "one press more");
    await run(`localStorage.clear()`);
  });

  await scene("Enter that is held down while a terminal opens is not typed into it", async () => {
    // Its tool can begin with a question, and would take that for the answer.
    await run(`${full}settings.mostWorking = 0; push({ id: "A" })`);
    const typed = async () => (await called("terminal_type")).map(({ text }) => text);
    const dialog = `$$(".bar [data-new]")[0].click(); $$("#folder")[0].value = "/w/shop"`;
    for (const [what, begin] of [
      ["Open", () => run(`${dialog}; $$("#new-start")[0].focus()`)],
      ["Enter in the field for the folder", () => run(`${dialog}; $$("#folder")[0].focus()`)],
      ["Start anyway", async () => {
        await run(`holds("most"); settings.mostWorking = 3; push({ id: "A" })`);
        await opens();
        await shows(foot, heldFor(over));
        await run(`$$("#held-anyway")[0].focus()`);
      }],
    ]) {
      await run(`calls.length = 0`);
      await begin();
      await pressEnter();
      await terminalHasKeys();
      for (let n = 0; n < 3; n++) await pressEnter({ autoRepeat: true });
      assert.deepEqual(await typed(), [], `${what}: it was pressed for something else`);
      // Every other key is the terminal's, and so is an Enter that is pressed there.
      for (let n = 0; n < 2; n++) await send("Input.dispatchKeyEvent", { type: "keyDown", text: "j", key: "j", windowsVirtualKeyCode: 74, autoRepeat: true });
      await pressEnter();
      for (let n = 0; n < 2; n++) await pressEnter({ autoRepeat: true });
      await shows(typed, ["j", "j", "\r", "\r", "\r"], what);
      await run(`$$("#side-close")[0].click()`);
    }
    await run(`localStorage.clear()`);
  });

  await scene("Enter that was pressed in another app, and is still down when that one brings the window to the front, is not typed", async () => {
    await run(`push({ id: "A", job: "a" }); await bring(0); push({ id: "A", terminal: 1 })`);
    await terminalHasKeys();
    const typed = async () => (await called("terminal_type")).map(({ text }) => text).filter((text) => text === "\r").length;
    await pressEnter();
    await shows(typed, 1);
    // The terminal keeps the focus of the page meanwhile, and of the key only the repeats arrive here.
    await run(`dispatchEvent(new Event("blur")); dispatchEvent(new Event("focus"))`);
    for (let n = 0; n < 3; n++) await pressEnter({ autoRepeat: true });
    assert.equal(await typed(), 1);
    await pressEnter();
    await pressEnter({ autoRepeat: true });
    await shows(typed, 3, "one that is pressed here is the terminal's");
  });

  await scene("the line works with the keyboard, and who goes through it goes on from the next one", async () => {
    await run(`${full}push({ id: "A" }); waits(["/w/a"], ["/w/b", { first: "go on" }], ["/w/c"], ["/w/d"]); replies.queue_remove = async ({ id }) => news({ queue: now.queue.filter((one) => one.id !== id) }); replies.queue_start = replies.queue_remove`);
    await shows(whoWaits, ["/w/a", "/w/b", "/w/c", "/w/d"]);
    const at = () => run(`const has = document.activeElement; return has === document.body ? "nowhere" : has.getAttribute("aria-label") ?? has.textContent`);
    const [now, remove] = ["Start now: number 1, Claude Code, ", "Remove: number 1, Claude Code, "]; // the one before it has gone each time
    await run(`$$("#queue button")[0].focus()`);
    await strike("Tab", 9);
    assert.equal(await at(), `${remove}/w/a`);
    assert.ok(await run(`const { outlineStyle, outlineWidth } = getComputedStyle(document.activeElement); return outlineStyle !== "none" && parseFloat(outlineWidth) > 1`), "the ring of the focus");
    await pressEnter();
    await shows(at, `${remove}/w/b`, "the same button of the next one");
    await pressEnter();
    await question("Take “Claude Code, /w/b” out of the line?");
    await run(`$$("#confirm-yes")[0].focus()`);
    await closes(() => pressEnter());
    await shows(at, `${remove}/w/c`);
    await strike("Tab", 9, 8);
    assert.equal(await at(), `${now}/w/c`);
    await run(`news({ queue: now.queue.filter((one) => one.folder !== "/w/c") })`);
    await shows(at, `${now}/w/d`, "it had its turn");
    await pressEnter();
    await shows(async () => [await whoWaits(), await at()], [[], "New agent or terminal"], "none is left");
    assert.deepEqual([(await called("queue_remove")).map((c) => c.id), (await called("queue_start")).map((c) => c.id)], [[1, 2], [4]]);
    // Who is somewhere else stays there.
    await run(`waits(["/w/e"], ["/w/f"]); $$("#search")[0].focus(); news({ queue: now.queue.slice(1) })`);
    await shows(whoWaits, ["/w/f"]);
    assert.equal(await run(`return document.activeElement.id`), "search");
  });

  await scene("a folder or an account with quotation marks in its name leaves every button of the line and of the question in its place", async () => {
    const marked = [`「${"資料夾".repeat(20)}」`, `“${"folder".repeat(20)}”`];
    await run(`${full}openedByApp(9); window.named = (folder, account) => { waits(["/w/" + folder + "/shop"], ["/w/shop", { account, phone: true }], ["/w/last"]); push({ id: "beside", terminal: 9 }); }; named("old", "work")`);
    /** Of each button: how far it is from the right end of the line, how wide it is, and whether it can be seen in full. */
    const buttons = () => run(`const right = $$("#queue .rows")[0].getBoundingClientRect().right;
      return $$("#queue button").map((n) => { const r = n.getBoundingClientRect(); return [Math.round(right - r.right), Math.round(r.width), n.scrollWidth <= n.clientWidth && r.right <= right]; })`);
    const wide = (...what) => run(`return ${JSON.stringify(what)}.filter((what) => $$(what).some((n) => n.scrollWidth > n.clientWidth))`);
    for (const beside of [false, true]) {
      if (beside) await run(`$$(".row .name")[0].click(); await till(() => $$("#side-name")[0].checkVisibility())`);
      for (const width of beside ? [900, 1280] : [560, 861, 1280]) {
        await resize(width);
        await run(`named("old", "work")`);
        const place = await until(async () => { const all = await buttons(); assert.deepEqual([all.length, all.every(([, , whole]) => whole)], [6, true]); return all; });
        for (const name of marked) for (const [folder, account] of [[name, "work"], ["old", name]]) {
          await run(`named("${folder}", "${account}")`);
          const where = `${width}, ${beside ? "beside an agent" : "alone"}, ${account === name ? "an account" : "a folder"}: ${name.slice(0, 4)}`;
          await until(async () => assert.ok(JSON.stringify(await inLine()).includes(name), `the line has the name: ${where}`));
          await shows(buttons, place, where);
          assert.deepEqual(await wide("#main", "#queue .rows", "#queue .pref"), [], where);
        }
      }
    }
    await run(`$$("#side-close")[0].click()`);
    // And the dialog, whose reason has no name in it, with such a folder above it.
    await run(`holds("most")`);
    for (const width of [560, 1280]) {
      await resize(width);
      const places = [];
      for (const name of ["old", ...marked]) {
        await opens(`/w/${name}/shop`);
        await shows(foot, heldFor(over));
        places.push(await run(`return $$("#held-why, #new-foot .actions button").filter((n) => n.checkVisibility()).map((n) => { const r = n.getBoundingClientRect(); return [r.left, r.right, r.width].map(Math.round); })`));
        assert.deepEqual(await wide("#new-what", "#new-foot", "#held-why"), [], `${width}, ${name.slice(0, 4)}`);
        await strike("Escape", 27);
      }
      assert.deepEqual([places[1], places[2]], [places[0], places[0]], `${width}`);
    }
    // The question about one of them has the names too.
    await resize(560);
    for (const name of marked) {
      await run(`waits(["/w/${name}/shop", { first: "${name}" }])`);
      await shows(async () => (await whoWaits()).length, 1);
      await run(`$$("#queue button")[1].click()`);
      await question(`Take “Claude Code, /w/${name}/shop” out of the line?`);
      await shows(() => wide("#confirm", "#confirm-h", "#confirm-text"), [], name.slice(0, 4));
      await decide(false);
    }
    await run(`localStorage.clear()`);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("Settings has the limit and the warning, with what the computer has to do now", async () => {
    await run(`${full}settings.mostWorking = 0; push(); ${automation}`);
    const rows = () => run(`return $$("#limit .pref").map((n) => [n.querySelector("b").textContent, n.querySelector("[aria-pressed=true]")?.textContent ?? n.querySelector("[role=switch]").getAttribute("aria-checked")])`);
    const [most, busy] = ["At most this many agents working at once", "Warn before starting an agent while memory or the processor is nearly full"];
    await shows(rows, [[most, "Off"], [busy, "false"]]);
    assert.deepEqual(await run(`return [$$("#settings-body .section > .project").map((n) => n.id), $$("#limit .seg button").map((n) => n.textContent), $$("#limit > .small").at(-1).textContent]`), [["idle-list", "limit", "schedules", "did"], ["Off", "1", "2", "3", "4", "6", "8"],
      "To make room, Bellboard never pauses, slows or stops anything that runs. While your limit is reached, or the warning is on and memory or the processor is nearly full, you are asked first when you start a new agent in this window; an agent that a schedule starts waits in line. Continuing a conversation, a plain terminal and a start in your own terminal app are never held. The first agent always starts."]);
    assert.deepEqual(await run(`return [$$("#limit [role=group]")[0].getAttribute("aria-label"), $$("#limit [role=switch]")[0].getAttribute("aria-label")]`), [most, busy], "each has a name for who cannot see it");
    const load = () => run(`const node = $$("#load")[0]; return node.checkVisibility() ? node.textContent : null`);
    assert.equal(await load(), null, "nobody looks at it");
    await run(`window.kept = $$("#limit button")`);
    await click("#limit .seg button:nth-child(4)");
    await shows(rows, [[most, "3"], [busy, "false"]]);
    await run(`$$("#limit [role=switch]")[0].focus()`);
    await pressEnter();
    await shows(rows, [[most, "3"], [busy, "true"]]);
    assert.deepEqual(await called("set_settings"), [{ patch: { mostWorking: 3 } }, { patch: { holdBusy: true } }]);
    await shows(load, "Reading…", "until the app has looked twice");
    await run(`news({ load: { cpu: 23, mem: 61 } }); push()`);
    await shows(load, "Memory 61%, processor 23%");
    assert.equal(await run(`return kept.every((n, i) => n === $$("#limit button")[i]) && document.activeElement === kept.at(-1)`), true, "every button is the one that it was");
    await run(`settings.lang = "zh"; push()`);
    await shows(load, "記憶體 61%，處理器 23%");
    for (const lang of ["zh", "en"]) for (const width of [560, 861, 1280]) {
      await resize(width);
      await run(`settings.lang = "${lang}"; push()`);
      await shows(() => run(`const end = $$("#limit .rows")[0].getBoundingClientRect().right; return [document.documentElement.lang.slice(0, 2), $$("#settings-body")[0].scrollWidth > $$("#settings-body")[0].clientWidth, $$("#limit *").filter((n) => n.getBoundingClientRect().right > end).length]`), [lang, false, 0], `${width}`);
    }
    // While the window still has a size that is known: right after that is taken back, a button can be read at one place
    // and be at another when the click comes.
    await click("#limit [role=switch]");
    await shows(load, null, "nor when it is off again");
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("Settings says of the memory what the system itself goes by, and nothing that may be wrong before that is known", async () => {
    await run(`${full}settings.holdBusy = true; push(); ${automation}`);
    const says = () => run(`return [...$$("#limit .pref")[1].querySelectorAll(".small")].filter((n) => n.checkVisibility()).map((n) => n.textContent.replaceAll("\\u00a0", " "))`);
    const hints = {
      en: ["This begins when little memory is left or more than 85% of the processor is in use, and lasts until there is clearly more room.", "This begins when more than 90% of the memory or 85% of the processor is in use, and lasts until there is clearly more room. Other monitors may count memory in another way.",
        "This begins when macOS's own memory pressure, the one that Activity Monitor draws, is no longer normal, or more than 85% of the processor is in use. It lasts until the pressure is normal and the processor clearly less busy."],
      zh: ["剩餘的記憶體不多，或處理器用了超過 85% 時便會提醒，直至明顯較充裕為止。", "記憶體用了超過 90%，或處理器用了超過 85% 時便會提醒，直至明顯較充裕為止。其他監察程式計算記憶體的方法可能不同。",
        "macOS 的記憶體壓力（即「活動監視器」顯示的那個）不再正常，或處理器用了超過 85% 時便會提醒，直至壓力回復正常，而處理器亦明顯較空閒為止。"],
    };
    const lines = {
      en: ["Reading…", "Memory 61%, processor 23%", "Memory pressure normal, processor 23%", "Memory pressure high, processor 23%", "Memory pressure critical, processor 23%"],
      zh: ["正在讀取……", "記憶體 61%，處理器 23%", "記憶體壓力正常，處理器 23%", "記憶體壓力偏高，處理器 23%", "記憶體壓力極高，處理器 23%"],
    };
    for (const lang of ["en", "zh"]) {
      const [[unknown, percent, own], [reading, numbers, ...words]] = [hints[lang], lines[lang]];
      const said = async (load, now, why) => {
        await run(`news({ load: ${JSON.stringify(load)} }); settings.lang = "${lang}"; push()`);
        await shows(says, now, `${lang}, ${why}`);
      };
      await said(null, [unknown, reading], "nothing is read yet");
      await said({ cpu: 23, mem: 61 }, [percent, numbers], "a percentage decides");
      for (const [i, pressure] of [1, 2, 4].entries()) await said({ cpu: 23, mem: 61, pressure }, [own, words[i]], `level ${pressure}`);
      await said({ cpu: 23, mem: 61, pressure: 0 }, [own, numbers], "there is a word, but it could not be read");
      const alone = (words) => words.split(/[,，]/)[0];
      await said({ mem: 61 }, [percent, alone(numbers)], "there is no number of the processors yet");
      await said({ mem: 61, pressure: 1 }, [own, alone(words[0])], "nor on a Mac");
      for (const width of [560, 861, 1280]) {
        await resize(width);
        await shows(() => run(`const end = $$("#limit .rows")[0].getBoundingClientRect().right; return [document.documentElement.lang.slice(0, 2), $$("#settings-body")[0].scrollWidth > $$("#settings-body")[0].clientWidth, $$("#limit *").filter((n) => n.getBoundingClientRect().right > end).length]`), [lang, false, 0], `${width}`);
      }
      await send("Emulation.clearDeviceMetricsOverride");
    }
  });

  await scene("how full the computer is costs the page nothing while nobody looks at that", async () => {
    await run(`${full}settings.holdBusy = true; push({ id: "A" }); waits(["/w/shop"]); on["settings-asked"]({ payload: "general" }); await till(() => $$("#settings-body .pref").length > 3)`);
    // How often the page is drawn: each time it looks for what has to be translated.
    await run(`window.drawn = 0; const all = document.querySelectorAll.bind(document); document.querySelectorAll = (what) => { if (what === "[data-t]") drawn++; return all(what); }`);
    /** How often it is drawn when the app says this. The page also draws itself each second, so it counts at once. */
    const draws = (more) => run(`const before = drawn; for (let i = 0; i < 20; i++) news(${more}); return drawn - before`);
    const load = "{ load: { cpu: i, mem: 60 + i }, working: i }";
    assert.equal(await draws(load), 0, "in another section");
    await run(`$$("#settings-done")[0].click()`);
    assert.equal(await draws(load), 0, "on the board");
    assert.equal(await draws("{ queue: i % 2 ? [] : [waiting(['/w/x'])] }"), 20, "but the line is always as the app says");
    await run(`look = { visible: false, front: false }; beat()`);
    assert.equal(await draws("{ queue: i % 2 ? [] : [waiting(['/w/x'])], load: { cpu: i, mem: 60 } }"), 0, "nothing at all while the window is hidden");
    await run(`news({ queue: [waiting(["/w/y"])], load: { cpu: 7, mem: 70 } }); look = {}; beat()`);
    await shows(whoWaits, ["/w/y"], "it is all there when the window is seen again");
    await run(automation);
    await shows(() => run(`return $$("#load")[0].textContent`), "Memory 70%, processor 7%");
  });

  // ---- schedules

  /** `plan({ … })`: one as the app has it. `plans(…)`: the app has these now, and says so. The commands do what those of the
   *  app do, as far as a page can see it. */
  const planned = `window.kept = []; window.numbers = 0; window.shown = 70;
    window.day = (days, hour = 9) => { const day = new Date(); day.setHours(hour, 0, 0, 0); day.setDate(day.getDate() + days); return day.getTime(); };
    window.plan = (more) => ({ id: ++numbers, name: "nightly", tool: "claude", folder: "/h/shop", account: "", first: "go on", phone: false, when: { kind: "daily", at: 540 }, on: false, tried: false, last: null, next: null, open: false, ...more });
    window.plans = (...list) => { kept = list; on.noted({ payload: null }); };
    /** Something has become of this one. */
    window.changes = (id, more) => plans(...kept.map((one) => (one.id === id ? { ...one, ...more } : one)));
    /** The app has opened a terminal for it. */
    window.runs = (id) => { on["terminal-opened"]({ payload: { id: ++shown, key: null, tool: "claude", folder: "/h/shop", cols: 100, rows: 30, schedule: id } }); changes(id, { open: true, tried: true, last: { at: Date.now(), how: "started" } }); };
    replies.schedules = async () => structuredClone(kept);
    replies.schedule_put = async ({ schedule }) => {
      const old = kept.find(({ id }) => id === schedule.id);
      const next = { ...plan(), ...old, ...schedule, id: old?.id ?? numbers };
      if (old && ["tool", "folder", "account"].some((what) => old[what] !== next[what])) Object.assign(next, { on: false, tried: false });
      kept = old ? kept.map((one) => (one === old ? next : one)) : [...kept, next];
      return structuredClone(next);
    };
    replies.schedule_remove = async ({ id }) => { kept = kept.filter((one) => one.id !== id); };
    replies.schedule_run = async ({ id }) => runs(id);
    /** What the user does with the one that has this name. */
    window.at = (name) => $$("#schedules .pref").find((n) => n.querySelector("b").textContent === name);
    window.press = async (name, what) => { await till(() => at(name)); [...at(name).querySelectorAll("button")].find((n) => n.textContent === what).click(); };`;
  /** The list: the name, the words "On the phone" if they are there, and each line under it. */
  const planList = () => run(`return $$("#schedules .pref").map((n) => [n.querySelector("b").textContent, ...[...n.firstElementChild.querySelectorAll(".tag, p")].filter((part) => part.checkVisibility() && part.textContent).map((part) => part.textContent.replaceAll("\\u00a0", " "))])`);
  const planNames = async () => (await planList()).map(([name]) => name);
  /** What stands above and under it. */
  const planWords = () => run(`return $$("#schedules > h3, #schedules > .small, #schedules > div:not(.rows) button").filter((n) => n.checkVisibility()).map((n) => n.textContent)`);
  const alone = "Runs only while Bellboard is open and the computer is awake. A run that was missed is not started late. A run is skipped while the terminal of the last one is still open. Close it when you have read it.";
  const answersNothing = "Bellboard never answers a tool's questions: a run that asks something waits for you like any other agent.";
  /** Why nothing is kept while the app cannot read their file. */
  const unread = { en: "The schedules could not be read, so nothing was changed. Please try again in a moment.", zh: "未能讀取排程的記錄，所以沒有作任何改變。請稍後再試。" };
  /** The dialog is open, with this title. */
  const editorOpen = (title) => until(async () => assert.deepEqual(await run(`return [$$("#plan")[0].open, $$("#plan-h")[0].textContent]`), [true, title]));
  const editorGone = () => until(async () => assert.equal(await run(`return $$("#plan")[0].open`), false));
  /** Types into the fields of the dialog, as somebody would. */
  const fill = (values) => run(`for (const [id, value] of Object.entries(${JSON.stringify(values)})) { const node = $$("#plan-" + id)[0]; node.value = value; node.dispatchEvent(new Event("input", { bubbles: true })); node.dispatchEvent(new Event("change", { bubbles: true })); }`);
  const chooses = (kind) => run(`$$("#plan-kinds input").find((n) => n.value === "${kind}").click()`);
  const saves = () => run(`$$("#plan-save")[0].click()`);
  const saved = async () => (await called("schedule_put")).map(({ schedule }) => schedule);
  /** Nothing that was typed or chosen there goes without a yes. */
  const throwsAway = async () => { assert.deepEqual(await question("Close without saving?"), ["What you have typed and chosen here is lost then.", "Don't save"]); await decide(true); await editorGone(); };
  /** For 600 ms after a change the list takes no click of the mouse. That is a time, and nothing on the page says when it
   *  is over. */
  const calm = `await wait(700)`;

  await scene("with no schedule there is one sentence and the button for a new one", async () => {
    await run(`${planned} push(); ${automation}`);
    await shows(planWords, ["Schedules", "Let Bellboard start an agent for you, every day or at the times that you choose.", "New schedule"]);
    assert.deepEqual(await run(`return [$$("#schedules .rows")[0].checkVisibility(), $$("#settings-body .section > .project").map((n) => n.id)]`), [false, ["idle-list", "limit", "schedules", "did"]], "no empty table");
    await run(`settings.lang = "zh"; push()`);
    await shows(planWords, ["排程", "讓 Bellboard 每日或在你選擇的時間為你開啟 agent。", "新增排程"]);
  });

  await scene("a schedule says when it runs, when it is due next, and what became of it", async () => {
    const x = "<img src=x onerror=window.hacked=1>";
    await run(`${planned} push(); ${automation}; window.last = (how, why, more) => ({ tried: true, last: { at: day(0, 3), how, ...(why && { why }) }, ...more });
      const weekly = (days) => ({ when: { kind: "weekly", days, at: 510 } });
      plans(plan({ account: "work", on: true, next: day(0, 14), ...last("started") }), plan({ name: "${x}", tool: "antigravity", folder: "/w/${x}", phone: true, on: true, next: day(1), ...last("missed", "asleep") }),
        plan({ name: "new", ...weekly(0b0111110) }), plan({ name: "open", open: true, on: true, next: day(3), when: { kind: "every", hours: 6, from: 545 }, ...last("started") }), plan({ name: "some", ...weekly(0b1000011), ...last("queued", "", { open: true }) }), plan({ name: "all", ...weekly(0b1111111), ...last("skipped", "open") }),
        plan({ name: "hourly", when: { kind: "every", hours: 1, from: 20 }, on: true, next: day(7), ...last("failed", "noFolder") }), plan({ name: "asked", ...weekly(1), ...last("failed", "asking", { open: true }) }), plan({ name: "again", ...weekly(0b1000001), ...last("skipped", "open", { open: true }) }), plan({ name: "ended", ...last("failed", "ended") }))`);
    const mon = await run(`return ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][new Date(day(3)).getDay()]`);
    const date = await run(`return new Date(day(7)).toLocaleDateString("en", { month: "short", day: "numeric" })`);
    const stays = "Its terminal is still open. Close it, and it can run again.";
    await shows(planList, [
      ["nightly", "Claude Code · work · ~/shop", "Every day at 09:00 · next: Today 14:00", "Last run: Today 03:00"],
      [x, "On the phone", `Antigravity · /w/${x}`, "Every day at 09:00 · next: Tomorrow 09:00", "Missed: the computer was asleep, or its clock was changed (Today 03:00)"],
      ["new", "Claude Code · ~/shop", "Monday to Friday at 08:30"],
      ["open", "Claude Code · ~/shop", `Every 6 hours from 09:05 · next: ${mon} 09:00`, "Last run: Today 03:00, still open"],
      ["some", "Claude Code · ~/shop", "Mon, Sat and Sun at 08:30", "Waits in line (Today 03:00)"],
      ["all", "Claude Code · ~/shop", "Every day at 08:30", "Skipped: the last run was still open (Today 03:00)"],
      ["hourly", "Claude Code · ~/shop", `Every hour from 00:20 · next: ${date} 09:00`, "Failed: Its folder was not there. (Today 03:00)"],
      ["asked", "Claude Code · ~/shop", "Sun at 08:30", "Failed: its first message was not sent. The agent was asking a question. (Today 03:00)", stays],
      ["again", "Claude Code · ~/shop", "Sat and Sun at 08:30", "Skipped: the last run was still open (Today 03:00)", stays],
      ["ended", "Claude Code · ~/shop", "Every day at 09:00", "Failed: its first message was not sent. Its tool had ended before that. (Today 03:00)"],
    ], "and why Run now cannot do anything for some of them");
    assert.deepEqual([await planWords(), await run(`return [$$("#schedules img").length, window.hacked ?? 0]`)], [["Schedules", alone, "New schedule", answersNothing], [0, 0]]);
    assert.deepEqual(await run(`return $$("#schedules .pref")[1].querySelectorAll("button").length + $$("#schedules .pref button").slice(0, 4).map((n) => " " + n.textContent + "/" + n.getAttribute("aria-label")).join()`), "4 /nightly, Run now/Run now: nightly, Edit/Edit: nightly, Delete/Delete: nightly", "for who cannot see the line");
    assert.deepEqual(await run(`return $$("#schedules .pref").map((n) => n.querySelectorAll("button")[1].textContent)`), ["Run now", "Run now", "Try now", ...Array(7).fill("Run now")]);
    // Each of the others that can stand there has words too, in both languages.
    const refused = ["noFolder", "notInstalled", "noAccount", "accountsUnread", "tooLong", "failed"];
    for (const lang of ["en", "zh"]) for (const [how, whys] of [["missed", ["asleep", "late", "closed"]], ["skipped", ["open", "coming", "removed", "off", "closed", "updating"]], ["failed", [...refused, "asking", "taken","noLine", "unsent", "notIdle", "gone", "ended", "oneLine"]]]) {
      await run(`settings.lang = "${lang}"; push(); plans(...${JSON.stringify(whys)}.map((why) => plan({ name: why, ...last("${how}", why) })))`);
      const said = await until(async () => { const list = await planList(); assert.deepEqual([list.map(([name]) => name), list.every((one) => one.length === 4)], [whys, true]); return list.map((one) => one[3]); });
      assert.deepEqual([new Set(said).size, said.filter((text) => /undefined|\w\.\w|: \(/.test(text))], [whys.length, []], `${lang}, ${how}: ${said}`);
      const unsent = whys.filter((_, i) => /its first message was not sent|第一則訊息沒有送出/.test(said[i]));
      assert.deepEqual(unsent, how === "failed" ? whys.slice(refused.length) : [], `${lang}: only of an agent that was opened`);
    }
    // What another version of the app has written, without a reason or with one that has no words here, is a run that was missed.
    await run(`plans(plan({ on: true, next: day(1), phone: true, ...last("missed", "asleep") }), plan({ name: "二", when: { kind: "weekly", days: 0b0101010, at: 510 }, ...last("missed", "late") }), plan({ name: "三", when: { kind: "weekly", days: 0b1000001, at: 510 }, ...last("missed") }), plan({ name: "四", when: { kind: "every", hours: 1, from: 0 }, ...last("failed", "asking", { open: true }) }), plan({ name: "五", when: { kind: "every", hours: 2, from: 0 }, ...last("missed", "somethingNew") }))`);
    await shows(planList, [
      ["nightly", "會連接手機", "Claude Code · ~/shop", "每日 09:00 · 下次：明日 09:00", "錯過了：當時電腦在睡眠，或它的時鐘被更改過（今日 03:00）"],
      ["二", "Claude Code · ~/shop", "逢星期一、三、五 08:30", "錯過了：它需要的東西（例如資料夾）沒有及時回應（今日 03:00）"],
      ["三", "Claude Code · ~/shop", "逢星期六、日 08:30", "錯過了（今日 03:00）"],
      ["四", "Claude Code · ~/shop", "由 00:00 起每小時", "未能執行：第一則訊息沒有送出。當時 agent 正在提問。（今日 03:00）", "它的 Terminal 仍未關閉。關閉後便可再執行。"],
      ["五", "Claude Code · ~/shop", "由 00:00 起每 2 小時", "錯過了（今日 03:00）"],
    ]);
    const closed = async () => (await planList()).map((one) => one.at(-1));
    await run(`plans(plan(last("missed", "closed")))`);
    await shows(closed, ["錯過了：當時 Bellboard 沒有開啟（今日 03:00）"]);
    await run(`settings.lang = "en"; push()`);
    await shows(closed, ["Missed: Bellboard was not open (Today 03:00)"]);
  });

  await scene("the list of schedules stays as it is under the mouse, and is asked for only when something has happened", async () => {
    await run(`${planned} kept = [plan({ on: true, tried: true, next: day(1) }), plan({ name: "weekly" })]; push(); on["settings-asked"]({ payload: "general" }); await framed()`);
    assert.equal((await called("schedules")).length, 0, "nobody looks at them");
    await run(automation);
    await shows(planNames, ["nightly", "weekly"], "they are read when the section opens");
    const before = (await called("schedules")).length;
    await run(`window.nodes = $$("#schedules button"); nodes[2].focus(); window.changed = 0; new MutationObserver((all) => { changed += all.length; }).observe($$("#schedules")[0], { subtree: true, childList: true, characterData: true, attributes: true }); push(); push({ id: "A" })`);
    await shows(() => run(`return $$(".row .name").map((n) => n.textContent)`), ["A"], "the page has been drawn");
    assert.deepEqual([await run(`return changed`), (await called("schedules")).length], [0, before]);
    // One runs by the clock.
    await run(`runs(1)`);
    await shows(async () => (await planList())[0].at(-1).replace(/\d\d:\d\d/, "now"), "Last run: Today now, still open");
    assert.deepEqual(await run(`return [$$("#schedules button").every((n, i) => n === nodes[i]), document.activeElement === nodes[2]]`), [true, true], "the same buttons, and the focus where it was");
    // Its terminal ends, and nothing is written down for that.
    await run(`kept[0].open = false; on["terminal-ended"]({ payload: shown })`);
    await shows(async () => (await planList())[0].at(-1).replace(/\d\d:\d\d/, "now"), "Last run: Today now");
    await run(`$$("#settings-done")[0].click(); kept[0].name = "other"; ${automation}`);
    await shows(planNames, ["other", "weekly"], "read again: the clock or the zone may be another one now");
  });

  await scene("a click in the list of schedules never reaches a button that has just moved under the pointer", async () => {
    // Where the page does not hold what is in sight in its place by itself, as in WebKit.
    await run(`${resting}${planned} replies.schedule_run = async () => { throw "failed"; }; push(); ${automation}; document.head.append(Object.assign(document.createElement("style"), { textContent: "* { overflow-anchor: none !important; }" }))`);
    await resize(560, 420);
    const did = async () => [...await called("schedule_put"), ...await called("schedule_run")];
    /** Something moves this button of B, and the user clicks there at once: with the mouse, or with a key, which goes to
     *  the button that has the focus, wherever that is. */
    const afterMove = (i, change, detail) => run(`const button = () => at("B").querySelectorAll("button")[${i}], top = () => button().getBoundingClientRect().top;
      idles = []; tell(); push(); plans(...["A", "B"].map((name, i) => plan({ id: i + 1, name, on: true, tried: true, next: day(1), last: { at: day(0, 3), how: "started" } })));
      await till(() => at("B") && button().getAttribute("aria-checked") !== "false"); await framed(); ${calm}; calls.length = 0;
      const before = top(); ${change}; await till(() => top() !== before); button().dispatchEvent(new MouseEvent("click", { bubbles: true, detail: ${detail} }))`);
    for (const [what, change] of [
      ["the row above it grows", `changes(1, { open: true, last: { at: day(0, 3), how: "failed", why: "unsent" } })`],
      ["one more agent is idle", `rest(["gone quiet", 11, 200])`],
      ["a schedule before it is gone", `plans(kept[1])`],
    ]) for (const [i, button] of ["the switch", "Run now"].entries()) {
      await afterMove(i, change, 1);
      assert.deepEqual(await did(), [], `${what}, and nobody has meant ${button}`);
      assert.equal(await run(`return at("B").querySelector("[role=switch]").getAttribute("aria-checked")`), "true", "the switch shows what is so");
      await run(`${calm}; at("B").querySelectorAll("button")[${i}].dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 }))`);
      await shows(async () => (await did()).map((args) => args.id ?? args.schedule.id), [2], `${what}: once it can have been read, ${button} works`);
      await afterMove(i, change, 0);
      await shows(async () => (await did()).map((args) => args.id ?? args.schedule.id), [2], `${what}: a key goes to ${button} all the same`);
    }
    // The page is drawn each second, and mostly nothing has moved. And what a click moves itself is no reason to take none:
    // what went wrong last stands above the list, and goes with it.
    for (const i of [0, 1]) {
      await run(`press("B", "Run now"); await till(() => $$("#notice")[0].checkVisibility()); ${calm}; calls.length = 0; push({ id: "one more" }); at("B").querySelectorAll("button")[${i}].dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 }))`);
      await shows(async () => (await did()).map((args) => args.id ?? args.schedule.id), [2], "nothing has moved before the click");
    }
    await run(`$$("#settings-done")[0].click(); ${calm}; calls.length = 0; ${automation}; at("B").querySelectorAll("button")[0].dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 }))`);
    assert.deepEqual(await did(), [], "whoever has just come there has not read it yet");
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a schedule can be switched on once it has been tried", async () => {
    await run(`${planned} push(); ${automation}; plans(plan())`);
    const knob = () => run(`const node = $$("#schedules [role=switch]")[0], says = document.getElementById(node.getAttribute("aria-describedby")); return [node.disabled, node.getAttribute("aria-checked"), says?.checkVisibility() ? says.textContent : null]`);
    await shows(knob, [true, "false", "Try it once first"]);
    await run(`changes(1, { tried: true })`);
    await shows(knob, [false, "false", null]);
    await run(calm);
    await click("#schedules [role=switch]");
    await shows(knob, [false, "true", null]);
    const [{ on, id, first, ...rest }] = await saved();
    assert.deepEqual([on, id, first, "next" in rest, "open" in rest], [true, 1, "go on", false, false], "all of it, but for what only the app knows");
    await run(calm);
    await click("#schedules [role=switch]");
    await shows(knob, [false, "false", null]);
    await run(`replies.schedule_put = async () => { throw "failed"; }; ${calm}`);
    await click("#schedules [role=switch]");
    await shows(() => run(`return $$("#notice")[0].checkVisibility() && $$("#notice")[0].textContent`), "nightly: That did not work. Please try again.");
    assert.deepEqual(await knob(), [false, "false", null]);
    await run(`settings.lang = "zh"; push(); plans(plan())`);
    await shows(knob, [true, "false", "請先試一次"]);
  });

  await scene("a new schedule is set up in a dialog, in three plain ways to say when", async () => {
    await run(`localStorage.setItem("folders", JSON.stringify(["/h/projects/shop", "/w/api"])); localStorage.setItem("tool", "claude"); window.old = true`);
    await send("Page.reload");
    await until(async () => assert.ok(await run(`return !window.old && Boolean(window.on?.["quit-asked"])`)));
    await run(`${planned} paths.antigravity = "/h/bin/agy"; settings.phoneNew = true; madeAccounts = [{ id: "claude", tool: "claude", name: "", email: "", plan: "", limits: [], chosen: false, signedIn: true, at: 1 }, { id: "claude-work", tool: "claude", name: "work", email: "", plan: "", limits: [], chosen: true, signedIn: true, at: 1 }];
      push(); ${automation}; await till(() => $$("#schedule-add")[0]?.checkVisibility()); $$("#schedule-add")[0].focus(); $$("#schedule-add")[0].click()`);
    await editorOpen("New schedule");
    const seen = () => run(`const value = (id) => { const node = $$("#plan-" + id)[0]; return node.checkVisibility() ? node.value : null; };
      return [$$("#plan-tools input").map((n) => [n.value, n.checked].join()).join(" "), value("account"), value("folder"), $$("#plan-kinds input").find((n) => n.checked).value, value("time"), $$("#plan-days input").filter((n) => n.checkVisibility()).map((n) => Number(n.checked)).join(""), value("hours")]`);
    assert.deepEqual(await seen(), ["claude,true codex,false antigravity,false", "work", "~/projects/shop", "daily", "09:00", "", null], "only tools that take a first message, and the account that new agents get");
    assert.deepEqual(await run(`return [document.activeElement.id, $$("#plan-phone")[0].checked, $$("#plan-phone-hint")[0].textContent, $$("#plan-kinds label").map((n) => n.textContent), $$("#plan .chips button").map((n) => n.textContent)]`), ["plan-name", false, "", ["Every day at", "On these days at", "Every … hours from"], ["~/projects/shop", "/w/api", "/w/shop"]], "the switch for new agents has no say here, and the folders are those of the other dialog");
    await run(`$$("#plan .chips button")[1].click()`);
    await fill({ name: "nightly", first: "run the tests\nand say what fails", time: "03:15" });
    await run(`$$("#plan-phone")[0].click()`);
    const [claude, antigravity] = await run(`const { TEXT } = await import("/i18n.js"); return [TEXT.en.confirm.phone.claude, TEXT.en.confirm.phone.antigravity]`);
    const phone = () => run(`const [check, box, hint] = ["-check", "", "-hint"].map((part) => $$("#plan-phone" + part)[0]); return [check.checkVisibility(), box.checked, hint.textContent, document.getElementById(box.getAttribute("aria-describedby")) === hint]`);
    await shows(phone, [true, true, claude, true]);
    const pick = (tool) => run(`$$("#plan-tools input").find((n) => n.value === "${tool}").click()`);
    await pick("antigravity");
    await shows(phone, [true, true, antigravity, true]);
    await pick("codex");
    await shows(async () => (await phone())[0], false, "Codex has none");
    await pick("claude");
    await saves();
    await editorGone();
    const one = { id: 0, name: "nightly", tool: "claude", folder: "/w/api", account: "work", first: "run the tests\nand say what fails", phone: true, on: false };
    assert.deepEqual(await saved(), [{ ...one, when: { kind: "daily", at: 195 } }]);
    await shows(planNames, ["nightly"]);
    await shows(() => run(`return document.activeElement.id`), "schedule-add", "the focus goes back to where it was");
    // Each opens anew. What was typed for the last one is not there.
    for (const [kind, values, when, words] of [["weekly", { time: "08:30" }, { kind: "weekly", days: 0b0111110, at: 510 }, "Monday to Friday at 08:30"], ["every", { hours: "4", time: "00:20" }, { kind: "every", hours: 4, from: 20 }, "Every 4 hours from 00:20"]]) {
      await run(`$$("#schedule-add")[0].click()`);
      await editorOpen("New schedule");
      assert.deepEqual(await run(`return ["name", "first"].map((id) => $$("#plan-" + id)[0].value).join() + $$("#plan-phone")[0].checked`), ",false");
      await pick("codex");
      await chooses(kind);
      assert.deepEqual((await seen()).slice(3), kind === "weekly" ? ["weekly", "09:00", "0111110", null] : ["every", "09:00", "", "6"]);
      await fill({ name: kind, first: "go on", folder: "~/shop", ...values });
      await saves();
      await editorGone();
      assert.deepEqual((await saved()).at(-1), { ...one, name: kind, tool: "codex", folder: "/h/shop", account: "", first: "go on", phone: false, when }, "the usual account by its name, and Codex has no phone");
      await shows(async () => (await planList()).at(-1)[2], words);
    }
    // The days and the hours are said in the language of the page.
    await run(`$$("#schedule-add")[0].click()`);
    await chooses("weekly");
    const names = () => run(`return [$$("#plan-days label").map((n) => n.textContent).join(" "), $$("#plan-days input").map((n) => n.getAttribute("aria-label")).join(" "), $$("#plan-hours option").map((n) => n.value + "=" + n.textContent).join(" ")]`);
    await shows(names, ["Sun Mon Tue Wed Thu Fri Sat", "Sunday Monday Tuesday Wednesday Thursday Friday Saturday", "1=1 hour 2=2 hours 3=3 hours 4=4 hours 6=6 hours 8=8 hours 12=12 hours"]);
    await run(`settings.lang = "zh"; push()`);
    await shows(names, ["日 一 二 三 四 五 六", "星期日 星期一 星期二 星期三 星期四 星期五 星期六", "1=1 小時 2=2 小時 3=3 小時 4=4 小時 6=6 小時 8=8 小時 12=12 小時"]);
    await run(`localStorage.clear()`);
  });

  await scene("what the app refuses in a schedule is said beside its field, and nothing that was typed is lost", async () => {
    await run(`${planned} push(); ${automation}; await till(() => $$("#schedule-add")[0]?.checkVisibility()); $$("#schedule-add")[0].click()`);
    await editorOpen("New schedule");
    await fill({ name: "nightly", folder: "/w/shop", first: "go on" });
    /** Where a sentence stands now, by the field that a screen reader reads it with, and what has the keys. */
    const says = () => run(`const errors = $$("#plan .error").filter((n) => n.checkVisibility());
      return [errors.map((n) => [$$("#plan [aria-describedby~=" + n.id + "]").map((one) => one.id).join(), n.textContent]), document.activeElement.id || document.activeElement.value, $$("#plan [aria-invalid=true]").length]`);
    const words = {
      en: { badName: "Give it a name of at most 60 characters.", badTool: "Choose a tool. It has to be Claude Code, Codex or Antigravity.", badFolder: "Say in which folder it works.", badFirst: "Write what the agent is to do, in at most 20,000 characters.", badWhen: "Choose a time." },
      zh: { badName: "請輸入名稱，最多 60 個字元。", badTool: "請選擇 Claude Code、Codex 或 Antigravity。", badFolder: "請輸入它在哪個資料夾工作。", badFirst: "請寫明 agent 要做甚麼，最多 20,000 個字元。", badWhen: "請選擇時間。" },
    };
    const fields = { badName: ["plan-name"], badTool: ["plan-tools", "claude"], badFolder: ["plan-folder"], badFirst: ["plan-first"], badWhen: ["plan-time"] };
    for (const lang of ["en", "zh"]) {
      await run(`settings.lang = "${lang}"; push()`);
      for (const [code, [field, focus = field]] of Object.entries(fields)) {
        await run(`replies.schedule_put = async () => { throw "${code}"; }`);
        await saves();
        await shows(says, [[[field, words[lang][code]]], focus, 1], `${lang}, ${code}`);
        if (code !== "badTool") assert.ok(await run(`return getComputedStyle($$("#${field}")[0]).borderTopColor === getComputedStyle($$("#${field}-error")[0]).color`), `the edge of the field is red too: ${code}`);
      }
    }
    assert.deepEqual(await run(`return ["name", "folder", "first", "time"].map((id) => $$("#plan-" + id)[0].value)`), ["nightly", "/w/shop", "go on", "09:00"]);
    await fill({ time: "10:00" });
    await shows(async () => (await says())[0], [], "it goes once something is changed there");
    // Certain days need one, and that is where it is said.
    await run(`settings.lang = "en"; push(); replies.schedule_put = async ({ schedule: { when } }) => { throw when.days === 0 ? "badWhen" : "failed"; }`);
    await chooses("weekly");
    await run(`$$("#plan-days input").filter((n) => n.checked).forEach((n) => n.click())`);
    await saves();
    await shows(says, [[["plan-days", "Choose at least one day."]], "0", 1]);
    await run(`$$("#plan-days input")[2].click()`);
    await saves();
    await shows(async () => (await says())[0], [["plan-save", "That did not work. Please try again."]], "what is about none of them stands above the buttons");
    for (const [lang, words] of Object.entries(unread)) {
      await run(`settings.lang = "${lang}"; push(); replies.schedule_put = async () => { throw "schedulesUnread"; }`);
      await saves();
      await shows(async () => (await says())[0], [["plan-save", words]], lang);
    }
    await run(`settings.lang = "en"; push()`);
    // Without a time there is none to send.
    await run(`replies.schedule_put = async () => { throw "badWhen"; }`);
    await fill({ time: "" });
    await saves();
    await shows(says, [[["plan-time", "Choose a time."]], "plan-time", 1]);
    assert.deepEqual((await saved()).at(-1).when, { kind: "weekly", days: 0b100, at: 1440 }, "that is no minute of a day, and the app decides");
    await strike("Escape", 27);
    await throwsAway();
    await run(`$$("#schedule-add")[0].click()`);
    await shows(async () => (await says())[0], [], "the next one begins without it");
  });

  await scene("what was typed for a schedule is thrown away only after a yes", async () => {
    await run(`${planned} push(); ${automation}; plans(plan({ tried: true })); await till(() => at("nightly")); $$("#schedule-add")[0].click()`);
    await editorOpen("New schedule");
    await strike("Escape", 27);
    await editorGone();
    assert.equal(await run(`return $$("#settings")[0].hidden`), false, "nothing was typed, so there is no question, and Escape has closed one thing");
    const long = "say what fails ".repeat(100);
    const typed = () => run(`return ["name", "first"].map((id) => $$("#plan-" + id)[0].value)`);
    for (const [has, leave] of [["plan-first", () => strike("Escape", 27)], ["", () => strike("Escape", 27)], ["plan-first", () => run(`$$("#plan-cancel")[0].click()`)]]) {
      await run(`$$("#schedule-add")[0].click()`);
      await editorOpen("New schedule");
      await fill({ first: long, name: "tests" });
      await run(has ? `$$("#${has}")[0].focus()` : `document.activeElement.blur()`); // as after a click beside the fields
      await leave();
      await question("Close without saving?");
      await decide(false);
      assert.deepEqual([await typed(), await run(`return $$("#plan")[0].open`)], [["tests", long], true]);
      if (has) await shows(() => run(`return document.activeElement.id`), has, "the user goes on where they were");
      await leave();
      await throwsAway();
    }
    await run(`$$("#schedule-add")[0].click()`);
    await editorOpen("New schedule");
    assert.deepEqual(await typed(), ["", ""]);
    await run(`$$("#plan-cancel")[0].click()`);
    await editorGone();
    // The same for one that is there already, also when only something was chosen.
    for (const choose of [() => fill({ time: "10:00" }), () => run(`$$("#plan-phone")[0].click()`), () => chooses("weekly")]) {
      await run(`press("nightly", "Edit")`);
      await editorOpen("Edit schedule");
      await choose();
      await run(`$$("#plan-cancel")[0].click()`);
      await throwsAway();
    }
    assert.deepEqual(await saved(), []);
  });

  await scene("Escape again and again, or held down, never throws away what was typed for a schedule", async () => {
    await run(`${planned} push(); ${automation}; plans(plan({ tried: true })); await till(() => at("nightly"))`);
    const text = "say what fails and mend it";
    const now = () => run(`return [$$("#plan")[0].open, $$("#confirm")[0].open, $$("#plan-first")[0].value]`);
    const words = () => run(`return $$('#confirm button[value=""] span').filter((n) => n.checkVisibility() && n.textContent).map((n) => n.textContent)`);
    for (const [title, open] of [["New schedule", `$$("#schedule-add")[0].click()`], ["Edit schedule", `press("nightly", "Edit")`]]) {
      await run(open);
      await editorOpen(title);
      await fill({ first: text });
      // Each second one closes the question again, and that is no yes. There is no click and no other key between them.
      for (let i = 1; i <= 12; i++) {
        await strike("Escape", 27);
        await shows(now, [true, i % 2 === 1, text], `${title}, Escape number ${i}`);
      }
      const held = (more) => send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27, ...more });
      await held({});
      for (let i = 0; i < 12; i++) await held({ autoRepeat: true });
      await send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      assert.deepEqual([await now(), await words()], [[true, true, text], ["Keep editing"]], `${title}, held down it is one`);
      await decide(false);
      assert.deepEqual(await now(), [true, false, text]);
      await strike("Escape", 27);
      await throwsAway();
    }
    // Every other question still says Cancel.
    await run(`press("nightly", "Delete")`);
    await question("Delete “nightly”?");
    assert.deepEqual(await words(), ["Cancel"]);
    await decide(false);
  });

  await scene("a schedule that is refused after Escape is still there as it was typed", async () => {
    await run(`${planned} push(); ${automation}; await till(() => $$("#schedule-add")[0]?.checkVisibility()); window.puts = [];
      replies.schedule_put = () => new Promise((done, fails) => { puts.push({ done, fails }); }); $$("#schedule-add")[0].click()`);
    await editorOpen("New schedule");
    await fill({ name: "nightly", first: "say what fails", folder: "/w/shop" });
    const now = () => run(`return [$$("#plan")[0].open, $$("#confirm")[0].open, $$("#plan-first")[0].value, $$("#plan .error").filter((n) => n.checkVisibility()).map((n) => n.textContent)]`);
    const asked = (count) => shows(() => run(`return puts.length`), count);
    await saves();
    await asked(1);
    await strike("Escape", 27);
    assert.deepEqual(await now(), [true, false, "say what fails", []], "it waits for the answer");
    await run(`puts[0].fails("badFolder")`);
    await shows(now, [true, false, "say what fails", ["Say in which folder it works."]]);
    await strike("Escape", 27);
    await question("Close without saving?");
    await decide(false);
    // A double click on Cancel is one no, and not the second one that does without the answer.
    await fill({ folder: "/w/third" });
    await saves();
    await asked(2);
    await click("#plan-cancel", 2);
    assert.deepEqual(await now(), [true, false, "say what fails", []], "it waits for the answer after a double click too");
    await run(`puts[1].fails("badFolder")`);
    await shows(now, [true, false, "say what fails", ["Say in which folder it works."]]);
    // When the app has saved it, it closes as the user wanted, and nothing is asked.
    await fill({ folder: "/w/other" });
    await saves();
    await asked(3);
    await run(`$$("#plan-cancel")[0].click()`);
    assert.deepEqual(await now(), [true, false, "say what fails", []]);
    await run(`puts[2].done({ id: 1 })`);
    await editorGone();
    // Whoever does not wait for the answer hears of it all the same.
    const notice = () => run(`return $$("#notice")[0].checkVisibility() && $$("#notice")[0].textContent`);
    for (const [name, says] of [["tests", "tests: Say in which folder it works."], ["", "New schedule: Say in which folder it works."]]) {
      await run(`puts.length = 0; $$("#schedule-add")[0].click()`);
      await editorOpen("New schedule");
      await fill({ name, first: "say what fails", folder: "/w/shop" });
      await saves();
      await asked(1);
      for (let i = 0; i < 2; i++) await strike("Escape", 27);
      await editorGone();
      assert.equal(await notice(), false);
      await run(`puts[0].fails("badFolder")`);
      await shows(notice, says);
    }
  });

  await scene("Save and Run now show that the app has not answered yet, and hold up no other schedule", async () => {
    await run(`${planned} push(); ${automation}; plans(plan({ tried: true }), plan({ name: "other", tried: true }))`);
    await shows(planNames, ["nightly", "other"]);
    const busy = () => run(`return $$("#schedules .pref").map((line) => { const node = line.querySelector(".pair button"); return [node.getAttribute("aria-disabled") === "true", Number(getComputedStyle(node).opacity) < 1]; })`);
    assert.deepEqual(await busy(), [[false, false], [false, false]]);
    await run(`replies.schedule_run = ({ id }) => new Promise((done, fails) => { (window.answers ??= {})[id] = fails; }); at("nightly").querySelector(".pair button").focus(); press("nightly", "Run now")`);
    await shows(busy, [[true, true], [false, false]]);
    assert.equal(await run(`return document.activeElement === at("nightly").querySelector(".pair button")`), true, "whoever has pressed it with a key does not lose their place");
    await run(`press("nightly", "Run now"); press("other", "Run now")`);
    await shows(busy, [[true, true], [true, true]]);
    await run(`press("nightly", "Run now")`);
    assert.deepEqual(await called("schedule_run"), [{ id: 1 }, { id: 2 }], "each is asked for once");
    await run(`answers[1]("noFolder")`);
    await shows(busy, [[false, false], [true, true]]);
    // One that is not saved yet, and another one after it.
    await run(`window.puts = []; replies.schedule_put = () => new Promise((done, fails) => { puts.push(fails); }); $$("#schedule-add")[0].click()`);
    await editorOpen("New schedule");
    const save = () => run(`return $$("#plan-save")[0].disabled`);
    await fill({ name: "one", first: "go on", folder: "/w/shop" });
    assert.equal(await save(), false);
    await saves();
    await shows(save, true);
    await run(`$$("#plan-form")[0].requestSubmit()`);
    assert.equal((await saved()).length, 1, "also with Enter there is only one");
    for (let i = 0; i < 2; i++) await strike("Escape", 27); // the first one waits for the answer
    await editorGone();
    await run(`$$("#schedule-add")[0].click()`);
    await editorOpen("New schedule");
    assert.equal(await save(), false, "this one is not being saved");
    await fill({ name: "two", first: "go on", folder: "/w/shop" });
    await saves();
    await shows(async () => (await saved()).map(({ name }) => name), ["one", "two"]);
    await run(`puts[0]("failed")`);
    assert.deepEqual([await run(`await framed(); return $$("#plan .error").filter((n) => n.checkVisibility()).length`), await save()], [0, true], "what is said about the first is not said about the second");
    await run(`puts[1]("badName")`);
    await shows(() => run(`return [$$("#plan-name-error")[0].checkVisibility(), $$("#plan-save")[0].disabled, document.activeElement.id]`), [true, false, "plan-name"]);
  });

  await scene("the cards and the days have the ring of the focus, for the keyboard and not for the mouse", async () => {
    await run(`${planned} push(); ${automation}; await till(() => $$("#schedule-add")[0]?.checkVisibility())`);
    // A script says which: the oldest WebKit that the app runs in has no ":has()".
    const rings = (dialog) => run(`return $$("${dialog} .tool").filter((n) => n.classList.contains("focus")).map((n) => [n.querySelector("input").value, getComputedStyle(n).outlineStyle])`);
    const steps = async (dialog, until) => { for (let i = 0; i < 20 && (await rings(dialog))[0]?.[0] !== until; i++) await strike("Tab", 9); return rings(dialog); };
    await run(`$$("#schedule-add")[0].click()`);
    await editorOpen("New schedule");
    assert.deepEqual(await rings("#plan"), []);
    for (const value of ["claude", "daily"]) assert.deepEqual(await steps("#plan", value), [[value, "solid"]]);
    await chooses("weekly");
    for (const value of ["weekly", "0", "1"]) assert.deepEqual(await steps("#plan", value), [[value, "solid"]]);
    await click("#plan-days label:nth-child(3)");
    await shows(() => rings("#plan"), [], "with the mouse the user knows where they are");
    await run(`$$("#plan-cancel")[0].click()`);
    await throwsAway();
    await run(`$$("[data-new]")[0].click(); await till(() => $$("#new")[0].open); $$("#new input[type=radio]")[0].checked = true; $$("#new input[type=radio]")[0].focus()`);
    await strike("Tab", 9);
    await strike("Tab", 9, 8);
    await shows(() => rings("#new"), [["claude", "solid"]], "in the dialog for a new agent too");
  });

  await scene("whoever changes what a schedule starts hears before saving that it is switched off", async () => {
    await run(`${planned} madeAccounts = ["", "work"].map((name) => ({ id: "claude" + name, tool: "claude", name, email: "", plan: "", limits: [], chosen: !name, signedIn: true, at: 1 }));
      push(); ${automation}; plans(plan({ on: true, tried: true, phone: true, first: "one\\ntwo", when: { kind: "weekly", days: 0b1000001, at: 75 } }), plan({ name: "off", tried: true, tool: "codex", account: null, when: { kind: "every", hours: 8, from: 60 } }), plan({ name: "old", account: "gone", on: true, tried: true })); await till(() => at("nightly")); at("nightly").querySelectorAll("button")[2].focus(); await press("nightly", "Edit")`);
    await editorOpen("Edit schedule");
    const value = (id) => run(`return $$("#plan-${id}")[0].value`);
    assert.deepEqual(await run(`return ["name", "folder", "first", "time", "account"].map((id) => $$("#plan-" + id)[0].value).concat($$("#plan-days input").map((n) => Number(n.checked)).join(""), $$("#plan-phone")[0].checked)`), ["nightly", "~/shop", "one\ntwo", "01:15", "", "1000001", true]);
    const off = "This schedule is on. Saving this switches it off. Try it once again, then switch it back on.";
    const warns = () => run(`const node = $$("#plan-off")[0]; return node.checkVisibility() ? node.textContent : null`);
    assert.equal(await warns(), null);
    await fill({ name: "nights", time: "02:00", first: "three" });
    await run(`$$("#plan-phone")[0].click()`);
    assert.equal(await warns(), null, "the rest can change while it is on");
    for (const [change, back] of [[() => fill({ folder: "~/other" }), () => fill({ folder: " /h/shop" })], [() => fill({ account: "work" }), () => fill({ account: "" })], [() => run(`$$("#plan-tools input")[1].click()`), () => run(`$$("#plan-tools input")[0].click()`)]]) {
      await change();
      await shows(warns, off);
      await back();
      await shows(warns, null, "as it was");
    }
    await saves();
    await editorGone();
    assert.deepEqual((await saved()).at(-1), { id: 1, name: "nights", tool: "claude", folder: "/h/shop", account: "", first: "three", phone: false, when: { kind: "weekly", days: 0b1000001, at: 120 }, on: true });
    await shows(() => run(`return [at("nights")?.querySelector("[role=switch]").getAttribute("aria-checked"), document.activeElement.textContent]`), ["true", "Edit"]);
    await run(`press("nights", "Edit")`);
    await editorOpen("Edit schedule");
    await fill({ folder: "~/other" });
    await run(`settings.lang = "zh"; push()`);
    await shows(warns, "這個排程正在使用。儲存後它會關掉；請再試一次，然後重新開啟。");
    await run(`settings.lang = "en"; push()`);
    await saves();
    await editorGone();
    const knob = () => run(`const node = at("nights").querySelector("[role=switch]"); return [node.disabled, node.getAttribute("aria-checked")]`);
    await shows(knob, [true, "false"]);
    // A try switches nothing on. It is as the warning says: the user does.
    await run(`changes(1, { tried: true })`);
    await shows(knob, [false, "false"]);
    // One that is off already loses nothing that has to be said.
    await run(`press("off", "Edit")`);
    await editorOpen("Edit schedule");
    assert.deepEqual([await value("hours"), await value("time")], ["8", "01:00"]);
    await fill({ folder: "~/other" });
    await shows(() => value("folder"), "~/other");
    assert.equal(await warns(), null);
    await strike("Escape", 27);
    await throwsAway();
    // An account that is not there any more is not changed for another one by itself.
    await run(`press("old", "Edit")`);
    await editorOpen("Edit schedule");
    assert.deepEqual([await value("account"), await warns()], ["gone", null]);
  });

  await scene("Try now shows the terminal as Open does, and a run by the clock takes neither the screen nor the keys", async () => {
    await run(`${planned} push(); ${automation}; plans(plan(), plan({ name: "clock", on: true, tried: true }))`);
    await shows(planNames, ["nightly", "clock"]);
    const tabs = () => run(`return $$("#side-tabs [role=tab]").length`);
    await run(`$$("#schedules [role=switch]")[1].focus(); runs(2)`);
    await shows(tabs, 1, "it is in the strip");
    await shows(async () => (await planList())[1].at(-1).endsWith("still open"), true);
    assert.deepEqual(await run(`return [$$("#settings")[0].hidden, $$(".term").some((n) => n.checkVisibility()), document.activeElement === $$("#schedules [role=switch]")[1]]`), [false, false, true]);
    await press("x");
    assert.deepEqual(await called("terminal_type"), []);
    await run(`press("nightly", "Try now")`);
    await terminalHasKeys();
    assert.deepEqual([await run(`return $$("#settings")[0].hidden`), await called("schedule_run")], [true, [{ id: 1 }]]);
    // There is never a second one beside it.
    await run(`on["terminal-ended"]({ payload: shown }); replies.schedule_run = async () => { throw "open"; }; ${automation}; press("nightly", "Run now")`);
    await shows(() => run(`return [$$("#settings")[0].hidden, $$("#notice")[0].checkVisibility() && $$("#notice")[0].textContent]`), [false, "nightly: Its last run is still open or waits in line. It can run again once you have closed that or taken it out of the line."]);
    for (const [code, words] of [["noFolder", "Its folder was not found."], ["off", "It was changed at that moment, so it was not started. Please try again."]]) {
      await run(`replies.schedule_run = async () => { throw "${code}"; }; press("nightly", "Run now")`);
      await shows(() => run(`return $$("#notice")[0].textContent`), `nightly: ${words}`);
    }
    // Whoever has gone on to something else stays there.
    const slowly = `let go; replies.schedule_run = ({ id }) => new Promise((done) => { window.opens = () => { runs(id); done(null); }; }); window.opens = null; press("nightly", "Run now"); await till(() => window.opens)`;
    for (const [away, stays] of [[`$$("#schedule-add")[0].click(); $$("#plan-name")[0].focus()`, "plan-name"], [`$$("#settings-nav button")[0].focus()`, ""], [`$$("#settings-done")[0].click(); $$("#search")[0].focus()`, "search"]]) {
      const before = await tabs();
      await run(`${automation}; ${slowly}; ${away}; opens()`);
      await shows(tabs, before + 1);
      assert.deepEqual(await run(`await framed(); return [document.activeElement.id, $$("#side")[0].checkVisibility() && $$("#terms")[0].contains(document.activeElement)]`), [stays, false], away);
      await run(`if ($$("#plan")[0].open) $$("#plan-cancel")[0].click()`);
    }
  });

  await scene("a double click on Run now asks for one run", async () => {
    await run(`${planned} push(); ${automation}; plans(plan({ tried: true })); replies.schedule_run = () => new Promise((done) => { window.opens = () => { runs(1); done(null); }; }); await till(() => at("nightly")); at("nightly").id = "one"`);
    await run(calm);
    await click("#one .pair button", 2);
    await run(`await till(() => window.opens); at("nightly").querySelectorAll(".pair button")[0].click(); opens()`);
    await terminalHasKeys();
    assert.equal((await called("schedule_run")).length, 1);
  });

  await scene("a run that has to wait says so in the list, and has the name of its schedule in the line", async () => {
    await run(`${full}${planned} replies.schedule_run = async ({ id }) => { changes(id, { open: true, last: { at: day(0, 3), how: "queued" } }); news({ held: "most", queue: [waiting(["/h/shop", { schedule: "<b>nightly</b>", first: "go on" }]), waiting(["/w/x", { first: "go on" }])] }); };
      push(); ${automation}; plans(plan({ name: "<b>nightly</b>", tried: true })); await press("<b>nightly</b>", "Run now")`);
    await shows(async () => (await planList())[0].at(-1), "Waits in line (Today 03:00)");
    assert.deepEqual([await run(`return $$("#settings")[0].hidden`), await barSays()], [false, "2 in line"], "the user stays there");
    await run(`$$("#settings-done")[0].click()`);
    await shows(async () => (await inLine()).map(([, tags]) => tags), [["Claude Code", "Schedule: <b>nightly</b>"], ["Claude Code"]]);
    assert.deepEqual(await run(`return $$("#queue button").map((n) => n.getAttribute("aria-label"))`), ["Start now: number 1, Schedule: <b>nightly</b>, Claude Code, ~/shop", "Remove: number 1, Schedule: <b>nightly</b>, Claude Code, ~/shop", "Start now: number 2, Claude Code, /w/x", "Remove: number 2, Claude Code, /w/x"], "two of them can be for one folder");
    // It can run again whenever the user wants, so nothing is lost with it.
    await run(`$$("#queue button")[1].click()`);
    assert.deepEqual([await called("queue_remove"), await run(`return $$("dialog[open]").length`)], [[{ id: 1 }], 0]);
    // The line starts it by itself, long after the click.
    await run(`${automation}; await framed(); runs(1); news({ queue: [] })`);
    await shows(() => run(`return $$("#side-tabs [role=tab]").length`), 1);
    assert.deepEqual(await run(`await framed(); return [$$("#settings")[0].hidden, $$(".term").some((n) => n.checkVisibility())]`), [false, false]);
    await run(`settings.lang = "zh"; news({ queue: [waiting(["/h/shop", { schedule: "nightly" }])] }); $$("#settings-done")[0].click(); push()`);
    await shows(async () => (await inLine())[0][1], ["Claude Code", "排程：nightly"]);
    assert.equal(await run(`return $$("#queue button")[0].getAttribute("aria-label")`), "立即開啟：第 1 個，排程：nightly, Claude Code, ~/shop");
  });

  await scene("a schedule is deleted only after a yes, and who goes through them with the keyboard goes on from the next one", async () => {
    await run(`${planned} push(); ${automation}; plans(plan({ name: "a", first: ${JSON.stringify("mend the <i>login</i> page\n".repeat(9))} }), plan({ name: "b", open: true, last: { at: day(0, 3), how: "started" } }), plan({ name: "c", open: true, last: { at: day(0, 3), how: "queued" } }))`);
    await shows(planNames, ["a", "b", "c"]);
    const at = () => run(`const has = document.activeElement; return has === document.body ? "nowhere" : has.getAttribute("aria-label") ?? has.textContent`);
    await run(`$$("#schedules .pref")[0].querySelectorAll("button")[3].focus()`);
    await pressEnter();
    const [text, yes] = await question("Delete “a”?");
    assert.match(text, /^The first message that you typed for it goes with it: “mend the <i>login<\/i> page mend .{80,}…”$/);
    assert.equal(yes, "Delete");
    await decide(false);
    assert.deepEqual(await called("schedule_remove"), []);
    await shows(at, "Delete: a");
    for (const [name, next] of [["a", "Delete: b"], ["b", "Delete: c"], ["c", "New schedule"]]) {
      await pressEnter();
      const [text] = await question(`Delete “${name}”?`);
      assert.equal(/”(.*)$/.exec(text)[1], { a: "", b: ". Its last run stays open.", c: ". It waits in line now, and will not start then." }[name], "what becomes of its last run");
      await run(`$$("#confirm-yes")[0].focus()`);
      await closes(() => pressEnter());
      await shows(at, next);
    }
    assert.deepEqual((await called("schedule_remove")).map(({ id }) => id), [1, 2, 3]);
    for (const [code, why] of [["failed", "That did not work. Please try again."], ["schedulesUnread", unread.en]]) {
      await run(`plans(plan()); replies.schedule_remove = async () => { throw "${code}"; }; press("nightly", "Delete")`);
      await question("Delete “nightly”?");
      await decide(true);
      await shows(() => run(`return $$("#notice")[0].checkVisibility() && $$("#notice")[0].textContent`), `nightly: ${why}`);
    }
    assert.deepEqual(await planNames(), ["nightly"]);
  });

  await scene("in every window the box for the phone, its words and Save are in sight in the dialog for a schedule", async () => {
    await run(`${planned} paths.antigravity = "/h/bin/agy"; localStorage.setItem("tool", "claude"); push(); ${automation}; plans(plan({ on: true, tried: true, when: { kind: "weekly", days: 1, at: 0 } }))`);
    await shows(planNames, ["nightly"]);
    for (const lang of ["en", "zh"]) for (const [width, height] of [[560, 420], [1000, 600], [1280, 820]]) {
      const where = `${width}x${height} ${lang}`;
      await resize(width, height);
      await run(`settings.lang = "${lang}"; push(); $$("#schedules .pref button")[2].click(); await till(() => $$("#plan")[0].open)`);
      const foot = () => run(`${sees} return ["#plan-phone-check", "#plan-phone-hint", "#plan-off", "#plan-cancel", "#plan-save"].map((what) => $$(what)[0]).filter((n) => n.checkVisibility() && n.textContent).map(sees)`);
      await shows(foot, [true, true, true], where);
      assert.deepEqual(await run(`${sees} return [document.activeElement.id, sees(document.activeElement)]`), ["plan-name", true], where);
      await run(`$$("#plan-phone")[0].click()`);
      await fill({ folder: "~/other" });
      await shows(foot, [true, true, true, true, true], `${where}, with all that can stand there`);
      assert.ok(await run(`return $$("#plan-what")[0].clientHeight > 60`), `${where}: and there is still room for the fields`);
      // With the keyboard everything can be reached, from the first field to Save. No further: see the other dialog.
      const reached = [["plan-name", true]];
      for (let i = 0; i < 40 && reached.at(-1)[0] !== "plan-save"; i++) {
        await strike("Tab", 9);
        reached.push(await run(`${sees} const node = document.activeElement; return [node.id || node.value || node.textContent, sees(node.closest("label") ?? node)]`));
      }
      const ids = reached.map(([id]) => id);
      for (const id of ["claude", "plan-folder", "plan-first", "weekly", "0", "6", "plan-time", "plan-phone", "plan-cancel", "plan-save"]) assert.ok(ids.includes(id), `${where}: ${id} is reached, ${ids}`);
      assert.deepEqual(reached.filter(([, seen]) => !seen), [], `${where}: whatever has the focus is in sight`);
      await run(`$$("#plan-cancel")[0].click()`);
      await decide(true);
      await editorGone();
    }
    await run(`localStorage.clear()`);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a long name, a long folder and a long message break nothing in the list of schedules", async () => {
    const marked = [`「${"資料夾".repeat(19)}」`, `“${"n".repeat(58)}”`];
    await run(`${planned} openedByApp(9); push({ id: "beside", terminal: 9 }); ${automation}; window.last = { at: day(0, 3), how: "failed", why: "unsent" };
      window.named = (name) => plans(plan({ name, folder: "/w/" + name.repeat(4) + "/shop", account: name, first: "word\\n".repeat(900), phone: true, on: true, tried: true, next: day(1), open: true, last }), plan({ name: "b", folder: "/w/" + name }), plan({ name: "c", tried: true, last: { ...last, how: "missed", why: "late" } }))`);
    for (const beside of [false, true]) {
      if (beside) await run(`$$("#settings-done")[0].click(); $$(".row .name")[0].click(); await till(() => $$("#side-name")[0].checkVisibility()); ${automation}`);
      for (const width of beside ? [861, 900, 1280] : [560, 861, 1280]) for (const lang of ["en", "zh"]) {
        await resize(width, 420);
        for (const name of marked) {
          await run(`settings.lang = "${lang}"; push({ id: "beside", terminal: 9 }); named(${JSON.stringify(name)})`);
          await shows(() => run(`const end = $$("#schedules .rows")[0].getBoundingClientRect(), box = (n) => n.getBoundingClientRect(), all = $$("#schedules .pref button");
            return [$$("#schedules b")[0]?.textContent, $$("#settings-body")[0].scrollWidth > $$("#settings-body")[0].clientWidth, $$("#schedules .rows *").filter((n) => n.checkVisibility() && (box(n).right > end.right || box(n).left < end.left)).length, all.filter((n) => n.scrollWidth > n.clientWidth).length,
              $$("#schedules .pref").filter((line) => { const at = [...line.querySelectorAll("b, p, button")].filter((n) => n.checkVisibility() && n.textContent).map(box); return at.some((r, i) => at.some((o, k) => k < i && r.left < o.right - 1 && o.left < r.right - 1 && r.top < o.bottom - 1 && o.top < r.bottom - 1)); }).length]`), [name, false, 0, 0, 0], `${lang}, ${width}, ${beside ? "beside an agent" : "alone"}, ${name.slice(0, 4)}`);
        }
      }
    }
    await run(`$$("#schedules .pref button")[2].click()`);
    for (const width of [560, 1280]) {
      await resize(width, 420);
      await shows(() => run(`return ["#plan", "#plan-what", "#plan-foot"].filter((what) => $$(what)[0].scrollWidth > $$(what)[0].clientWidth)`), [], `${width}`);
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("the log says of a schedule that it ran, waited, was missed or was left out", async () => {
    await run(`window.entry = (kind, why) => ({ at: Date.now(), kind, name: "nightly", tool: "claude", folder: "/h/shop", why });
      replies.activity = async () => [entry("started", "schedule"), entry("queued", "schedule"), entry("started", "queue"), entry("missed", "asleep"), entry("skipped", "open"), entry("skipped", "updating"), entry("skipped", "noFolder"), entry("missed", "late"), entry("unsent", "ended"), entry("skipped", "off"), entry("skipped", "coming"), entry("missed", "closed")];
      push(); on.noted({ payload: null }); ${automation}`);
    const log = () => run(`return $$("#did .did").map((n) => n.querySelector("p").textContent)`);
    await shows(log, ['"nightly" was started. It is one of your schedules.', '"nightly" had to wait in line. It is one of your schedules.', '"nightly" was started. It had waited in line until there was room.', '"nightly" was not started at its time. The computer was asleep, or its clock was changed.',
      '"nightly" was not started. Its last run was still open or waited in line.', '"nightly" was not started. Bellboard was about to close.', '"nightly" was not started. Its folder was not there.',
      '"nightly" was not started at its time. Something that it needs, such as its folder, did not answer in time.', 'The first message for "nightly" was not sent. Its tool had ended before that.', '"nightly" was not started. You switched it off or changed it just before that.', '"nightly" was not started. Its last run had not begun yet. Its folder may not have answered.', '"nightly" was not started at its time. Bellboard was not open.']);
    await run(`settings.lang = "zh"; push()`);
    await shows(log, ["開啟了「nightly」。這是你設定的排程。", "「nightly」要先輪候。這是你設定的排程。", "開啟了「nightly」。它一直輪候，直至有空位。", "「nightly」到了時間也沒有開啟。當時電腦在睡眠，或它的時鐘被更改過。", "沒有開啟「nightly」。它上一次的執行仍未關閉，或仍在輪候。", "沒有開啟「nightly」。當時 Bellboard 正準備關閉。", "沒有開啟「nightly」。當時找不到它的資料夾。",
      "「nightly」到了時間也沒有開啟。它需要的東西（例如資料夾）沒有及時回應。", "給「nightly」的第一則訊息沒有送出。它的工具在那之前已經結束。", "沒有開啟「nightly」。你在那之前剛把它關掉或修改了。", "沒有開啟「nightly」。它上一次的執行仍未開始，它的資料夾可能還未回應。", "「nightly」到了時間也沒有開啟。當時 Bellboard 沒有開啟。"]);
  });

  await scene("whoever ends the app hears that those in the line will not start", async () => {
    await run(`${full}openedByApp(1); push({ id: "A", terminal: 1 })`);
    const [ends, keeps] = ["Agents and other programs that run inside this window end with it. The conversations of Claude Code, Codex and Antigravity are kept.", "Agents and other programs that run inside this window stop, because Bellboard has to open again. The conversations of Claude Code, Codex and Antigravity are kept; you can go on with them under Past."];
    for (const [open, waiting, title, text] of [[3, 0, "Quit Bellboard and close 3 terminals?", ends], [1, 2, "Quit Bellboard and close 1 terminal?", `${ends} 2 agents in line will not start.`], [0, 1, "Quit Bellboard?", "1 agent in line will not start."]]) {
      await run(`on["quit-asked"]({ payload: { open: ${open}, waiting: ${waiting} } })`);
      assert.deepEqual(await question(title), [text, "Quit"]);
      await decide(false);
    }
    assert.equal((await called("quit")).length, 0);
    const closing = async () => { await run(`on["close-asked"]({ payload: "ask" })`); const text = await until(async () => { assert.ok(await run(`return $$("#closing")[0].open`)); return run(`return $$("#closing-text")[0].textContent`); }); await strike("Escape", 27); await until(async () => assert.equal(await run(`await framed(); return $$("#closing")[0].open`), false)); return text; };
    assert.match(await closing(), /inside this window end with it\.$/);
    await run(`waits(["/w/one"], ["/w/two"])`);
    assert.match(await closing(), /inside this window end with it, and 2 agents in line will not start\.$/);
    // A new version ends the app too.
    await run(`replies.update_now = () => Promise.reject("agentsRun"); on.newer({ payload: { version: "9.9.9", notes: "", percent: null } }); on["update-asked"]({})`);
    assert.equal((await question("Update to 9.9.9 and close every terminal here?"))[0], `${keeps} 2 agents in line will not start.`);
    await decide(false);
    await run(`on["terminal-ended"]({ payload: 1 }); on["update-asked"]({})`);
    assert.equal((await question("Update to 9.9.9?"))[0], "Bellboard has to open again. 2 agents in line will not start.");
    await decide(false);
    await run(`settings.lang = "zh"; push({ id: "A" }); on["quit-asked"]({ payload: { open: 0, waiting: 2 } })`);
    assert.deepEqual(await question("結束 Bellboard？"), ["輪候中的 2 個 agent 不會再開啟。", "結束程式"]);
    await decide(false);
  });

  await scene("about says how fresh the board is and what it costs", async () => {
    await run(`push(); on["settings-asked"]({ payload: "about" })`);
    assert.match(await run(`await wait(50); return $$("#fresh")[0].textContent + $$("#cost")[0].textContent`), /Updated \d\d:\d\d:\d\d.*The part that watches uses 1 MB of memory and 1\.0% of one CPU core; each refresh takes 1\.0 ms\. The window itself and the tools' own programs are not counted\.$/);
    assert.deepEqual(await run(`return [...$$("#folder-read")[0].firstElementChild.children].map((n) => n.textContent)`), ["Claude Code folder", "~/.claude"], "and where it looks: who misses an agent on the board finds that here");
    await run(`on.beat({ payload: { at: Date.now() - 9000, ms: 1, everyMs: 1000, rssMb: 1, cpuPct: 1 } })`);
    const said = await until(async () => {
      const text = await run(`return $$("#fresh.stale")[0]?.textContent`);
      assert.ok(text, "old data never looks new");
      return text;
    });
    assert.match(said, /No update for (9|\d\d) s/, "from the time of the data, not from when it came");
  });

  await scene("Escape and a click go to one thing only", async () => {
    await run(`push({ id: "A", job: "a" }); await bring(0); show(0, "Bash command\\n npm test\\n1. Yes"); await wait(50); push({ id: "A", terminal: 1, ...asks("ta", "Bash", "npm test") }); on["settings-asked"]({ payload: null }); await wait(700)`);
    await run(`$$(".xterm-helper-textarea")[0].focus()`);
    await strike("Escape", 27);
    assert.deepEqual([(await settingsAt())[0], (await called("terminal_type")).map((c) => c.text)], [true, ["\u001b"]], "in a terminal it is the agent's");
    await click("[data-new]");
    assert.equal(await run(`await wait(50); return $$("#new")[0].open`), true);
    await strike("Escape", 27);
    assert.deepEqual([(await settingsAt())[0], await run(`return $$("#new")[0].open`)], [true, false], "a dialog comes first");
    // The board comes back under the pointer, so a second click must not answer what is there.
    await run(`$$("#settings-done")[0].click(); $$(".ask .btn.go")[0].click()`);
    assert.deepEqual(await called("answer"), []);
    await run(`await wait(700)`);
    await click(".ask .btn.go");
    assert.equal((await called("answer")).length, 1);
  });

  await scene("an Escape that belongs to an input method leaves Settings open", async () => {
    await run(`openedByApp(1); push({ id: "A", terminal: 1 }); $$(".row .name")[0].click(); await till(() => $$("#say-text")[0].checkVisibility()); on["settings-asked"]({ payload: null }); $$("#say-text")[0].focus()`);
    const escape = (how) => run(`document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true, cancelable: true, ...${JSON.stringify(how)} })); return [$$("#settings")[0].hidden, document.activeElement.id]`);
    for (const how of [{ isComposing: true }, { keyCode: 229 }]) assert.deepEqual(await escape(how), [false, "say-text"], JSON.stringify(how));
    assert.equal((await escape({}))[0], true);
  });

  await scene("Settings makes way for what the user asks to see", async () => {
    await run(`window.counted = { waiting: 1 }; push({ id: "A", status: "waiting" }, { id: "B" }); on["settings-asked"]({ payload: null }); await wait(50)`);
    await click("#counts [data-state=waiting]");
    assert.deepEqual(await run(`await wait(50); return [$$("#settings")[0].hidden, $$("#board .name").map((n) => n.textContent)]`), [true, ["A"]]);
    await run(`localStorage.clear(); on["settings-asked"]({ payload: null }); on["go-to"]({ payload: "claude:B" }); await wait(50)`);
    assert.deepEqual(await run(`return [$$("#settings")[0].hidden, $$("#side-name")[0].textContent]`), [true, "B"]);
    // In a narrow window the panel has the whole width, and Settings still opens.
    await resize(700);
    assert.deepEqual(await run(`await wait(50); on["settings-asked"]({ payload: null }); await wait(50); return [$$("#settings")[0].checkVisibility(), $$("#side")[0].checkVisibility()]`), [true, false]);
    await click("#settings-done");
    assert.equal(await run(`await wait(50); return $$("#side")[0].checkVisibility()`), true, "and gives the room back");
    await run(`on["settings-asked"]({ payload: null }); await wait(50); $$(".bar [data-new]")[0].click(); await wait(50); $$("#folder")[0].value = "/w/shop"; $$("#new-start")[0].click()`);
    await until(async () => assert.deepEqual(await run(`return [$$("#settings")[0].hidden, $$(".term")[0]?.checkVisibility()]`), [true, true], "a new agent is seen at once"));
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a click on a count leads to these agents on the board, wherever the user is", async () => {
    await run(`window.counted = { waiting: 1 }; push({ id: "A", status: "waiting" }, { id: "B" })`);
    const waits = "#counts [data-state=waiting]";
    /** What is on the screen: the list of Past, the names on the board, the panel. And whether the count is chosen. */
    const seen = () => run(`const [past, board, side] = ["#past", "#board", "#side"].map((what) => $$(what)[0].checkVisibility()); return [past, board && $$("#board .name").map((n) => n.textContent), side, $$("${waits}")[0].getAttribute("aria-pressed")]`);
    for (const why of ["it is not chosen yet", "it is chosen already, and stays so"]) {
      await click("#past-toggle");
      assert.equal((await seen())[0], true);
      await click(waits);
      await shows(seen, [false, ["A"], false, "true"], why);
    }
    await click(waits);
    await shows(seen, [false, ["A", "B"], false, "false"], "on the board it turns the filter on and off");
    // In a narrow window the panel covers the board.
    await resize(800);
    for (const why of ["it is not chosen yet", "it is chosen already, and stays so"]) {
      await run(`$$(".row .name")[0].click()`);
      await shows(async () => (await seen()).slice(0, 3), [false, false, true]);
      await click(waits);
      await shows(seen, [false, ["A"], false, "true"], `narrow: ${why}`);
    }
    await resize(1280);
    await run(`$$(".row .name")[0].click()`);
    await click(waits);
    await shows(seen, [false, ["A", "B"], true, "false"], "beside the board the panel stays");
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a terminal that opens does not take the keys from Settings", async () => {
    await run(`push({ id: "T", job: "t" }); replies.open_here = () => new Promise((done) => { window.finish = () => done(1); }); await goOn(0); on["settings-asked"]({ payload: null }); await wait(50); document.activeElement.blur(); finish(); await wait(200)`); // on a Mac a click on a button leaves the focus nowhere
    await strike("Escape", 27);
    assert.deepEqual([await called("terminal_type"), await run(`return $$("#settings")[0].hidden`)], [[], true]);
  });

  await scene("Ctrl and a comma open Settings on Windows, also from a terminal", async () => {
    await send("Emulation.setUserAgentOverride", { userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)" });
    await run(`window.old = true`);
    await send("Page.reload");
    await until(async () => assert.ok(await run(`return !window.old && Boolean(window.on?.["quit-asked"])`), "the page is there again"));
    await run(`push({ id: "A", job: "a" }); await bring(0); $$(".xterm-helper-textarea")[0].focus()`);
    await strike(",", 188, 2);
    assert.deepEqual([await settingsAt(), await called("terminal_type")], [[true, "general"], []]);
    assert.equal(await run(`$$("#settings-nav [data-key=calls]")[0].click(); await wait(50); return $$("#settings-body .pref").length`), 5, "there is no menu bar, and no shell to ask");
    await send("Emulation.setUserAgentOverride", { userAgent: "" });
  });

  await scene("all accounts, and which one new agents get", async () => {
    await run(`push(); on["settings-asked"]({ payload: "accounts" }); await wait(50)`);
    assert.match(await run(`return $$("#settings-body")[0].textContent`), /show up here/);
    await run(`${accounts} push(); await wait(50)`);
    const seen = () => run(`await wait(50); return $$(".account").map((n) => [n.closest(".project").querySelector("h3").textContent, n.querySelector("b").textContent, n.querySelector("input").hidden, n.querySelector("input").checked, n.querySelector(".use").textContent, n.querySelectorAll(".account-limits .line").length])`);
    assert.deepEqual(await seen(), [["Claude Code", "usual account", false, true, "New agents use this", 2], ["Claude Code", "work", false, false, "Use for new agents", 0], ["Codex", "usual account", true, true, "", 1]]);
    assert.equal(await run(`return $$(".account")[1].textContent.includes("<b>me@example.com</b>")`), true, "text, not HTML");
    await click(".account:nth-child(2) .use");
    assert.deepEqual(await called("choose_account"), [{ tool: "claude", name: "work" }]);
    assert.deepEqual((await seen()).map((a) => a[4]), ["Use for new agents", "New agents use this", ""], "at once");
    await run(`replies.choose_account = () => Promise.reject("noAccount")`);
    await click(".account:nth-child(1) .use");
    assert.deepEqual((await seen()).map((a) => a[3]), [false, true, true], "it did not work, so nothing has changed");
    assert.match(await run(`return $$("#notice")[0].textContent`), /was not found/);
  });

  await scene("a new agent with a new account", async () => {
    await run(`${accounts} push(); $$("[data-new]")[0].click(); await wait(50); $$("#folder")[0].value = "/w/shop"; $$("#tools input")[0].click(); await wait(20)`);
    assert.deepEqual(await run(`return [$$("#account")[0].value, $$("#account option").map((o) => o.textContent), $$("#account-name")[0].hidden]`), ["", ["usual account", "work (<b>me@example.com</b>)", "Add another account…"], true]);
    await run(`const a = $$("#account")[0]; a.value = "+"; a.dispatchEvent(new Event("change")); $$("#account-name")[0].value = "a b"; replies.add_account = () => Promise.reject("accountName"); await start()`);
    assert.match(await run(`return $$("#new-error")[0].textContent`), /letters/);
    assert.deepEqual(await called("open_here"), [], "nothing is opened with the wrong account");
    await run(`replies.add_account = async () => "lab"; $$("#account-name")[0].value = "lab"; await start()`);
    assert.equal((await called("open_here"))[0].what.new.account, "lab");
    assert.deepEqual((await called("add_account")).at(-1), { tool: "claude", name: "lab", share: true });
    await run(`$$("[data-new]")[0].click(); await wait(50); $$("#tools input")[1].click(); await wait(20); await start()`);
    assert.equal((await called("open_here"))[1].what.new.account, "", "each tool has its own");
  });

  const openAccounts = `on["settings-asked"]({ payload: "accounts" }); await till(() => $$("#account-add")[0]?.checkVisibility())`;
  /** The buttons of this account in Settings. */
  const ofAccount = (name, words) => run(`const one = $$(".account").find((n) => n.querySelector("b").textContent === ${JSON.stringify(name)}); const button = [...one.querySelectorAll("button")].find((n) => n.textContent === ${JSON.stringify(words)} && n.checkVisibility()); button.scrollIntoView({ block: "nearest" }); button.focus(); button.click()`);

  await scene("another account is added in a dialog of its own, with the setup of the usual one, and then its tool opens its own sign-in", async () => {
    await run(`paths = { ...paths, kimi: "/h/bin/kimi", openclaw: "/h/bin/openclaw" }; ${accounts} push(); ${openAccounts}`);
    await click("#account-add");
    const seen = () => run(`return [$$("#another")[0].open, $$("#another-tools .tool").map((n) => n.textContent), $$("#another-tools .chosen")[0]?.textContent, document.activeElement.id, $$("#another-same")[0].checked, $$("#another-folder")[0].textContent.match(/~\\S*[a-z]/)?.[0], $$("#another-share")[0].checkVisibility()]`);
    await shows(seen, [true, ["Claude Code", "Codex", "Kimi Code", "OpenClaw"], "Claude Code", "another-name", true, "~/.claude-work", true]);
    const type = (name) => run(`const f = $$("#another-name")[0]; f.value = ${JSON.stringify(name)}; f.dispatchEvent(new Event("input", { bubbles: true }))`);
    await type("home");
    await shows(async () => (await seen())[5], "~/.claude-home");
    // What each tool shares, and what the user types in one that does not ask by itself.
    const pick = (i) => run(`$$("#another-tools input")[${i}].click()`);
    const words = async (i) => { await pick(i); return run(`await framed(); return [$$("#another-same-hint")[0].checkVisibility() ? $$("#another-same-hint")[0].textContent.split(/[,.]/)[0] : null, $$("#another-next")[0].textContent.split(".")[0], $$("#another-folder")[0].textContent.match(/~\\S*[a-z]/)[0]]`); };
    assert.deepEqual(await words(2), ["Skills and instructions are those of the usual account", "Kimi Code opens next: type /login in it to sign in", "~/.kimi-code-home"]);
    assert.deepEqual(await words(3), [null, "OpenClaw opens its own sign-in next", "~/.openclaw-home"], "one that shares nothing promises nothing");
    assert.deepEqual(await words(0), ["Settings", "Claude Code opens its own sign-in next", "~/.claude-home"]);
    // Refused: the dialog stays with what was typed.
    await run(`replies.add_account = () => Promise.reject("accountThere"); calls.length = 0`);
    await click("#another-save");
    await shows(() => run(`return [$$("#another-error")[0].textContent, document.activeElement.id, $$("#another-name")[0].value]`), ["There is an account or a folder with this name already. Use another name.", "another-name", "home"]);
    assert.deepEqual(await called("open_here"), [], "and no sign-in is opened with another account");
    await type("home2");
    await shows(() => run(`return $$("#another-error")[0].textContent`), "");
    await run(`replies.add_account = async ({ name }) => name; $$("#another-same")[0].click(); calls.length = 0`);
    await pressEnter();
    await shows(async () => [await called("add_account"), (await called("open_here")).map(({ what }) => what)], [[{ tool: "claude", name: "home2", share: false }], [{ signIn: { tool: "claude", account: "home2" } }]]);
    await shows(() => run(`return [$$("#another")[0].open, $$("#settings")[0].hidden]`), [false, true], "the terminal of the sign-in is in front");
    // Nothing of it is left the next time.
    await run(openAccounts);
    await click("#account-add");
    await shows(async () => [(await seen()).slice(4, 6), await run(`return $$("#another-name")[0].value`)], [[true, "~/.claude-work"], ""]);
  });

  await scene("once the user has signed in, the page is back at the accounts, and never while they look at something else", async () => {
    const signs = `replies.add_account = async ({ name }) => name; replies.open_here = async () => 7; ${accounts} madeAccounts[1].signedIn = false; push({ id: "A" }); ${openAccounts}`;
    await run(signs);
    const at = () => run(`return [$$("#settings")[0].hidden ? "terminal" : "settings", $$("#settings-nav [aria-current=true]")[0]?.dataset.key ?? ""]`);
    await ofAccount("work", "Sign in");
    await shows(async () => (await at())[0], "terminal");
    await shows(() => run(`return $$(".term").some((n) => n.checkVisibility())`), true);
    // It has failed: what the tool says of that stays in sight.
    await run(`on["terminal-ended"]({ payload: 7 }); madeAccounts[1].at = Date.now() + 50; push({ id: "A" }); await framed()`);
    assert.equal((await at())[0], "terminal");
    await run(`madeAccounts[1].signedIn = true; madeAccounts[1].at = Date.now() + 100; push({ id: "A" })`);
    await shows(at, ["settings", "accounts"]);
    // The same again, and the user has gone to an agent.
    await run(`$$("#settings-done")[0].click(); replies.open_here = async () => 8; madeAccounts[1].signedIn = false; push({ id: "A" }); ${openAccounts}`);
    await ofAccount("work", "Sign in");
    await shows(async () => (await at())[0], "terminal");
    await run(`await till(() => $$(".term").some((n) => n.checkVisibility())); $$(".row .name")[0].click(); await till(() => $$("#side-name")[0].textContent === "A");
      on["terminal-ended"]({ payload: 8 }); madeAccounts[1].signedIn = true; madeAccounts[1].at = Date.now() + 200; push({ id: "A" }); await framed(); await framed()`);
    assert.equal((await at())[0], "terminal");
    assert.equal(await run(`return $$("#side-name")[0].textContent`), "A");
  });

  await scene("an account has a name to show, and can be taken off the list, which leaves its folder", async () => {
    await run(`${accounts} madeAccounts[1].shares = true; madeAccounts.splice(2, 0, { ...madeAccounts[1], id: "claude@lab", name: "lab", email: "", shares: false }); push({ id: "A", account: "work", key: "claude@work:A" }); ${openAccounts}`);
    assert.deepEqual(await run(`return $$(".account").map((n) => [n.querySelector("b").textContent, ...[...n.querySelectorAll("button")].filter((b) => b.checkVisibility()).map((b) => b.textContent)])`),
      [["usual account"], ["work", "Manage…"], ["lab", "Manage…"], ["usual account"]], "the usual one is the tool's own");
    await ofAccount("work", "Manage…");
    await shows(() => run(`return [$$("#manage")[0].open, $$("#manage-h")[0].textContent, $$("#manage-label")[0].value, $$("#manage-label")[0].placeholder, $$("#manage-folder")[0].textContent, $$("#manage-share")[0].checkVisibility(), $$("#manage-shares")[0].textContent, document.activeElement.id]`),
      [true, "Claude Code · work", "", "work", "Its folder is ~/.claude-work.", false, "It has the setup of the usual account.", "manage-label"]);
    // Another name to show: it is that everywhere, and the account is the same one.
    await run(`replies.rename_account = async ({ name, label }) => { madeAccounts.find((a) => a.name === name).label = label; push({ id: "A", account: "work", key: "claude@work:A" }); }; calls.length = 0; $$("#manage-label")[0].value = " <b>Shop</b> "`);
    await pressEnter();
    await shows(() => called("rename_account"), [{ tool: "claude", name: "work", label: "<b>Shop</b>" }]);
    await shows(() => run(`return [$$("#manage")[0].open, $$(".account")[1].querySelector("b").textContent, $$(".row .tag")[0].title]`), [false, "<b>Shop</b>", "Claude Code · <b>Shop</b>"]);
    await ofAccount("<b>Shop</b>", "Manage…");
    await shows(() => run(`return [$$("#manage-h")[0].textContent, $$("#manage-label")[0].value, $$("#manage b").length]`), ["Claude Code · <b>Shop</b>", "<b>Shop</b>", 0]);
    await run(`calls.length = 0`);
    await click("#manage-save");
    await shows(() => run(`return $$("#manage")[0].open`), false);
    assert.deepEqual(await called("rename_account"), [], "nothing was changed");
    // Not while something runs with it.
    await run(`replies.forget_account = () => Promise.reject("accountBusy")`);
    await ofAccount("<b>Shop</b>", "Manage…");
    await click("#manage-forget");
    const [text] = await question("Take Claude Code · <b>Shop</b> off the list?");
    assert.match(text, /~\/\.claude-work stays/);
    await decide(true);
    await shows(() => run(`return $$("#notice")[0].textContent`), "Claude Code · <b>Shop</b>: An agent or a terminal is using this account. End it first.");
    await run(`replies.forget_account = async ({ name }) => { madeAccounts = madeAccounts.filter((a) => a.name !== name); push(); }; calls.length = 0`);
    await ofAccount("<b>Shop</b>", "Manage…");
    await click("#manage-forget");
    await question("Take Claude Code · <b>Shop</b> off the list?");
    await decide(false);
    assert.deepEqual(await called("forget_account"), []);
    await ofAccount("<b>Shop</b>", "Manage…");
    await click("#manage-forget");
    await question("Take Claude Code · <b>Shop</b> off the list?");
    await decide(true);
    await shows(async () => [await called("forget_account"), await run(`return $$(".account").map((n) => n.querySelector("b").textContent)`)], [[{ tool: "claude", name: "work" }], ["usual account", "lab", "usual account"]]);
  });

  await scene("an account from before can have the setup of the usual one, and says what stays its own", async () => {
    await run(`${accounts} push(); ${openAccounts}; replies.share_account = async () => { madeAccounts[1].shares = true; push(); return ["settings.json", "skills"]; }`);
    await ofAccount("work", "Manage…");
    const says = () => run(`return [$$("#manage-shares")[0].textContent, $$("#manage-share")[0].checkVisibility()]`);
    await shows(says, ["It has a setup of its own.", true]);
    await click("#manage-share");
    await shows(says, ["It has the setup of the usual account. These were there already and stay its own: settings.json and skills.", false]);
    assert.deepEqual(await called("share_account"), [{ tool: "claude", name: "work" }]);
    await shows(() => run(`return $$("#manage")[0].contains(document.activeElement) && document.activeElement !== $$("#manage")[0]`), true, "the keys are still somewhere");
    // From here the user signs in to it anew.
    await run(`calls.length = 0`);
    await click("#manage-sign-in");
    await shows(async () => (await called("open_here")).map(({ what }) => what), [{ signIn: { tool: "claude", account: "work" } }]);
  });

  await scene("an account of cswap is replaced by one of its own, which the user signs in to once", async () => {
    await run(`${accounts} madeAccounts.splice(1, 1, { ...madeAccounts[0], id: "claude@cswap-1", name: "cswap-1", chosen: false, watched: true, email: "Jo.Smith+x@example.com", limits: [] }); replies.add_account = async ({ name }) => name; push(); ${openAccounts}`);
    await ofAccount("cswap-1", "Move to Bellboard…");
    await shows(() => run(`return [$$("#another")[0].open, $$("#another-name")[0].value, $$("#another-tools")[0].checkVisibility(), $$("#another-from")[0].textContent]`),
      [true, "jo-smith-x", false, "This takes the place of “cswap-1” of cswap. Sign in once as Jo.Smith+x@example.com. Nothing is copied from cswap, and what it has stays as it is."]);
    await click("#another-save");
    await shows(async () => [await called("add_account"), (await called("open_here")).map(({ what }) => what)], [[{ tool: "claude", name: "jo-smith-x", share: true }], [{ signIn: { tool: "claude", account: "jo-smith-x" } }]]);
  });

  await scene("an account says when its sign-in is that of another one, and when a key takes its place", async () => {
    await run(`${accounts} madeAccounts[1].same = ""; madeAccounts[2].byKey = true; push(); ${openAccounts}`);
    const wrong = () => run(`return $$(".account").map((n) => [...n.querySelectorAll(".wrong")].filter((p) => p.checkVisibility()).map((p) => p.textContent))`);
    await shows(wrong, [[], ["This is the same sign-in as usual account: what one of them uses counts for both. For another account, sign in again, in a private window of the browser."], ["It works with a key from its settings, and not with a sign-in."]]);
    await run(`calls.length = 0`);
    await ofAccount("work", "Sign in again");
    await shows(async () => (await called("open_here")).map(({ what }) => what), [{ signIn: { tool: "claude", account: "work" } }]);
  });

  await scene("the other tools say how they change accounts by themselves, and which have only one", async () => {
    await run(`paths = { ...paths, opencode: "/h/bin/opencode", cursor: "/h/bin/cursor-agent", muse: "/h/bin/muse" }; ${accounts} push(); ${openAccounts}`);
    const seen = () => run(`return [$$("#other-accounts .pref").map((n) => [n.querySelector("b").textContent, n.querySelector(".small").textContent, n.querySelector("button").textContent]), $$("#other-accounts > .small")[0].textContent]`);
    await shows(seen, [[["OpenCode", "Keeps several accounts by itself. To change to another one, use: opencode auth switch <provider> <name>", "Add an account…"]], "Bellboard knows of no way to keep several accounts of these apart: Cursor and Muse Code."]);
    await run(`$$("#other-accounts button")[0].scrollIntoView({ block: "nearest" }); ${calm}`);
    await click("#other-accounts button");
    await shows(async () => (await called("open_here")).map(({ what }) => what), [{ signIn: { tool: "opencode", account: null } }]);
    await run(`paths = { claude: "/h/bin/claude" }; push(); ${openAccounts}`);
    await shows(() => run(`return $$("#other-accounts")[0].hidden`), true, "there is nothing to say");
  });

  await scene("a conversation goes on with another account, only after a yes", async () => {
    const asks = "Continue “A” with “work”?";
    await run(`${accounts} push({ id: "A", job: "a" }); await bring(0); push({ id: "A", terminal: 1 }); await till(() => $$("#side-account")[0].checkVisibility()); calls.length = 0;
      window.choose = (name) => { const a = $$("#side-account")[0]; a.value = name; a.dispatchEvent(new Event("change")); }; choose("work")`);
    await question(asks);
    assert.equal(await run(`return $$("#side-account")[0].value`), "");
    await decide(false);
    assert.deepEqual(await called("open_here"), [], "Cancel means no");
    // The old one ends while the new one is on its way.
    await run(`replies.open_here = () => new Promise((done) => { window.finish = () => done(2); }); choose("work")`);
    await question(asks);
    await decide(true);
    await run(`await till(() => window.finish);
      push({ id: "A", terminal: 1 }); on["terminal-ended"]({ payload: 1 }); push(); await till(() => !$$(".row").length); finish(); await till(() => $$(".term")[1]?.checkVisibility());
      push({ id: "A", key: "claude@work:A", account: "work", terminal: 2 })`);
    assert.deepEqual((await called("open_here"))[0].what, { continue: { key: "claude:A", account: "work", shown: "" } });
    await shows(() => run(`return [$$("#side-tool")[0].textContent, $$("#side-account")[0].value, $$(".row .tag")[0].textContent, $$("#terms > *").filter((n) => !n.hidden).length]`), ["Claude Code · work", "work", "Claude · work", 1]);
    await terminalHasKeys();
    await press("x");
    await shows(async () => (await called("terminal_type")).at(-1), { id: 2, text: "x" });
    await run(`push({ id: "C", tool: "codex", key: "codex:C" }); await till(() => $$(".row .name")[0].textContent === "C"); $$(".row .name")[0].click(); await till(() => $$("#side-name")[0].textContent === "C")`);
    assert.equal(await run(`return $$("#side-account")[0].hidden`), true, "Codex has no way to do this");
    // Once more, before the board says that it goes on with that account.
    await run(`calls.length = 0; replies.open_here = async () => 3; push({ id: "D" }); await till(() => $$(".row .name")[0].textContent === "D"); $$(".row .name")[0].click(); choose("work")`);
    await question("Continue “D” with “work”?");
    await decide(true);
    await until(async () => assert.equal(await run(`return $$(".term").findIndex((n) => n.checkVisibility())`), 2));
    await run(`choose("work")`);
    assert.deepEqual([await run(`return $$("dialog[open]").length`), (await called("open_here")).length], [0, 1]);
  });

  await scene("every agent says with which account it runs, where its tool has more than one", async () => {
    const said = () => run(`return [$$(".row .tag:not(.kind)").map((n) => n.textContent), $$("#side-tool")[0].checkVisibility() ? $$("#side-tool")[0].textContent : null]`);
    const team = `{ id: "A" }, { id: "B", account: "work", key: "claude@work:B" }, { id: "C", tool: "codex", key: "codex:C" }`;
    await run(`${accounts} push(${team})`);
    await shows(said, [["Claude · usual", "Claude · work", "Codex"], null], "of Codex there is only one");
    assert.equal(await run(`return $$(".row .tag")[0].title`), "Claude Code · usual account", "a row has little room, so the words are shorter there");
    for (const [i, name] of [[0, "Claude Code · usual account"], [1, "Claude Code · work"], [2, "Codex"]]) {
      await run(`$$(".row .name")[${i}].click()`);
      await shows(async () => (await said())[1], name);
    }
    await run(`settings.lang = "zh"; push(${team})`);
    await shows(async () => (await said())[0], ["Claude · 平時", "Claude · work", "Codex"]);
    // Beside a terminal there is no room for all of the row. The account can be read, and that is what tells two agents apart.
    for (const lang of ["en", "zh"]) for (const width of [861, 900]) {
      await resize(width);
      await run(`settings.lang = "${lang}"; const since = Date.now() - 95_000; push({ id: "A", name: "fix the login page", status: "busy", since }, { id: "B", name: "new checkout", account: "work", key: "claude@work:B", status: "busy", since }, { id: "C", tool: "codex", key: "codex:C" })`);
      await shows(() => run(`return $$(".row .two").slice(0, 2).map((tag) => [...tag.children].every((n) => n.scrollWidth <= n.clientWidth))`), [true, true], `${width}, ${lang}`);
      // The longest name that an account can have leaves the others their place.
      await run(`push({ id: "A", name: "fix the login page", account: "a-long-name-of-24-letters", key: "claude@l:A", status: "waiting", since: Date.now() - 95_000 })`);
      await shows(() => run(`const [line] = $$(".row .line"); return [line.scrollWidth <= line.clientWidth, ...[...line.querySelectorAll(".name, .two > :last-child, .state")].map((n) => n.clientWidth > 30)]`), [true, true, true, true], `${width}, ${lang}`);
    }
    await send("Emulation.clearDeviceMetricsOverride");
    await run(`settings.lang = "en"; madeAccounts.splice(1, 1); push({ id: "A" })`);
    await shows(async () => (await said())[0], ["Claude Code"], "with one there is nothing to tell apart");
    // One in the line has the account that its row says. A schedule without a name gets one only when it runs.
    await run(`${accounts} push(); on.auto({ payload: { idle: [], queue: [null, "work"].map((account, i) => ({ id: i + 1, tool: "claude", folder: "/w/shop", account, since: Date.now(), why: "most", schedule: null, phone: false })), load: null, held: "most", working: 0 } })`);
    await shows(() => run(`return $$("#queue .pref").map((n) => n.querySelector(".tag").textContent)`), ["Claude Code · usual account", "Claude Code · work"]);
  });

  /** `at(days, hour)`: that day at that hour, in seconds, as the app gives such a time. `isFull(i, until, next)`: that account
   *  is at its limit. `rule(folder, name, tool)`: one that the app has. */
  const limits = `${accounts} window.at = (days, hour, minute = 0) => { const day = new Date(); day.setDate(day.getDate() + days); return Math.floor(day.setHours(hour, minute, 59) / 1000); };
    window.isFull = (i, until, next) => Object.assign(madeAccounts[i], { full: true, until, next, limits: [{ ...limit(300, 100), resetsAt: until }] });
    window.isFree = (i) => Object.assign(madeAccounts[i], { full: false, until: null, next: null });
    window.rule = (folder, name, tool = "claude") => ({ tool, folder, name });
    window.madeRules = [];`;
  const inAccounts = `on["settings-asked"]({ payload: "accounts" })`;

  await scene("an account says its plan, its limits and when they start again, and what is wrong with it", async () => {
    await run(`${limits} madeAccounts[0].signedIn = false; madeAccounts[0].limits = []; isFull(1, at(0, 23, 59), null); Object.assign(madeAccounts[2], { plan: "plus", limits: [{ ...limit(10080, 14), resetsAt: at(1, 9) }, { ...limit(300, 62), resetsAt: at(-1, 9) }] }); push(); ${inAccounts}`);
    const seen = () => run(`return $$(".account").map((n) => [n.querySelector("b").textContent, n.querySelector(".tag").textContent, ...[...n.querySelectorAll(".account-limits .resets, :scope > .small")].filter((p) => p.checkVisibility()).map((p) => p.textContent.replace(/as of .+/, "as of then"))])`);
    await shows(seen, [
      ["usual account", "max", "Not signed in."],
      ["work", "max", "<b>me@example.com</b>", "resets 23:59", "At its limit until 23:59.", "as of then"],
      ["usual account", "plus", "resets tomorrow 09:00", "", "as of then"],
    ], "a reset that is over is not one to come");
    assert.deepEqual(await run(`return $$(".account").map((n) => [...n.querySelectorAll("button")].some((b) => b.checkVisibility() && b.textContent === "Sign in"))`), [true, false, false], "who is not signed in can do so there");
    // A Claude Code that is too old is never asked who is signed in. What its agents say of the limits is there all the same.
    await run(`Object.assign(madeAccounts[0], { signedIn: undefined, plan: "", tooOld: true }); isFull(1, null, null); push()`);
    const old = "Not asked who is signed in: that needs Claude Code 2.1.317 or newer.";
    await shows(async () => (await seen()).slice(0, 2), [["usual account", "", "This tool has not said how much is used.", old], ["work", "max", "<b>me@example.com</b>", "", "At its limit.", "as of then"]]);
    await run(`madeAccounts[0].limits = [limit(300, 10)]; settings.lang = "zh"; push()`);
    await shows(async () => (await seen())[0].at(-1), "未有查詢誰已登入：這需要 Claude Code 2.1.317 或更新的版本。");
    // One that has been asked, and takes its time.
    await run(`Object.assign(madeAccounts[0], { tooOld: undefined, unanswered: true }); push()`);
    await shows(async () => (await seen())[0].at(-1), "Claude Code 還未回答誰已登入。");
    await run(`settings.lang = "en"; push()`);
    await shows(async () => (await seen())[0].at(-1), "Claude Code has not answered yet who is signed in.");

    // The promise, and with it the first account, without scrolling in the smallest window.
    const promise = "Bellboard never changes the account by itself and never touches a sign-in.";
    await resize(560, 420);
    await run(`madeRules = [rule("/h/projects/shop", "work")]; push(); $$("#settings-body")[0].scrollTop = 0`);
    await until(async () => assert.deepEqual(await run(`const box = $$("#settings-body")[0].getBoundingClientRect(), inside = (n) => { const r = n.getBoundingClientRect(); return r.top >= box.top && r.bottom <= box.bottom; };
      return [$$("#settings-body p").filter((n) => n.textContent === ${JSON.stringify(promise)}).map(inside), inside($$(".account")[0])]`), [[true], true]));
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("Look again asks every account now, once, and says so until that is done", async () => {
    await run(`${limits} push(); ${inAccounts}; replies.ask_accounts = () => new Promise((done) => { window.answered = done; })`);
    const word = () => run(`const node = $$("#accounts-again")[0]; return node.checkVisibility() ? [node.textContent, node.getAttribute("aria-disabled")] : null`);
    await shows(word, ["Look again", "false"]);
    await click("#accounts-again", 2);
    await shows(word, ["Looking…", "true"]);
    await run(`$$("#accounts-again")[0].click(); push()`);
    assert.equal((await called("ask_accounts")).length, 1);
    await run(`answered()`);
    await shows(word, ["Look again", "false"]);
    await run(`settings.usage = false; push()`);
    await shows(word, null, "nothing is asked then, and that is what the user has chosen");
  });

  await scene("a folder gets an account of its own in Settings, and gives it back", async () => {
    const part = () => run(`const node = $$("#account-rules")[0]; return node?.checkVisibility() ? $$("#account-rules .pref").map((n) => [n.querySelector("b").textContent, n.querySelector(".small").textContent]) : null`);
    await run(`${limits} madeAccounts.splice(1, 1); push({ id: "A" }); ${inAccounts}`);
    await shows(() => run(`return $$(".account").length`), 2);
    assert.equal(await part(), null, "with one account of each tool there is nothing to choose");
    const x = "<img src=x onerror=window.hacked=1>";
    await run(`${limits} madeAccounts[1].name = "${x}"; push({ id: "A" })`);
    await shows(part, []);
    await run(`$$("#rule-add")[0].scrollIntoView({ block: "nearest" })`);
    await click("#rule-add");
    const dialog = () => run(`return [$$("#rule")[0].open, $$("#rule-account option").map((o) => o.textContent), $$("#rule-account")[0].selectedOptions[0]?.textContent, $$("#rule-folder")[0].value, document.activeElement.id, $$("#rule-error")[0].textContent]`);
    const both = ["Claude Code · usual account", `Claude Code · ${x}`];
    await shows(dialog, [true, both, both[1], "", "rule-folder", ""], "of Codex there is only one, and a rule for the account that is used anyway changes little");
    // The folder is chosen as in the dialog for a new agent, and the app decides whether it is there.
    await run(`replies.rule_put = async () => { throw "noFolder"; }; $$("#rule-folders button")[0].click(); $$("#rule-save")[0].click()`);
    await shows(dialog, [true, both, both[1], "/w/shop", "rule-folder", "This folder was not found. Type the full path, for example ~/projects/shop."]);
    await run(`replies.rule_put = async ({ tool, folder, name }) => { madeRules = [rule("/h/projects/" + "a-long-name/".repeat(9) + "shop", name, tool), rule("/w/${x}", "")]; push({ id: "A" }); }; const f = $$("#rule-folder")[0]; f.value = "~/projects"; f.dispatchEvent(new Event("input", { bubbles: true }))`);
    await shows(async () => (await dialog()).at(-1), "", "it goes once something is changed there");
    await run(`$$("#rule-save")[0].click()`);
    await until(async () => assert.equal(await run(`return $$("#rule")[0].open`), false));
    assert.deepEqual((await called("rule_put")).at(-1), { tool: "claude", folder: "~/projects", name: x });
    const says = (name) => `In this folder and below, new agents use Claude Code · ${name}.`;
    await shows(part, [[`~/projects/${"a-long-name/".repeat(9)}shop`, says(x)], [`/w/${x}`, says("usual account")]]);
    assert.deepEqual(await run(`return [$$("#settings img").length, window.hacked ?? 0]`), [0, 0]);

    // Taken away with the keyboard, one after the other, each after a yes: there is no way back. The focus stays in the list.
    const where = `Remove the rule for ~/projects/${"a-long-name/".repeat(9)}shop?`;
    await run(`replies.rule_remove = async ({ folder }) => { madeRules = madeRules.filter((one) => one.folder !== folder); push({ id: "A" }); }; $$("#account-rules .pref button")[0].focus(); $$("#account-rules .pref button")[0].click()`);
    assert.deepEqual(await question(where), [`New agents there use ${both[1]} now. Without it, the rule of the nearest folder above counts, or else the account chosen for new agents.`, "Remove"]);
    await decide(false);
    assert.deepEqual([(await part()).length, await called("rule_remove")], [2, []], "Cancel means no");
    await run(`$$("#account-rules .pref button")[0].click()`);
    await question(where);
    await decide(true);
    await shows(async () => (await part()).length, 1);
    assert.deepEqual([await run(`return document.activeElement === $$("#account-rules .pref button")[0]`), (await called("rule_remove")).map(({ tool, folder }) => [tool, folder.endsWith("/shop")])], [true, [["claude", true]]]);
    // A click right after the list has moved was aimed at the rule that stood there before.
    await run(`madeRules = [rule("/w/new", "", "claude"), ...madeRules]; calls.length = 0; push({ id: "A" }); $$("#account-rules .pref button")[0].dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 }))`);
    assert.deepEqual([await called("rule_remove"), await run(`return $$("dialog[open]").length`)], [[], 0]);
    await run(`replies.rule_remove = async () => { throw "failed"; }; ${calm}`);
    await click("#account-rules .pref button");
    await question("Remove the rule for /w/new?");
    await decide(true);
    await shows(() => run(`return $$("#notice")[0].checkVisibility() && $$("#notice")[0].textContent`), "/w/new: That did not work. Please try again.");
    // A rule stays in the list while its tool has only this account: it can still be taken away.
    await run(`madeAccounts.splice(1, 1); push({ id: "A" })`);
    await shows(async () => [(await part()).length, await run(`return $$("#rule-add")[0].checkVisibility()`)], [2, false]);
  });

  await scene("the question before a rule is removed names the account that the rule has by now", async () => {
    await run(`${limits} madeRules = [rule("/w/shop", "work")]; push({ id: "A" }); ${inAccounts}`);
    const says = () => run(`return $$("#account-rules .pref .small").map((n) => n.textContent)`);
    await shows(says, ["In this folder and below, new agents use Claude Code · work."]);
    // Another one takes its place. The line in the list stays the same one.
    await run(`madeRules = [rule("/w/shop", "")]; push({ id: "A" })`);
    await shows(says, ["In this folder and below, new agents use Claude Code · usual account."]);
    await run(`$$("#account-rules .pref button")[0].click()`);
    const [text] = await question("Remove the rule for /w/shop?");
    assert.match(text, /^New agents there use Claude Code · usual account now\./);
    await decide(false);
  });

  /** What the app says of a folder: the rules here are for /h/shop and all below it. `~` and `..` are for the app to read. */
  const ruled = `${limits} window.under = ["~/shop", "~/shop/web", "~/x/../shop", "/h/shop"]; madeRules = [rule("/h/shop", "work")];
    replies.rule_for = async ({ tool, folder }) => (tool === "claude" && under.includes(folder) ? madeRules[0] : null);`;

  await scene("the dialog for the account of a folder says which one is used there now, before another takes its place", async () => {
    await run(`${ruled} madeAccounts.push({ ...madeAccounts[1], id: "claude@home", name: "home" }, { ...madeAccounts[1], id: "codex@work", tool: "codex" }); push({ id: "A" }, { id: "B", cwd: "/h/shop" }); ${inAccounts}; await till(() => $$("#rule-add")[0]?.checkVisibility()); $$("#rule-add")[0].click()`);
    const now = () => run(`const node = $$("#rule-now")[0]; return node?.checkVisibility() ? node.textContent : ""`);
    const type = (folder) => run(`const f = $$("#rule-folder")[0]; f.value = "${folder}"; f.dispatchEvent(new Event("input", { bubbles: true }))`);
    const choose = (id) => run(`const a = $$("#rule-account")[0]; a.value = "${id}"; a.dispatchEvent(new Event("change", { bubbles: true }))`);
    await choose("claude@home");
    const buttons = () => run(`return $$("#rule-save, #rule-account").map((n) => { const { x, y } = n.getBoundingClientRect(); return [x, y]; })`);
    const before = await buttons();
    assert.deepEqual([await now(), await called("rule_for")], ["", []], "nobody has said which folder");
    const works = "Now: work, from the rule for ~/shop";
    await type("~/shop/web");
    await shows(now, works);
    assert.deepEqual(await buttons(), before, "nothing moves under who is about to click");
    await run(`$$("#rule-folders button").find((n) => n.textContent === "/w/shop").click()`);
    await shows(now, "", "no rule reaches there");
    await type("~/shop");
    await shows(now, works);
    // The rule is one of Claude Code, and each tool has its own.
    await choose("codex@work");
    await shows(now, "");
    await choose("claude@home");
    await shows(now, works);
    await run(`settings.lang = "zh"; push({ id: "A" })`);
    await shows(now, "現時：work（規則：~/shop）");
    // The end of a folder tells it from the others. It is there also in the smallest window, and nothing of the line is cut.
    await resize(560, 420);
    for (const lang of ["en", "zh"]) for (const folder of ["projects/shop", `projects/${"a-long-name/".repeat(9)}shop`]) {
      await run(`settings.lang = "${lang}"; under = ["~/${folder}"]; madeRules = [rule("/h/${folder}", "work")]; push({ id: "A" })`);
      await type(`~/${folder}`);
      await shows(() => run(`const node = $$("#rule-now")[0]; return [/\\/shop）?$/.test(node.textContent), node.scrollHeight - node.clientHeight < 7 && node.offsetHeight === 32 && node.scrollWidth <= node.clientWidth, node.title.includes("~/${folder}")]`), [true, true, true], `${lang}, ${folder}`);
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("while the accounts and rules cannot be read the page says so, changes nothing, and names no rule", async () => {
    await run(`${ruled} madeRules = []; window.unread = true; replies.rule_for = async () => { throw "accountsUnread"; }; for (const what of ["choose_account", "rule_put", "add_account"]) replies[what] = async () => { throw "accountsUnread"; };
      push({ id: "A" }); ${inAccounts}`);
    const said = () => run(`return $$("#settings-body p.wrong").filter((n) => n.checkVisibility()).map((n) => n.textContent)`);
    await shows(said, ["The accounts and the rules could not be read. Until they can be, nothing is changed here, and no rule counts."]);
    // What is tried all the same is refused with the reason, and nothing looks as if it had been done.
    const refused = "The accounts and the rules for folders could not be read, so nothing was done. Please try again in a moment.";
    await run(`$$(".account input")[1].click()`);
    await shows(() => run(`return [$$("#notice")[0].textContent, $$(".account input").map((n) => n.checked)]`), [refused, [true, false, true]]);
    await run(`$$("#rule-add")[0].click(); $$("#rule-folder")[0].value = "~/shop"; $$("#rule-save")[0].click()`);
    await shows(() => run(`return $$("#rule-error")[0].textContent`), refused);
    await run(`$$("#rule-cancel")[0].click(); $$("#settings-done")[0].click(); $$("[data-new]")[0].click(); const f = $$("#folder")[0]; f.value = "~/shop"; f.dispatchEvent(new Event("input", { bubbles: true }))`);
    // Beside the account that the dialog shows, and that is the one which the agent gets.
    const seen = (id) => run(`const why = $$("#" + "${id}-why")[0]; return [$$("#${id}")[0].value, why.checkVisibility() ? why.textContent : ""]`);
    const unread = "The accounts and the rules could not be read.";
    await shows(() => seen("account"), ["", unread]);
    // Also where only one account is known: the others can be such that only the file knows of them. In the smallest window
    // and in both languages it is whole. Some fonts are a little higher than a line, so only half a line more is one that is cut.
    const whole = async (id) => {
      await resize(560, 420);
      for (const [lang, words] of [["zh", "未能讀取帳戶和規則的記錄。"], ["en", unread]]) {
        await run(`settings.lang = "${lang}"; push({ id: "A" })`);
        await shows(() => seen(id), ["", words]);
        assert.deepEqual(await run(`const why = $$("#${id}-why")[0]; return [why.scrollHeight - why.clientHeight < 7 && why.scrollWidth <= why.clientWidth, why.parentElement.offsetHeight === $$("#${id}")[0].offsetHeight]`), [true, true], `${id}, ${lang}: it is whole, and what is under it stays where it is`);
      }
      await send("Emulation.clearDeviceMetricsOverride");
    };
    await run(`window.all = madeAccounts; madeAccounts = all.filter((a) => a.id !== "claude@work"); push({ id: "A" })`);
    await whole("account");
    await run(`madeAccounts = all; push({ id: "A" })`);
    await run(`await start()`);
    assert.deepEqual((await called("open_here")).at(-1).what.new.account, "");
    await run(`$$("[data-new]")[0].click(); const a = $$("#account")[0]; a.value = "work"; a.dispatchEvent(new Event("change", { bubbles: true }))`);
    await shows(() => seen("account"), ["work", ""], "whoever picks one needs no rule");
    await run(`$$("#new-cancel")[0].click(); ${planned} ${automation}; await till(() => $$("#schedule-add")[0]?.checkVisibility()); $$("#schedule-add")[0].click()`);
    await editorOpen("New schedule");
    await shows(() => seen("plan-account"), ["", unread]);
    await run(`madeAccounts = all.filter((a) => a.id !== "claude@work"); push({ id: "A" })`);
    await whole("plan-account");
    await run(`madeAccounts = all; push({ id: "A" }); $$("#plan-cancel")[0].click(); replies.activity = async () => [{ at: Date.now(), kind: "skipped", name: "", tool: "claude", folder: "/h/shop", why: "accountsUnread" }]; on.noted({ payload: null })`);
    await shows(() => run(`return $$("#did .did p")[0]?.textContent`), '"shop" was not started. The accounts and the rules for folders could not be read, so its account was not certain.');
    // It can be read again.
    await run(`unread = false; madeRules = [rule("/h/shop", "work")]; push({ id: "A" }); ${inAccounts}`);
    await shows(said, []);
    await run(`settings.lang = "zh"; unread = true; push({ id: "A" })`);
    await shows(said, ["未能讀取帳戶和規則的記錄。在可以讀取之前，這裏不會作任何改變，規則也不會生效。"]);
    // A choice in the icon's menu is refused too. That has no room for a reason, so the app asks for this section and says it.
    await run(`settings.lang = "en"; push({ id: "A" }); $$("#settings-done")[0].click(); ${inAccounts}; on.refused({ payload: "accountsUnread" })`);
    const notice = () => run(`return $$("#notice")[0].checkVisibility() && $$("#notice")[0].textContent`);
    await shows(async () => [await notice(), (await said()).length], [refused, 1]);
    // Once they can be read, nothing says any more that they could not, whether it was refused in the menu or here.
    const known = `unread = false; push({ id: "A" }); await framed()`;
    await run(known);
    assert.deepEqual([await notice(), await said()], [false, []]);
    await run(`unread = true; push({ id: "A" }); $$(".account input")[1].click()`);
    await shows(notice, refused);
    await run(known);
    assert.equal(await notice(), false);
  });

  await scene("why a choice in the icon's menu was refused is said until it is over, and never on the board", async () => {
    await run(`${limits} push({ id: "A" })`);
    const notice = () => run(`await framed(); return [$$("#notice")[0].checkVisibility() ? $$("#notice")[0].textContent : "", $$("#settings")[0].checkVisibility()]`);
    for (const [why, words] of [
      ["accountsUnread", "The accounts and the rules for folders could not be read, so nothing was done. Please try again in a moment."],
      ["noAccount", "The folder of this account was not found."],
      ["failed", "That did not work. Please try again."],
    ]) for (const [then, does, inSettings] of [
      ["a choice there has worked", `on.refused({ payload: null })`, true],
      ["the user does something else in Settings", `$$(".account input")[1].click()`, true],
      ["the user goes back to the board", `$$("#settings-done")[0].click()`, false],
    ]) {
      // As the app does it: the accounts come up, and then the reason.
      await run(`${inAccounts}; on.refused({ payload: "${why}" }); push({ id: "A" }); push({ id: "A" })`);
      assert.deepEqual(await notice(), [words, true], why);
      await run(does);
      await shows(notice, ["", inSettings], `${why}: ${then}`);
    }
  });

  await scene("a conversation from before goes on only once it is known with which account, and the page says why not", async () => {
    await run(`${limits} window.unread = true; window.its = {}; replies.past = async () => [{ key: "past:claude:old", tool: "claude", sessionId: "old", name: "an old one", cwd: "/w/shop", at: Date.now(), ...its }]; replies.open_here = async () => { throw "accountsUnread"; };
      push(); $$("#past-toggle")[0].click(); await till(() => $$("#past .name").length); $$("#past .name")[0].click(); await till(() => $$("#side-here")[0].checkVisibility()); ${calm}`);
    await click("#side-here");
    const seen = () => run(`return [$$("#side-name")[0].textContent, $$("#side-tool")[0].textContent, $$("#side-error")[0].textContent, $$("#side-here")[0].checkVisibility()]`);
    const why = "The accounts and the rules for folders could not be read, so nothing was done. Please try again in a moment.";
    await shows(seen, ["an old one", "Claude Code · usual account", why, true], "where the user has clicked, and they can try it again");
    // The list was made while nobody knew more. Once that is known it is made again, without a click. A hidden page draws
    // nothing of that before it is seen again.
    const before = (await called("past")).length;
    await run(`window.changes = 0; new MutationObserver((all) => { changes += all.length; }).observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
      look = { visible: false, front: false }; beat(); for (let i = 0; i < 50 && (!i || changes); i++) { changes = 0; await framed(); }
      its = { account: "work" }; unread = false; push(); await asked("past", ${before + 1}); await wait(300)`);
    assert.equal(await run(`return changes`), 0, "nobody looks");
    await run(`look = {}; beat()`);
    await shows(seen, ["an old one", "Claude Code · work", "", true], "and nothing asks the user to wait any more");
    const times = (await called("past")).length;
    await run(`push(); push()`);
    assert.equal((await called("past")).length, times, "and only then");
  });

  // What the app has kept of the only one there: `its` is the account that it goes on with, an empty name for the usual one.
  const oldOne = `${limits} window.its = ""; replies.past = async () => [{ key: "past:claude:old", tool: "claude", sessionId: "old", name: "an old one", cwd: "/w/shop", at: Date.now(), ...(its && { account: its }) }];
    push(); $$("#past-toggle")[0].click(); await till(() => $$("#past .name").length); $$("#past .name")[0].click(); await till(() => $$("#side-here")[0].checkVisibility());`;
  /** With which account the panel says that it is, twice, whether it can go on, and what was wrong. */
  const itsAccount = () => run(`const select = $$("#side-account")[0]; return [$$("#side-tool")[0].textContent, select.checkVisibility() && select.selectedOptions[0].textContent, $$("#side-here")[0].checkVisibility(), $$("#side-error")[0].textContent]`);
  const continues = async () => (await called("open_here")).map(({ what }) => what.continue);

  await scene("a conversation from before goes on with the account that the panel shows, also when it has gone on with another one since", async () => {
    await run(`${oldOne} replies.open_here = async ({ what }) => { its = what.continue.account ?? its; return ++made; }`);
    await shows(itsAccount, ["Claude Code · usual account", "Account: usual account", true, ""]);
    /** Its terminal is there, and the board shows it. Then it ends, and the user comes back to it in the list. */
    const ends = async (account) => {
      await terminalHasKeys();
      const key = account ? `claude@${account}:old` : "claude:old";
      await run(`push({ id: "old", key: "${key}", account: "${account}", terminal: made }); await framed(); on["terminal-ended"]({ payload: made }); push(); await framed();
        $$("#side-close")[0].click(); $$("#past .name")[0].click(); await till(() => $$("#side-here")[0].checkVisibility())`);
    };
    const key = "past:claude:old", sent = [];
    for (const [account, name] of [["work", "work"], ["", "usual account"]]) {
      await run(`const a = $$("#side-account")[0]; a.value = "${account}"; a.dispatchEvent(new Event("change"))`);
      await question(`Continue “an old one” with “${name}”?`);
      await decide(true);
      await ends(account);
      const shown = [`Claude Code · ${name}`, `Account: ${name}`, true, ""];
      await shows(itsAccount, shown, "it has gone on with that one, and has ended");
      await run(`$$("#side-here")[0].click()`);
      sent.push({ key, account, shown: account ? "" : "work" }, { key, account: null, shown: account });
      await shows(continues, sent, `Continue starts it with ${name}`);
      await ends(account);
      await shows(itsAccount, shown, "and it stays with that one");
    }
    const times = (await called("past")).length;
    await run(`push(); push({ id: "another" }); push()`);
    assert.equal((await called("past")).length, times, "nothing is asked again when none of them has gone on");
    await run(`replies.past = () => new Promise(() => {}); for (let i = 0; i < 3; i++) push({ id: "old" })`);
    assert.equal((await called("past")).length, times + 1, "and once when one has, however long the answer takes");
  });

  await scene("a conversation from before never goes on with an account that the page has not shown", async () => {
    // As the app does it. The page has not heard why the account is another one now.
    await run(`${oldOne} replies.open_here = async ({ what: { continue: { account, shown } } }) => { if (account === null && shown !== its) throw "otherAccount"; return ++made; }`);
    const why = "This conversation goes on with another account than the one that stood here, so nothing was done. Now the right one is shown. If you want that, press “Continue this conversation” again.";
    for (const [account, name] of [["work", "work"], ["", "usual account"]]) {
      await run(`its = "${account}"; $$("#side-here")[0].click()`);
      await shows(itsAccount, [`Claude Code · ${name}`, `Account: ${name}`, true, why], "the right one stands there with the reason");
    }
    await run(`$$("#side-here")[0].click()`);
    await terminalHasKeys();
    assert.deepEqual(await continues(), ["", "work", ""].map((shown) => ({ key: "past:claude:old", account: null, shown })));
    assert.equal(await run(`return $$("#side-error")[0].textContent`), "");
  });

  await scene("an answer that comes late changes nothing about the agent that was asked for", async () => {
    await run(`${ruled} push({ id: "A" }); $$("[data-new]")[0].click(); const f = $$("#folder")[0]; f.value = "~/shop"; f.dispatchEvent(new Event("input", { bubbles: true })); await till(() => $$("#account-why")[0].textContent); $$("#first")[0].value = "go on";
      const answer = replies.rule_for; replies.rule_for = (what) => new Promise((done) => { window.tell = () => done(answer(what)); }); $$("#new-start")[0].click(); await till(() => window.tell);
      $$("#tools input")[1].click(); $$("#outside")[0].click(); tell(); await till(() => !$$("#new-start")[0].disabled)`);
    assert.deepEqual([await called("launch"), (await called("open_here")).map(({ what }) => what.new)], [[], [{ tool: "claude", folder: "~/shop", account: "work", phone: false, first: "go on" }]], "Codex, or a window outside, was not chosen when it was started");
  });

  await scene("a new agent gets the account of its folder, and the dialog says so before the click", async () => {
    await run(`${ruled} push({ id: "A" }, { id: "B", cwd: "/w/shop" }); $$("[data-new]")[0].click()`);
    const seen = () => run(`const why = $$("#account-why")[0]; return [$$("#account")[0].value, why.checkVisibility() ? why.textContent : ""]`);
    const type = (folder) => run(`const f = $$("#folder")[0]; f.value = "${folder}"; f.dispatchEvent(new Event("input", { bubbles: true }))`);
    const from = "From the rule for ~/shop";
    for (const [folder, account, why] of [["/w/shop", "", ""], ["~/shop/web", "work", from], ["~/shopping", "", ""], ["~/x/../shop", "work", from]]) {
      const before = await run(`return $$("#folder")[0].getBoundingClientRect().top`);
      await type(folder);
      await shows(seen, [account, why], folder);
      assert.equal(await run(`return $$("#folder")[0].getBoundingClientRect().top`), before, "nothing moves under who types or clicks there");
    }
    // One question for each folder that stood there, and none while nothing changes.
    const asked = (await called("rule_for")).length;
    await run(`push({ id: "A" }); push({ id: "A" }); await framed()`);
    assert.equal((await called("rule_for")).length, asked);
    // While the app has not answered there is no second question. The last folder is asked for, and none between.
    await run(`calls.length = 0; const answer = replies.rule_for; replies.rule_for = (what) => new Promise((done) => { window.tell = () => { replies.rule_for = answer; done(answer(what)); }; })`);
    for (const folder of ["~", "~/s", "~/sh", "~/shop"]) await type(folder);
    assert.deepEqual(await called("rule_for"), [{ tool: "claude", folder: "~" }]);
    await run(`tell()`);
    await shows(seen, ["work", from]);
    assert.deepEqual((await called("rule_for")).map(({ folder }) => folder), ["~", "~/shop"]);
    // Codex has no rule, so nobody is asked.
    await run(`calls.length = 0; $$("#tools input")[1].click()`);
    await shows(seen, ["", ""]);
    assert.deepEqual(await called("rule_for"), []);
    await run(`$$("#tools input")[0].click()`);
    await shows(seen, ["work", from]);
    // What the user picks by hand stays, whatever folder comes then. In the next dialog the rule counts again.
    await run(`const a = $$("#account")[0]; a.value = ""; a.dispatchEvent(new Event("change", { bubbles: true }))`);
    await type("~/shop/web");
    await shows(seen, ["", ""]);
    // It was picked for this tool. With another one, and also with this one again, nobody has picked any.
    await run(`$$("#tools input")[1].click(); $$("#tools input")[0].click()`);
    await shows(seen, ["work", from]);
    await run(`const a = $$("#account")[0]; a.value = ""; a.dispatchEvent(new Event("change", { bubbles: true }))`);
    await shows(seen, ["", ""]);
    await run(`await start()`);
    assert.deepEqual((await called("open_here")).at(-1).what.new, { tool: "claude", folder: "~/shop/web", account: "", phone: false, first: null });
    await run(`$$("[data-new]")[0].click()`);
    await shows(seen, ["work", from]);
    // Enter comes before the app has said what the folder is under: the agent gets what the rule says all the same.
    await run(`await framed(); const f = $$("#folder")[0]; f.value = "~/shop"; await start()`);
    assert.deepEqual((await called("open_here")).at(-1).what.new.account, "work");
    await run(`$$("[data-new]")[0].click(); $$("#folder")[0].value = "/w/shop"; await start()`);
    assert.deepEqual((await called("open_here")).at(-1).what.new.account, "", "and outside of it the chosen one");
    // In Chinese, and with a folder that has no room: it is cut, and in full under the pointer.
    await run(`settings.lang = "zh"; madeRules = [rule("/h/shop/" + "a-long-name/".repeat(9), "work")]; push({ id: "A" }); $$("[data-new]")[0].click()`);
    await type("~/shop");
    await shows(() => run(`const why = $$("#account-why")[0]; return [why.textContent.startsWith("規則：~/shop/a-long-name/"), why.title === why.textContent, why.scrollHeight > why.clientHeight, why.getBoundingClientRect().height <= $$("#account")[0].offsetHeight]`), [true, true, true, true]);
  });

  await scene("a new schedule gets the account of its folder, and one that is saved keeps its own", async () => {
    await run(`${ruled} ${planned} push({ id: "A" }); ${automation}; await till(() => $$("#schedule-add")[0]?.checkVisibility()); $$("#schedule-add")[0].click()`);
    await editorOpen("New schedule");
    const seen = () => run(`const why = $$("#plan-account-why")[0]; return [$$("#plan-account")[0].value, why.checkVisibility() ? why.textContent : ""]`);
    const from = "From the rule for ~/shop";
    await fill({ folder: "~/shop/web" });
    await shows(seen, ["work", from]);
    await fill({ folder: "/w/shop" });
    await shows(seen, ["", ""]);
    // That is nothing which the user has chosen: without a name there is nothing to lose but the folder.
    await run(`const f = $$("#plan-folder")[0]; f.value = "~/shop"; $$("#plan-name")[0].value = "nightly"; $$("#plan-first")[0].value = "go on"`);
    await saves(); // before the page has heard of the folder
    await editorGone();
    assert.deepEqual((await saved()).at(-1).account, "work");
    // It is saved with that one, and keeps it in any folder and whatever the rules say then.
    await run(`madeRules = [rule("/h/shop", "")]; push({ id: "A" }); press("nightly", "Edit")`);
    await editorOpen("Edit schedule");
    await shows(seen, ["work", ""]);
    await fill({ folder: "/w/shop" });
    await shows(seen, ["work", ""]);
    await saves();
    await editorGone();
    assert.deepEqual((await saved()).at(-1).account, "work");
    // Picked by hand, it stays too.
    await run(`madeRules = [rule("/h/shop", "work")]; push({ id: "A" }); $$("#schedule-add")[0].click()`);
    await editorOpen("New schedule");
    await fill({ folder: "~/shop" });
    await shows(seen, ["work", from]);
    await run(`const a = $$("#plan-account")[0]; a.value = ""; a.dispatchEvent(new Event("change", { bubbles: true }))`);
    await fill({ name: "by hand", first: "go on", folder: "~/shop/web" });
    await shows(seen, ["", ""]);
    await saves();
    await editorGone();
    assert.deepEqual((await saved()).at(-1).account, "");
  });

  /** The card of the agent in the panel: its sentence, the one behind that, and its buttons. */
  const fullCard = () => run(`const node = $$("#side-full")[0]; return node.checkVisibility() ? [...node.querySelectorAll("#side-full-text, #side-full-note, button")].filter((n) => n.textContent && n.checkVisibility()).map((n) => n.textContent) : null`);
  const goesOnAlone = "Claude Code can go on by itself after the reset, if it stays open.";

  await scene("an agent whose account is full has a card with equal choices, and nothing happens without a click", async () => {
    await run(`${limits} isFull(0, at(0, 23, 59), "work"); window.board = () => push({ id: "A", terminal: 1 }, { id: "B" }, { id: "W", account: "work", key: "claude@work:W" }); openedByApp(1); board(); $$(".row .name")[0].click()`);
    const usual = "The usual account is at its limit until 23:59.";
    await shows(fullCard, [usual, goesOnAlone, "Wait", "Go on with work"]);
    assert.equal(await run(`const looks = $$("#side-full button").map((n) => { const { backgroundColor, color, borderColor, fontWeight } = getComputedStyle(n); return [backgroundColor, color, borderColor, fontWeight].join(); }); return looks[0] === looks[1] && !$$("#side-full").some((n) => n.contains(document.activeElement))`), true, "none of them is the one to press");
    await run(`window.kept = $$("#side-full button"); for (let i = 0; i < 3; i++) board(); await framed()`);
    assert.deepEqual([await run(`return $$("#side-full button").every((n, i) => n === kept[i])`), await run(`return calls.filter(([c]) => c === "open_here").length`)], [true, 0], "the same buttons, and nothing by itself");
    // The other days of the reset, and one that nobody knows.
    const [day, date] = await run(`return [["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][new Date(at(3, 9) * 1000).getDay()], new Date(at(9, 9) * 1000).toLocaleDateString("en", { month: "short", day: "numeric" })]`);
    for (const [until, words] of [["at(1, 9)", " until tomorrow 09:00"], ["at(3, 9, 5)", ` until ${day} 09:05`], ["at(9, 9)", ` until ${date} 09:00`], ["null", ""]]) {
      await run(`isFull(0, ${until}, "work"); board()`);
      await shows(async () => (await fullCard())[0], `The usual account is at its limit${words}.`);
    }
    // Claude Code waits by itself only for a reset that is less than a day away, and no promise is made for any other.
    for (const [until, note] of [["Date.now() / 1000 + 23.9 * 3600", [goesOnAlone]], ["Date.now() / 1000 + 24.1 * 3600", []], ["null", []], ["Date.now() / 1000 - 60", []]]) {
      await run(`isFull(0, ${until}, "work"); board()`);
      await shows(async () => (await fullCard()).slice(1), [...note, "Wait", "Go on with work"], until);
    }
    assert.equal((await fullCard())[0], "The usual account is at its limit.", "and a time that is over is none");
    await run(`isFull(0, at(0, 23, 59), "work"); settings.lang = "zh"; board()`);
    const zh = ["平時的帳戶已達用量上限，直至 23:59。", "如果 Claude Code 一直開着，重設後可以自行繼續。", "等待", "用 work 繼續"];
    await shows(fullCard, zh);
    // Who does not see the card hears of which agent and which account it speaks. All of its words are under the pointer.
    const says = () => run(`return [$$("#side-full-wait")[0].getAttribute("aria-label"), $$("#side-full-text")[0].closest("[title]")?.title]`);
    assert.deepEqual(await says(), ["等待：A，平時的帳戶", zh.slice(0, 2).join(" ")]);
    await run(`settings.lang = "en"; board()`);
    assert.deepEqual(await says(), ["Wait: A, usual account", `${usual} ${goesOnAlone}`]);

    // One of another account that has room has none.
    await run(`$$(".row .name")[2].click()`);
    await shows(() => run(`return $$("#side-name")[0].textContent`), "W");
    assert.equal(await fullCard(), null);
    await run(`$$(".row .name")[0].click()`);
    await shows(fullCard, [usual, goesOnAlone, "Wait", "Go on with work"]);

    // Go on: the question that there is for this, and only a yes does it.
    await run(calm);
    await click("#side-full-go");
    const [text] = await question("Continue “A” with “work”?");
    assert.match(text, /gets the whole conversation/);
    await decide(false);
    assert.deepEqual([await called("open_here"), (await fullCard()).length], [[], 4]);
    await run(calm);
    await click("#side-full-go");
    await question("Continue “A” with “work”?");
    await decide(true);
    await shows(async () => (await called("open_here")).map(({ what }) => what), [{ continue: { key: "claude:A", account: "work", shown: "" } }]);
    await run(`push({ id: "A", key: "claude@work:A", account: "work", terminal: 1 }, { id: "B" })`);
    await shows(fullCard, null, "it goes on with one that has room");
  });

  await scene("before an account is full, the panel offers the one with the most room, and asks once for each limit", async () => {
    await run(`${limits} window.isNear = (i, percent, until, next) => Object.assign(madeAccounts[i], { near: { percent, until }, next, limits: [{ ...limit(300, percent), resetsAt: until }] });
      madeAccounts[1].label = "Shop"; isNear(0, 91.6, at(0, 23, 59), "work"); window.board = () => push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 }, { id: "C", tool: "codex", key: "codex:C", terminal: 3 }); [1, 2].forEach((i) => openedByApp(i)); openedByApp(3, "codex"); board(); $$(".row .name")[0].click()`);
    const offer = ["The usual account is at 92% of its limit, which resets 23:59.", "Not now", "Go on with Shop"];
    await shows(fullCard, offer);
    assert.deepEqual(await run(`const box = $$("#say-text")[0], a = box.getBoundingClientRect(), b = $$("#side-full")[0].getBoundingClientRect(); return [box.disabled, a.bottom <= b.top || b.bottom <= a.top]`), [false, true], "the user can go on typing");
    // One click, and the question that there is for it.
    await run(calm);
    await click("#side-full-go");
    await question("Continue “A” with “Shop”?");
    await decide(false);
    await run(calm);
    await click("#side-full-wait");
    await shows(fullCard, null);
    await run(`$$(".row .name")[1].click(); await till(() => $$("#side-name")[0].textContent === "B"); isNear(0, 95, at(0, 23, 59) + 20, "work"); board(); await framed()`);
    assert.equal(await fullCard(), null, "it is the same limit: nobody is asked again for each agent");
    // Full is something else, and that is said also to who has read the other.
    await run(`madeAccounts[0].near = null; isFull(0, at(0, 23, 59), "work"); board()`);
    await shows(async () => (await fullCard())?.[0], "The usual account is at its limit until 23:59.");
    await run(`isFree(0); board(); isNear(0, 90, at(1, 9), "work"); board()`);
    await shows(async () => (await fullCard())?.[0], "The usual account is at 90% of its limit, which resets tomorrow 09:00.", "a new limit");
    // Nothing to offer: no other account has room.
    await run(`madeAccounts[0].next = null; board()`);
    await shows(fullCard, null);
    // Codex: a new agent with the other one, and never the same conversation.
    await run(`madeAccounts.push({ ...madeAccounts[2], id: "codex@lab", name: "lab", chosen: false }); isNear(2, 96, null, "lab"); board(); $$(".row .name")[2].click(); await till(() => $$("#side-name")[0].textContent === "C")`);
    await shows(fullCard, ["The usual account is at 96% of its limit.", "Not now", "Start a new agent with lab"]);
    await run(`settings.lang = "zh"; board()`);
    await shows(fullCard, ["平時的帳戶已用了限額的 96%。", "暫時不用", "用 lab 開新 Agent"]);
  });

  // The same button, also where no other account has room. Then there is nothing to wait for but only something to read.
  for (const [word, next] of [["Wait", `"work"`], ["Dismiss", "null"]]) await scene(`${word} takes the card away from this agent until its account is free or is full anew`, async () => {
    await run(`${limits} isFull(0, at(0, 23, 50), ${next}); window.board = () => push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 }); openedByApp(1); openedByApp(2); board(); $$(".row .name")[0].click()`);
    const there = async () => (await fullCard())?.includes(word) ?? false;
    const waits = async () => { await run(calm); await click("#side-full-wait"); await shows(fullCard, null); await terminalHasKeys(); };
    const shown = (i, name) => run(`$$(".row .name")[${i}].click(); await till(() => $$("#side-name")[0].textContent === "${name}"); await framed()`);
    await shows(there, true);
    await waits();
    await shown(1, "B");
    assert.equal(await there(), true, "the other one has been asked nothing yet");
    await shown(0, "A");
    await run(`board(); isFull(0, at(0, 23, 50) + 20, ${next}); board(); await framed()`);
    assert.equal(await fullCard(), null, "it is the same limit, and its time is not always told to the second");
    await run(`isFull(0, at(2, 9), ${next}); board()`);
    await shows(there, true, "another limit is full now, and that is longer than the user has said they would wait");
    await waits();
    // Free and full again while nobody looks at the window.
    await run(`look = { visible: false, front: false }; beat(); isFree(0); board(); isFull(0, at(2, 9), ${next}); board(); look = {}; beat(); board()`);
    await shows(there, true);
    // With a key: the message box is the next thing to do, and not the terminal, where the next Enter would be typed.
    await run(`$$("#side-full-wait")[0].focus()`);
    await send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13 });
    await shows(async () => [await fullCard(), await run(`return document.activeElement.id`)], [null, "say-text"]);
    await run(`isFull(1, at(0, 23, 50), ${next === "null" ? next : `""`}); push({ id: "A", terminal: 1, account: "work" }, { id: "B", terminal: 2 })`);
    await shows(there, true, "it has another account now, and nobody has said that they wait for that one");
    assert.deepEqual(await called("open_here"), []);
  });

  await scene("a card that was sent away with Dismiss comes back when another account gets room, and one with Wait does not", async () => {
    await run(`${limits} window.next = (name) => { isFull(0, at(0, 23, 59), name); push({ id: "A", terminal: 1 }); }; openedByApp(1); next(null); $$(".row .name")[0].click()`);
    const usual = "The usual account is at its limit until 23:59.";
    const sendAway = async () => { await run(calm); await click("#side-full-wait"); await shows(fullCard, null); };
    await shows(fullCard, [usual, "Dismiss"]);
    await sendAway();
    await run(`next(null); await framed()`);
    assert.equal(await fullCard(), null, "nothing is new");
    await run(`next("work")`);
    await shows(fullCard, [usual, goesOnAlone, "Wait", "Go on with work"], "now there is a choice, and the user did not have it");
    await sendAway();
    for (const name of ["null", `"work"`, `""`]) {
      await run(`next(${name}); await framed()`);
      assert.equal(await fullCard(), null, `they have had it, and wait: ${name}`);
    }
  });

  await scene("a warning about a message that was not sent is whole, and the card of a full account waits until it is gone", async () => {
    await run(`${limits} openedByApp(1); isFull(0, at(0, 23, 59), "work"); window.board = () => push({ id: "A", terminal: 1 }); board(); $$(".row .name")[0].click(); replies.say = () => Promise.reject(window.why); window.TEXT = (await import("/i18n.js")).TEXT;
      window.places = () => ["#side-tabs", "#side-stop", "#terms", "#say-send"].map((what) => { const { top, bottom } = $$(what)[0].getBoundingClientRect(); return [top, bottom]; });
      window.fill = (text) => { const box = $$("#say-text")[0]; box.focus(); box.value = text; box.dispatchEvent(new Event("input", { bubbles: true })); }`);
    /** Whether the card is there, and the note under the box: what one can read of it if that is all, or that it is cut. It
     *  has to have room for wider letters too: another computer has them. */
    const seen = () => run(`const [card, note] = [$$("#side-full")[0].checkVisibility(), $$("#say-note")[0]]; if (card) return [true];
      note.style.letterSpacing = "0.4px"; const cut = note.scrollHeight > note.clientHeight; note.style.letterSpacing = "";
      return [false, cut || getComputedStyle(note).opacity !== "1" ? "cut" : note.textContent]`);
    for (const width of [560, 861, 1280]) for (const lang of ["en", "zh"]) {
      await resize(width);
      await run(`settings.lang = "${lang}"; board()`);
      await shows(seen, [true]);
      for (const code of ["unsent", "taken", "noLine", "oneLine", "tooLong", "gone", "tooLarge", "unkept", "noFile"]) {
        const [words, before] = await run(`window.why = "${code}"; fill("x"); const before = places(); $$("#say-send")[0].click(); return [TEXT.${lang}.error.${code}, before]`);
        await shows(seen, [false, words], `${width}, ${lang}, ${code}`);
        // It stays there as long as nobody has read it, and a click where the card was goes nowhere.
        await run(`board(); await framed()`);
        assert.deepEqual([await seen(), await run(`return places()`)], [[false, words], before], `${width}, ${lang}, ${code}`);
        await run(`fill("")`);
        await shows(seen, [true], "it was read, and the card is there at once with all its buttons");
      }
      for (const code of ["taken", "notIdle", "noLine"]) {
        await run(`on["first-unsent"]({ payload: { key: "claude:A", id: 1, why: "${code}", text: "go on" } })`);
        await shows(seen, [false, await run(`return TEXT.${lang}.say.first(TEXT.${lang}.error.${code})`)], `${width}, ${lang}, the first one: ${code}`);
        await run(`fill("")`);
        await shows(seen, [true]);
      }
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  /** An agent whose account is full, in its terminal, which has the keys, and what a user does there without a mouse. */
  const besideCard = async () => {
    await run(`${limits} window.board = (more) => push({ id: "A", terminal: 1, ...more }); window.anew = () => { isFree(0); board(); isFull(0, at(0, 23, 59), "work"); board(); }; openedByApp(1); anew(); $$(".row .name")[0].click()`);
    await terminalHasKeys();
    /** A finger that is a little slow: the key repeats before it goes up. */
    const strikes = async (key, windowsVirtualKeyCode, text) => { for (const what of [{ type: "keyDown", text }, { type: "keyDown", text, autoRepeat: true }, { type: "keyUp" }]) await send("Input.dispatchKeyEvent", { key, code: key.trim() || "Space", windowsVirtualKeyCode, ...what }); };
    const tabs = async (modifiers) => { for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, modifiers }); };
    return {
      /** The card goes by itself, in the moment in which the user presses a key for one of its buttons. */
      leaves: (button, then = "isFree(0); board()") => run(`anew(); $$("#side-full-${button}")[0].focus(); ${then}`),
      enter: () => strikes("Enter", 13, "\r"),
      space: () => strikes(" ", 32, " "),
      tab: () => tabs(0),
      backTab: () => tabs(8),
      fill: (text) => run(`const box = $$("#say-text")[0]; box.focus(); box.value = "${text}"; box.dispatchEvent(new Event("input", { bubbles: true }))`),
      sentTexts: async () => (await called("say")).map(({ text }) => text),
    };
  };

  await scene("a key that was meant for the card of a full account does nothing to what has the keys after it", async () => {
    const { leaves, enter, space, fill, sentTexts } = await besideCard();
    /** What is there now: what has the keys, the draft, what was sent, the buttons of the card, and whether the panel is open. */
    const now = async () => [await run(`await framed(); return [document.activeElement.id, $$("#say-text")[0].value]`), await sentTexts(), (await fullCard())?.slice(-2) ?? null, await run(`return $$("#side")[0].checkVisibility()`)].flat(1);
    const kept = ["say-text", "abc", null, true];
    // Also when the key comes late: who has not looked does not know that the card is gone.
    for (const late of ["", calm]) {
      await fill("abc");
      await leaves("wait");
      assert.deepEqual(await now(), kept);
      await run(late);
      await enter();
      assert.deepEqual(await now(), kept, "the draft is not sent");
    }
    // Whoever has seen where the keys are presses it once more. And who types there has seen it.
    await run(calm);
    await enter();
    assert.deepEqual(await now(), ["say-text", "", "abc", null, true]);
    await fill("de");
    await leaves("go");
    await press("f");
    await enter();
    assert.deepEqual(await sentTexts(), ["abc", "def"]);
    // The other places that the keys can come to.
    const dismisses = `madeAccounts[0].next = null; board()`, asking = `board(asks("t", "Bash", "npm test")); isFree(0); board(asks("t", "Bash", "npm test"))`;
    for (const strike of [enter, space]) {
      await leaves("go", dismisses);
      const last = ["The usual account is at its limit until 23:59.", "Dismiss"];
      await shows(async () => [await run(`return document.activeElement.id`), (await fullCard()).slice(-2)], ["side-full-wait", last]);
      await strike();
      assert.deepEqual((await fullCard()).slice(-2), last, "what the user has not read is still there");
      await run(calm);
      await strike();
      await shows(fullCard, null);
      await leaves("wait", asking);
      const open = () => run(`await framed(); return [$$("#side")[0].checkVisibility(), document.activeElement.id]`);
      assert.deepEqual(await open(), [true, "side-close"]);
      await strike();
      assert.deepEqual(await open(), [true, "side-close"], "the panel stays open");
      await run(calm);
      await strike();
      assert.equal((await open())[0], false);
      await run(`board(); $$(".row .name")[0].click()`);
      await terminalHasKeys();
    }
    // The user has sent the card away with a key. The second half of a double press sends nothing either.
    await fill("abc");
    await run(`anew(); calls.length = 0; $$("#side-full-wait")[0].focus()`);
    await enter();
    await enter();
    assert.deepEqual(await now(), kept);
    await run(calm);
    await enter();
    assert.deepEqual(await sentTexts(), ["abc"]);
  });

  await scene("the space bar that was meant for the card of a full account is a letter in the message box, and sends nothing", async () => {
    const { leaves, space, fill, sentTexts } = await besideCard();
    await fill("abc");
    await leaves("wait");
    await space();
    assert.deepEqual([await run(`return $$("#say-text")[0].value`), await sentTexts()], ["abc  ", []], "no letter is lost there");
  });

  await scene("after the card of a full account has gone, Tab and then a key for its other button send nothing", async () => {
    const { leaves, enter, space, tab, fill, sentTexts } = await besideCard();
    for (const late of ["", calm]) for (const strike of [enter, space]) {
      await run(`calls.length = 0`);
      await fill("abc");
      await leaves("wait");
      await run(late);
      await tab();
      assert.equal(await run(`await framed(); return document.activeElement.id`), "say-send");
      await run(late);
      await strike();
      assert.deepEqual([await sentTexts(), await run(`return $$("#say-text")[0].value`)], [[], "abc"], `${strike === space ? "the space bar" : "Enter"}${late && ", late"}`);
      await run(calm);
      await strike();
      assert.deepEqual(await sentTexts(), ["abc"], "whoever has seen where the keys are presses it once more");
    }
  });

  await scene("after the card of a full account has gone, Shift+Tab and then a key for its other button type nothing into the terminal", async () => {
    const { leaves, enter, space, tab, backTab } = await besideCard();
    const typed = async () => (await called("terminal_type")).map(({ text }) => text);
    for (const late of ["", calm]) for (const [name, strike, text] of [["Enter", enter, "\r"], ["the space bar", space, " "], ["Tab", tab, "\t"], ["Shift+Tab", backTab, "\u001b[Z"]]) {
      await run(`calls.length = 0`);
      await leaves("go");
      await run(late);
      await backTab();
      await terminalHasKeys();
      await run(late);
      await strike();
      assert.deepEqual(await typed(), [], `${name}${late && ", late"}`);
      await run(calm);
      await strike();
      assert.deepEqual([...new Set(await typed())], [text], "the next one is for the terminal");
    }
    // And so is all after a key that nobody would press for the card.
    await run(`calls.length = 0`);
    await leaves("go");
    await backTab();
    await terminalHasKeys();
    await press("x");
    await enter();
    assert.deepEqual([...new Set(await typed())], ["x", "\r"]);
  });

  /** The page's own clock stands still, and goes on when the scene says `clock += …`. So two presses are quick, or not, however
   *  slow this computer is. */
  const still = `window.clock = performance.now(); performance.now = () => clock`;
  const pressOnce = async () => { for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, ...(type === "keyDown" && { text: "\r" }) }); };
  /** How often Enter has been typed into a terminal. */
  const enters = async () => (await called("terminal_type")).filter(({ text }) => text === "\r").length;

  await scene("the second of two quick presses of Enter is not typed into the terminal that has come with the first, and a later one is", async () => {
    // Its tool can begin with a question, and would take that for the answer.
    await run(`${still}; push({ id: "A", job: "a", kind: "background" }); $$(".row .name")[0].click(); await till(() => $$("#side-here")[0].checkVisibility())`);
    const dialog = `$$(".bar [data-new]")[0].click(); $$("#folder")[0].value = "/w/shop"; await framed()`;
    for (const [what, begin] of [["Open here", `$$("#side-here")[0].focus()`], ["Open Claude Code", `${dialog}; $$("#new-start")[0].focus()`]]) {
      const before = await run(`calls.length = 0; ${begin}; return $$(".term").length`);
      await pressOnce();
      await run(`await till(() => $$(".term").length === ${before + 1})`);
      await terminalHasKeys();
      await pressOnce();
      assert.equal(await enters(), 0, `${what}: it was meant for the button`);
      await run(`clock += 700`);
      await pressOnce();
      assert.equal(await enters(), 1, `${what}: this one was pressed there`);
    }
    // Whoever has clicked knows where they are: at the button, or in the terminal after it.
    for (const [what, begin, then] of [["a click on the button", () => click("#new-start"), async () => {}], ["a click in the terminal", async () => { await run(`$$("#new-start")[0].focus()`); await pressOnce(); }, () => click("#terms")]]) {
      const before = await run(`calls.length = 0; ${dialog}; return $$(".term").length`);
      await begin();
      await run(`await till(() => $$(".term").length === ${before + 1})`);
      await terminalHasKeys();
      await then();
      await pressOnce();
      assert.equal(await enters(), 1, what);
    }
  });

  await scene("after going on with another account by keyboard the new terminal gets every Enter that is pressed there, also the first", async () => {
    await run(still);
    await besideCard();
    await run(`replies.open_here = async () => 7; $$("#side-full-go")[0].focus()`);
    await pressOnce();
    await question("Continue “A” with “work”?");
    await run(`$$("#confirm-yes")[0].focus()`);
    await closes(pressOnce);
    await run(`await till(() => $$(".term").length === 2)`);
    await terminalHasKeys();
    await run(`push({ id: "A", key: "claude@work:A", account: "work", terminal: 7 }); clock += 700; calls.length = 0`);
    for (const times of [1, 2, 3]) {
      await pressOnce();
      assert.equal(await enters(), times);
    }
  });

  await scene("a click on the card of a full account takes the keys from nothing, and the card leaves them where the user goes on", async () => {
    await run(`${limits} window.board = (more) => push({ id: "A", terminal: 1, ...more }); window.anew = (next, more) => { isFree(0); board(more); isFull(0, at(0, 23, 59), next); board(more); }; openedByApp(1); anew("work"); $$(".row .name")[0].click()`);
    await terminalHasKeys();
    const has = () => run(`await framed(); return document.activeElement.id`);
    // In the middle of a message.
    await run(`$$("#say-text")[0].focus()`);
    await press("abc");
    await click("#side-full-text");
    assert.equal(await has(), "say-text");
    await run(calm);
    await click("#side-full-wait");
    await shows(fullCard, null);
    assert.equal(await has(), "say-text");
    await press("def");
    assert.deepEqual([await run(`return $$("#say-text")[0].value`), await called("terminal_type")], ["abcdef", []]);
    // It goes by itself while one of its buttons has the keys, or only that button goes.
    const card = (focus, then) => run(`anew("work"); $$("#side-full-${focus}")[0].focus(); ${then}`);
    for (const [focus, then, where, why] of [
      ["wait", "isFree(0); board()", "say-text", "the account has room again"],
      ["go", "isFree(0); board()", "say-text", "and the same from the other button"],
      ["go", "madeAccounts[0].next = null; board()", "side-full-wait", "no other account has room any more"],
      ["wait", `board(asks("t", "Bash", "npm test")); isFree(0); board(asks("t", "Bash", "npm test"))`, "side-close", "nobody can type to it now"],
    ]) {
      await card(focus, then);
      assert.equal(await has(), where, why);
    }
  });

  const long = "a-long-name-of-24-letters";

  await scene("what comes and goes above the terminal takes no row from it, also beside an account with a long name", async () => {
    await run(`${accounts} madeAccounts.push({ ...madeAccounts[1], id: "claude@${long}", name: "${long}" }); openedByApp(1); window.board = (more) => push({ id: "A", terminal: 1, ...more }); board(); $$(".row .name")[0].click()`);
    await terminalHasKeys();
    for (const width of [560, 861, 900, 1280]) for (const lang of ["en", "zh"]) {
      await resize(width, 420);
      const [there, tops, over, menu, whole] = await run(`settings.lang = "${lang}"; const [line, menu] = [".side-actions", "#side-account"].map((what) => $$(what)[0]), wide = () => menu.getBoundingClientRect().width;
        const seen = [{ status: "busy" }, { status: "idle" }, { status: "idle", meter: { used: 84000, window: 200000 } }].map((more) => {
          board(more);
          const all = [...line.children].filter((n) => n.checkVisibility());
          return [all.map((n) => n.id), $$("#terms")[0].getBoundingClientRect().top, Math.max(...all.map((n) => n.getBoundingClientRect().right)) - line.getBoundingClientRect().right];
        });
        const now = wide(); menu.style.flex = "none"; const whole = wide(); menu.style.flex = "";
        return [...[0, 1, 2].map((i) => seen.map((one) => one[i])), now, whole]`);
      const what = `${width}, ${lang}`;
      assert.deepEqual(there, [["side-account", "side-stop"], ["side-account", "side-phone", "side-stop"], ["side-meter", "side-account", "side-phone", "side-stop"]], what);
      assert.deepEqual(tops, tops.map(() => tops[0]), `${what}: the terminal begins where it did`);
      assert.ok(Math.max(...over) <= 0, `${what}: all have room, ${over}`);
      assert.ok(menu >= 100, `${what}: the menu still says something, ${menu}`);
      if (width === 1280) assert.equal(menu, whole, `${what}: where there is room it says all`);
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  /** In the page. `rows()` and `box()`: where the rows of the terminal are, and the place that they have. `settled(helped)`:
   *  until there are as many as have room. With room for fewer than five it keeps five, and the last is cut: how high the place
   *  is depends on the fonts of the computer, as what stands above it can need a second line. */
  const itsRows = `const rows = () => [...$$(".term .xterm-rows")[0].children].map((n) => n.getBoundingClientRect()), box = () => $$("#terms")[0].getBoundingClientRect();
    const settled = (helped) => till(() => {
      const last = rows().at(-1).bottom;
      return $$("#side-subs")[0].checkVisibility() === helped && last + rows()[0].height + 8 > box().bottom && (rows().length === 5 || last <= box().bottom);
    }, () => {
      const high = (what) => $$(what)[0].getBoundingClientRect().height;
      return JSON.stringify({ window: innerWidth + "x" + innerHeight, lang: settings.lang, helped, line: $$("#side-subs")[0].checkVisibility(), rows: rows().length, row: rows()[0].height, first: rows()[0].top, last: rows().at(-1).bottom, top: box().top, bottom: box().bottom, head: high(".side-head"), buttons: high(".side-actions") });
    });`;

  await scene("in every window the card of a full account leaves the terminal all its rows, and is in sight itself", async () => {
    await run(`${limits} madeAccounts.push({ ...madeAccounts[1], id: "claude@${long}", name: "${long}" }); openedByApp(1);
      window.board = (helped, account = "", more) => push({ id: "A", key: "claude:A", account, terminal: 1, ...more, ...(helped && { subagentTotal: 1, subagentRunning: 1, subagents: [{ id: "s", type: "Explore", description: "Find it", state: "running", lastAt: Date.now() }] }) });
      board(); $$(".row .name")[0].click()`);
    for (const [width, height] of [[560, 420], [861, 420], [900, 420], [1280, 420], [560, 480], [1280, 820]]) {
      await resize(width, height);
      for (const lang of ["en", "zh"]) for (const helped of [false, true]) {
        const [after, cards] = await run(`${sees} ${itsRows}
          /** Where all stands that the user can aim at, and what can be seen of every row: the box and the card can cut it. */
          const places = () => {
            const card = $$("#side-full")[0], end = Math.min(box().bottom, card.checkVisibility() ? card.getBoundingClientRect().top : Infinity);
            return [...["#side-tabs", "#side-stop", "#terms", "#say-text", "#say-send"].map((what) => [what, $$(what)[0].getBoundingClientRect()]).map(([what, { top, bottom }]) => what + " " + top + "-" + bottom),
              ...rows().map(({ top, bottom }, i) => "row " + (i + 1) + " " + top + "-" + Math.min(bottom, end))];
          };
          settings.lang = "${lang}"; [0, 1, 3].forEach(isFree); board(${helped}); await settled(${helped});
          const [before, cards] = [places(), []];
          /** What is not as it was before the card. */
          const moved = () => { const now = places(); return [...Array(Math.max(before.length, now.length)).keys()].filter((i) => before[i] !== now[i]).map((i) => before[i] + " -> " + now[i]); };
          for (const [i, until, next] of [[0, at(0, 23, 59), null], [0, at(0, 23, 59), "work"], [0, at(1, 9), "${long}"], [3, at(3, 9), "${long}"], [3, null, ""], [3, at(9, 9), null]]) {
            [0, 1, 3].forEach(isFree); isFull(i, until, next); board(${helped}, madeAccounts[i].name);
            const [card, words] = ["#side-full", "#side-full-text"].map((what) => $$(what)[0]), buttons = [...card.querySelectorAll("button")].filter((n) => n.checkVisibility());
            const { left, right } = words.parentElement.getBoundingClientRect(), now = [card.checkVisibility(), moved(), buttons.length, buttons.every(sees), right - left > 140, card.scrollWidth <= card.clientWidth];
            // While the agent asks something the card says that too, and it is never cut: its own sentence gives way.
            board(${helped}, madeAccounts[i].name, asks("t", "Bash", "npm test"));
            const said = $$("#side-full-said")[0], [top, bottom] = [said.getBoundingClientRect(), card.getBoundingClientRect()].reduce((a, b) => [a.top - b.top, b.bottom - a.bottom]);
            cards.push([...now, said.checkVisibility() && said.scrollHeight <= said.clientHeight && top >= 0 && bottom >= 0]);
          }
          board(${helped}); await framed(); await framed();
          return [moved(), cards]`);
        const what = `${width}x${height}, ${lang}${helped ? ", with the line of the subagents" : ""}`;
        assert.deepEqual(cards, [1, 2, 2, 2, 2, 1].map((n) => [true, [], n, true, true, true, true]), what);
        assert.deepEqual(after, [], what);
      }
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a question that fills the terminal is answered from the board, also with the card of a full account there", async () => {
    await run(`${limits} openedByApp(1); window.board = (helped, more) => push({ id: "A", terminal: 1, ...(helped && { subagentTotal: 1, subagentRunning: 1, subagents: [{ id: "s", type: "Explore", description: "Find it", state: "running", lastAt: Date.now() }] }), ...more }); board(); $$(".row .name")[0].click()`);
    let number = 0;
    for (const width of [861, 900, 1280]) for (const helped of [false, true]) for (const next of [`"work"`, "null"]) {
      await resize(width, 420);
      const asking = `asks("t${++number}", "Bash", "npm run migrate -- --everything ${number}")`;
      await run(`${itsRows} isFree(0); board(${helped}); await settled(${helped});
        const { ask } = ${asking};
        show(0, "\\x1b[2J\\x1b[3J\\x1b[H" + [ask.text, ...Array(rows().length - 4).fill("  one more line"), "Do you want to proceed?", "❯ 1. Yes", "  2. No"].join("\\n"));
        isFull(0, at(0, 23, 59), ${next}); board(${helped}, ${asking}); await framed(); ${calm}`);
      const what = `${width}, ${next}${helped ? ", with the line of the subagents" : ""}`;
      await run(`$$(".ask .go")[0].click()`);
      await shows(async () => [(await called("answer")).at(-1)?.ask, await run(`return $$("#side-error")[0].textContent`)], [`t${number}`, ""], what);
    }
    // The card lies on the note under the message box. What the user has to know of that it says itself, and a hint it does not.
    const said = () => run(`await framed(); const node = $$("#side-full-said")[0]; return node.checkVisibility() ? node.textContent : null`);
    assert.equal(await said(), "It is asking a question. Answer it first.");
    await run(`board()`);
    assert.equal(await said(), null);
    // One in an outside window can be typed to as well. The card lies on what the note says of that, and the question before
    // it is moved says it again.
    const box = () => run(`const box = $$("#say-text")[0]; return [$$("#side-full")[0].checkVisibility(), box.disabled, box.placeholder, box.getAttribute("aria-label")]`);
    const name = "Message to O";
    await run(`push({ id: "O", key: "claude:O" }); $$(".row .name")[0].click()`);
    await shows(box, [true, false, name, name]);
    assert.equal(await said(), null, "the time of the reset keeps its place in the card");
    await run(`push({ id: "O", key: "claude:O", ...asks("t9", "Bash", "ls") })`);
    await shows(said, "It is asking a question. Answer it first.");
    await run(`isFree(0); push({ id: "O", key: "claude:O" })`);
    await shows(box, [false, false, name, name]);
    assert.match(await run(`return $$("#say-note")[0].textContent`), /^It runs in another terminal/, "without the card it stands under the box, as ever");
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("an agent of Codex cannot go on with another account, so its card opens the dialog for a new one", async () => {
    await run(`${limits} madeAccounts.push({ ...madeAccounts[1], id: "codex@home", tool: "codex", name: "home" }); isFull(2, at(0, 23, 59), "home"); madeRules = [rule("/w/shop", "", "codex")]; replies.rule_for = async () => madeRules[0];
      window.board = (more) => push({ id: "C", tool: "codex", key: "codex:C", ...more }); board(); $$(".row .name")[0].click()`);
    await shows(fullCard, ["The usual account is at its limit until 23:59.", "Wait", "Start a new agent with home"]);
    await run(calm);
    await click("#side-full-go");
    const dialog = () => run(`return [$$("#new")[0].open, $$("#tools input").find((n) => n.checked).value, $$("#folder")[0].value, $$("#account")[0].value, $$("#account-why")[0].textContent]`);
    await shows(dialog, [true, "codex", "/w/shop", "home", ""], "with the account that the card has said, and not that of the folder");
    assert.deepEqual(await called("open_here"), [], "the user starts it");
    await run(`await start()`);
    assert.deepEqual((await called("open_here")).map(({ what }) => what.new.account), ["home"]);
    // A session of Claude Code in the background cannot go on with another account either.
    await run(`isFull(0, at(0, 23, 59), "work"); push({ id: "J", job: "j", kind: "background" }); await till(() => $$(".row .name")[0].textContent === "J"); $$(".row .name")[0].click()`);
    await shows(fullCard, ["The usual account is at its limit until 23:59.", "Wait", "Start a new agent with work"], "in the background it does not go on by itself");
    // Nobody else has room, or there is no other: that is all there is to say. The user can still send it away.
    await run(`isFull(2, at(0, 23, 59), null); board(); await till(() => $$(".row .name")[0].textContent === "C"); $$(".row .name")[0].click()`);
    await shows(fullCard, ["The usual account is at its limit until 23:59.", "Dismiss"]);
    await run(`isFull(0, at(0, 23, 59), null); push({ id: "A" }); await till(() => $$(".row .name")[0].textContent === "A"); $$(".row .name")[0].click()`);
    await shows(fullCard, ["The usual account is at its limit until 23:59.", "Dismiss"]);
    await run(`settings.lang = "zh"; push({ id: "A" })`);
    await shows(async () => [await fullCard(), await run(`return $$("#side-full-wait")[0].getAttribute("aria-label")`)], [["平時的帳戶已達用量上限，直至 23:59。", "知道了"], "知道了：A，平時的帳戶"]);
  });

  await scene("a click that was meant for something else never reaches the card of a full account", async () => {
    await run(`${limits} madeAccounts.push({ ...madeAccounts[1], id: "claude@home", name: "home" }); window.board = () => push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 }); openedByApp(1); openedByApp(2); board(); $$(".row .name")[0].click(); await till(() => $$("#side-name")[0].textContent === "A"); ${calm}`);
    const did = () => run(`await framed(); return [$$("dialog[open]").length, $$("#side-full")[0].checkVisibility()]`);
    /** A click there as soon as the card says this. What changes it comes first, in the same step: on a slow computer a click
     *  that is sent after it comes when the card can have been read. */
    const hit = (what, detail, change = "", says = "") => run(`${change}; await till(() => $$("#side-full")[0].checkVisibility() && ${says || true}); $$("${what}")[0].dispatchEvent(new MouseEvent("click", { bubbles: true, detail: ${detail} }))`);
    /** All that was there before stays where it is, and as high. */
    const places = () => run(`return ["#side-tabs", "#side-stop", "#terms", "#say-text", "#say-send"].map((what) => { const { top, bottom } = $$(what)[0].getBoundingClientRect(); return [top, bottom]; })`);
    const before = await places();
    await hit("#side-full-go", 1, `isFull(0, at(0, 23, 59), "work"); board()`);
    assert.deepEqual(await did(), [0, true], "it has come up under the pointer");
    assert.deepEqual(await places(), before, "and has moved nothing that the user aims at");
    await run(calm);
    await hit("#side-full-go", 1, `madeAccounts[0].next = "home"; board()`, `$$("#side-full-go")[0].textContent.includes("home")`);
    assert.deepEqual(await did(), [0, true], "a moment ago it said another account");
    await run(calm);
    await hit("#side-full-wait", 1, `$$(".row .name")[1].click()`, `$$("#side-name")[0].textContent === "B"`);
    assert.deepEqual(await did(), [0, true], "a moment ago it was that of another agent");
    await run(calm);
    await hit("#side-full-go", 2);
    assert.deepEqual(await did(), [0, true], "the second half of a double click");
    await hit("#side-full-go", 0);
    await question("Continue “B” with “home”?");
    await decide(false);
  });

  await scene("a window that nobody sees stands still, and is up to date once it is seen again", async () => {
    await run(`window.changes = 0; new MutationObserver((list) => { changes += list.length; }).observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
      window.reads = 0; replies.talk = async () => { reads++; return null; };
      /** The window is hidden, and what the page still had to do from before is done: two frames go by without a change. */
      window.hide = async () => { look = { visible: false, front: false }; beat(); for (let i = 0; i < 50 && (!i || changes); i++) { changes = 0; await framed(); } reads = 0; };
      push({ id: "A", status: "busy", since: Date.now() - 5000 }); $$(".row .name")[0].click(); await till(() => reads)`);
    const text = () => run(`return $$(".row .name, .row .state").map((n) => n.textContent)`);
    await run(`await hide()`);
    const before = await text();
    assert.equal(before[0], "A");
    await run(`push({ id: "A", name: "renamed", status: "busy", since: Date.now() - 5000 }); await wait(2500)`);
    assert.deepEqual(await text(), before, "neither the new name nor another second");
    assert.deepEqual(await run(`return [changes, reads]`), [0, 0], "nothing at all was drawn, and the conversation was not asked for");
    const [name, state] = await run(`look = { visible: true, front: false }; beat(); return $$(".row .name, .row .state").map((n) => n.textContent)`);
    assert.equal(name, "renamed", "the newest state, at once");
    await until(async () => assert.ok(await run(`return reads`) > 0, "the conversation is asked for again"));
    await until(async () => assert.notEqual((await text())[1], state, "the seconds count again"));
    await run(`on["settings-asked"]({ payload: "about" }); await till(() => $$("#settings-body")[0].checkVisibility()); await hide(); push(); await wait(2200)`);
    assert.equal(await run(`return changes`), 0, "Settings stands still as well");
  });

  const attachings = () => run(`return calls.filter(([c]) => /^terminal_(at|de)tach$/.test(c)).map(([c, { id }]) => c.slice(9) + " " + id).sort()`);
  /** These terminals, and no others, were attached and detached since the last time. */
  const moved = async (expected, why) => {
    if (!expected.length) await run(`await wait(200)`);
    await until(async () => assert.deepEqual(await attachings(), expected, why));
    await run(`calls.length = 0`);
  };
  const onScreen = (text, why) => until(async () => assert.equal(await run(`return screenText()`), text, why));
  const choose = (i) => run(`$$(".row .name")[${i}].click()`);

  await scene("only the terminal on the screen is attached, and it shows everything once", async () => {
    await until(async () => assert.equal((await called("terminals")).length, 1, "the page asks what there is"));
    await run(`openedByApp(1); openedByApp(2); show(0, "a1-"); show(1, "b1-"); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 })`);
    await moved([], "made, and not attached");
    assert.equal(await run(`return $$(".term").length`), 2);
    await choose(0);
    await moved(["attach 1"]);
    await run(`show(0, "a2-")`);
    await onScreen("a1-a2-");
    await choose(1);
    await moved(["attach 2", "detach 1"]);
    await onScreen("b1-");
    await run(`show(0, "a3-")`);
    await choose(0);
    await moved(["attach 1", "detach 2"]);
    await onScreen("a1-a2-a3-", "also what it wrote while nobody looked, and nothing twice");
    await run(`look = { visible: false, front: false }; beat()`);
    await moved(["detach 1"], "nobody sees the window");
    await run(`show(0, "a4-"); beat()`);
    await moved([]);
    await onScreen("a1-a2-a3-");
    await run(`look = { visible: true, front: false }; beat()`);
    await moved(["attach 1"]);
    await onScreen("a1-a2-a3-a4-");
    await run(`on["settings-asked"]({ payload: null })`);
    await moved([], "beside Settings it can be seen");
    await resize(700);
    await moved(["detach 1"], "in a narrow window Settings covers it");
    await click("#settings-done");
    await moved(["attach 1"]);
    await run(`$$("#side-close")[0].click()`);
    await moved(["detach 1"]);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a terminal of the app gets the size of the window once it is seen, and is found again by a new page", async () => {
    // An older WebKit has no such canvas, and cannot measure a character that is out of sight.
    await run(`delete window.OffscreenCanvas; openedByApp(1); push({ id: "A", terminal: 1 })`);
    assert.deepEqual(await called("terminal_size"), []);
    await choose(0);
    const { id, cols, rows } = await until(async () => { const [size] = await called("terminal_size"); assert.ok(size); return size; });
    assert.ok(id === 1 && cols !== 100 && rows !== 30, `${cols} x ${rows}`);
    await run(`sessionStorage.setItem("terminals", JSON.stringify([{ id: 3, key: "claude:A", tool: "claude", folder: "/w/shop", cols: 90, rows: 20 }])); window.old = true`);
    await send("Page.reload");
    await until(async () => assert.ok(await run(`return !window.old && Boolean(window.on?.["quit-asked"])`), "the page is there again"));
    await until(async () => assert.equal(await run(`return $$(".term").length`), 1));
    await run(`show(2, "still-here"); push({ id: "A", terminal: 3 })`);
    await choose(0);
    await onScreen("still-here");
    await run(`sessionStorage.clear()`);
  });

  await scene("what a tool asked its terminal before is not answered again, and a key is never lost", async () => {
    const typed = async () => (await called("terminal_type")).map((c) => c.text);
    await run(`openedByApp(1); show(0, "\\u001b[6n\\u001b[chello"); push({ id: "A", terminal: 1 })`);
    await choose(0);
    await onScreen("hello");
    assert.deepEqual(await typed(), [], "the tool would take a late answer for keys");
    await run(`show(0, "\\u001b[6n")`);
    await until(async () => assert.deepEqual(await typed(), ["\u001b[1;6R"], "now it waits for the answer"));
    // The user types while the picture is still on its way.
    await run(`openedByApp(2); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 });
      replies.terminal_attach = async ({ output }) => { window.finish = () => output.onmessage(bytes("\\u001b[?1004h\\u001b[cready")); }; calls.length = 0`);
    await choose(1);
    await until(async () => assert.ok(await run(`return document.activeElement === $$(".term")[1].querySelector("textarea")`)));
    await press("x");
    await until(async () => assert.deepEqual(await typed(), ["x"]));
    await run(`finish()`);
    await onScreen("ready");
    await until(async () => assert.deepEqual(await typed(), ["x", "\u001b[I"], "it wants to know when it is in front, and it is"));
  });

  await scene("a menu is read and answered from the card also when its terminal is not on the screen", async () => {
    await run(`openedByApp(1); openedByApp(2); window.both = (number) => push({ id: "C", tool: "codex", terminal: 1, status: "waiting", says: { state: "blocked", need: "permission", text: "", number } }, { id: "A", terminal: 2 }); both(4)`);
    await choose(1);
    await run(`await wait(150); show(0, "${menu}")`); // drawn a moment after the report
    await until(async () => assert.match(await run(`return $$(".ask .request")[0]?.textContent ?? ""`), /rm -rf dist/));
    const looks = await attachings();
    assert.ok(looks.includes("attach 2") && !looks.includes("detach 2"), "the one on the screen stays");
    assert.equal(looks.filter((l) => l === "attach 1").length, looks.filter((l) => l === "detach 1").length, "only for a look");
    await run(`await wait(2500); calls.length = 0; await wait(1200)`);
    await moved([], "and not again and again");
    // The screen has changed, and the card does not know it yet.
    await run(`${another}`);
    await click(".ask .choice");
    await until(async () => assert.match(await run(`return $$("#side-error")[0].textContent`), /no answer was sent/));
    assert.deepEqual([await called("pick"), await run(`return $$("#side-name")[0].textContent`)], [[], "C"], "its terminal is shown instead");
    await choose(1);
    await run(`both(6)`);
    await until(async () => assert.match(await run(`return $$(".ask .request")[0]?.textContent ?? ""`), /git push --force/));
    await run(`await wait(700)`);
    await click(".ask .choice");
    await until(async () => assert.deepEqual(await called("pick"), [{ key: "claude:C", number: 6, choice: 1 }]));
  });

  await scene("a terminal that has ended keeps its last picture", async () => {
    await run(`openedByApp(1); openedByApp(2); show(0, "bye"); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 })`);
    await choose(0);
    await onScreen("bye");
    await run(`on["terminal-ended"]({ payload: 1 }); push({ id: "B", terminal: 2 })`);
    await moved(["attach 1"]);
    await run(`look = { visible: false, front: false }; beat(); look = {}; beat()`);
    await moved(["detach 1"], "it was attached when it ended, so there is nothing more to get");
    await onScreen("bye");
    await run(`replies.terminal_attach = () => Promise.reject("gone")`);
    await choose(0);
    await moved(["attach 2"]);
    await run(`beat()`);
    await moved([], "asked once");
  });

  await scene("the last words of a terminal that ended while nobody looked are asked for once", async () => {
    const box = (id) => run(`const { cols, rows } = (await import("/term.js")).terminals.get(${id}).term; return [cols, rows]`);
    await run(`openedByApp(1); openedByApp(2); openedByApp(3); show(0, "a1-"); window.three = () => push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 }, { id: "C", terminal: 3 }); three()`);
    await choose(0);
    await onScreen("a1-");
    await choose(1);
    await until(async () => assert.ok(await run(`return !pages[1] && Boolean(pages[2])`)));
    // It ends while another one is on the screen, and the board still shows it for a moment.
    await run(`calls.length = 0; show(0, "bye"); on["terminal-ended"]({ payload: 1 }); three()`);
    await moved([], "nobody looks");
    await choose(0);
    await moved(["attach 1", "detach 2"]);
    await onScreen("a1-bye", "all of it, and nothing twice");
    await run(`beat(); look = { visible: false, front: false }; beat(); look = {}; beat()`);
    await moved(["detach 1"], "only once, and the app hears that the page has left: its reader may still wait for it");
    await onScreen("a1-bye");
    // This one was never on the screen. What it wrote is right only in the 100 columns that it had: with
    // fewer, whatever the font, the "b" and the "y" are both in the last one, and the "y" covers the "b".
    await run(`show(2, "\\u001b[5;99Hb\\u001b[5;100Hye\\r\\n"); on["terminal-ended"]({ payload: 3 })`);
    await resize(1000);
    assert.deepEqual(await box(3), [100, 30]);
    // The words come when the terminal has been on the screen for a moment without them.
    await run(`const attach = replies.terminal_attach; replies.terminal_attach = async (asked) => { replies.terminal_attach = attach; await wait(200); return attach(asked); }`);
    await choose(2);
    await onScreen("bye");
    const [columns] = await until(async () => { const now = await box(3); assert.notEqual(now[0], 100, "and then it gets another size"); return now; });
    await choose(1);
    // Each measures its characters in its own rows, so by rounding they can be one column apart.
    await until(async () => assert.ok(Math.abs((await box(2))[0] - columns) <= 1, "that of the window, like one that runs"));
    // It ends while nobody sees the window.
    await until(async () => assert.ok(await run(`return Boolean(pages[2])`)));
    await run(`look = { visible: false, front: false }; beat(); await wait(50); calls.length = 0; show(1, "b-bye"); on["terminal-ended"]({ payload: 2 }); push()`);
    await moved([], "nobody looks");
    await run(`look = {}; beat()`);
    await moved(["attach 2"]);
    await onScreen("b-bye");
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a terminal that has ended is kept until eight others have ended since", async () => {
    const kept = async (expected, why) => until(async () => assert.deepEqual(await run(`return [...(await import("/term.js")).terminals.keys()]`), expected, why));
    const ends = (...ids) => run(`for (const id of ${JSON.stringify(ids)}) { openedByApp(id); on["terminal-ended"]({ payload: id }); }`);
    await run(`for (const id of [1, 2, 3]) openedByApp(id); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 }, { id: "C", terminal: 3 })`);
    await choose(0);
    await run(`for (const id of [1, 3, 2]) on["terminal-ended"]({ payload: id }); look = { visible: false, front: false }; push(); beat()`);
    await kept([1, 2, 3], "also when the board has none of them, and nobody sees the window");
    await run(`look = {}; beat()`);
    await ends(4, 5, 6, 7, 8, 9);
    await kept([1, 2, 3, 4, 5, 6, 7, 8, 9], "eight others, but the first one is on the screen");
    await ends(10);
    await kept([1, 2, 4, 5, 6, 7, 8, 9, 10], "the app has not kept the last words of number 3 either");
    await run(`$$("#side-close")[0].click()`);
    await kept([2, 4, 5, 6, 7, 8, 9, 10], "and the user has left the first one");
    assert.deepEqual(await called("terminal_close"), [], "none of this closes a terminal");
  });

  await scene("what a tool asks while the page leaves its terminal is answered once", async () => {
    const answered = async (expected, why) => {
      await until(async () => assert.deepEqual((await called("terminal_type")).map((c) => [c.id, c.text]), expected, why));
      await run(`await wait(300)`);
      assert.deepEqual((await called("terminal_type")).map((c) => [c.id, c.text]), expected, "nothing twice");
      await run(`calls.length = 0`);
    };
    // The app takes its time to say that the page has left, and how many pieces it had sent until then.
    await run(`openedByApp(1); openedByApp(2); show(0, "\\u001b[?1004hone"); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 }); window.left = {}; window.old = {};
      replies.terminal_detach = ({ id }) => new Promise((done) => { left[id] = (sent) => { old[id] = pages[id]; delete pages[id]; done(sent); }; })`);
    await choose(0);
    await onScreen("one");
    await until(async () => assert.equal((await called("terminal_type")).at(-1)?.text, "\u001b[I", "it is in front"));
    await run(`calls.length = 0`);
    await choose(1);
    await until(async () => assert.ok((await attachings()).includes("detach 1")));
    await answered([[1, "\u001b[O"]], "it is not any more, and that its text field loses the focus later is no news");
    await run(`show(0, "\\u001b[6n")`);
    await answered([[1, "\u001b[1;4R"]], "it was sent before the page had left");
    await run(`show(0, "\\u001b[?1004h")`);
    await answered([[1, "\u001b[O"]], "it asks again, and gets an answer again");
    // The user is back before the page has left. The next picture waits for that, so nothing is drawn twice.
    await choose(0);
    await moved(["detach 2"]);
    await run(`show(0, "-two")`);
    await onScreen("one-two");
    await run(`left[2](); left[1]()`);
    await moved(["attach 1"]);
    await until(async () => assert.deepEqual(await run(`const { isLive, terminals } = await import("/term.js"); return [isLive(1), terminals.get(1).told]`), [true, "\u001b[I"], "it is in front again, and has heard it"));
    await run(`calls.length = 0; old[1].onmessage(bytes("-twice\\u001b[6n"))`);
    await answered([], "it came after the page had left");
    await onScreen("one-two");
    await run(`show(0, "\\u001b[6n")`);
    await answered([[1, "\u001b[1;8R"]], "the page is back");
    // A long piece takes a longer way, and comes after the app has said that the page has left. It is the third.
    await choose(1);
    await until(async () => assert.ok((await attachings()).includes("detach 1")));
    await answered([[1, "\u001b[O"]], "it is not in front any more");
    await run(`left[1](3); await wait(100); old[1].onmessage(bytes("-long\\u001b[6n"))`);
    await answered([[1, "\u001b[1;13R"]], "the app had sent it to the page");
    await until(async () => assert.equal(await run(`return (await import("/term.js")).terminals.get(1).answers`), false, "the page has heard all that was sent to it"));
    await run(`old[1].onmessage(bytes("\\u001b[6n"))`);
    await answered([], "there is no fourth");
  });

  await scene("what a tool asks in its first words is answered once its terminal has a number", async () => {
    await run(`push({ id: "A", job: "a" }); replies.open_here = async ({ output }) => { output.onmessage(bytes("hi\\u001b[6n")); await wait(100); return 7; }`);
    await run(`await bring(0)`);
    await until(async () => assert.deepEqual(await called("terminal_type"), [{ id: 7, text: "\u001b[1;3R" }]));
    await run(`pages[7].onmessage(bytes(" there"))`);
    await onScreen("hi there");
  });

  await scene("a tool hears that its terminal is not in front any more, also when the page switches by itself", async () => {
    const [front, away] = ["\u001b[I", "\u001b[O"];
    const told = (id) => run(`return calls.filter(([c, args]) => c === "terminal_type" && args.id === ${id}).map(([, { text }]) => text)`);
    const hears = async (id, expected, why) => {
      await until(async () => assert.deepEqual(await told(id), expected, why));
      await run(`await wait(300)`); // the text field loses the focus a moment later
      assert.deepEqual(await told(id), expected, "nothing twice");
      await run(`calls.length = 0`);
    };
    await run(`openedByApp(1); openedByApp(2); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 })`);
    await choose(0);
    await until(async () => assert.ok(await run(`return document.activeElement === $$(".term")[0].querySelector("textarea")`)));
    await run(`show(0, "\\u001b[?1004hasks")`);
    await onScreen("asks");
    await run(`calls.length = 0; on["go-to"]({ payload: "claude:B" })`); // a click on a notification
    await hears(1, [away]);
    await run(`on["go-to"]({ payload: "claude:A" })`);
    await hears(1, [front]);
    await run(`look = { visible: false, front: false }; beat()`);
    await hears(1, [away], "nobody sees the window");
    await run(`look = { visible: true, front: true }; beat()`);
    await hears(1, [front]);
    await run(`openedByApp(3); show(2, "\\u001b[?1004hasks"); const { look } = await import("/term.js"); await look(3)`);
    await hears(3, [away], "one that the app opened was never in front");
    assert.deepEqual(await told(1), []);
    await run(`openedByApp(4); show(3, "\\u001b[?1004hon the screen"); push({ id: "A", terminal: 1 }, { id: "D", terminal: 4 });
      $$("#search")[0].focus(); calls.length = 0; on["go-to"]({ payload: "claude:D" })`);
    await onScreen("on the screen");
    await hears(4, [away], "the user types in the search");
  });

  await scene("a tool that begins to listen while the page is away hears that its terminal is in front again", async () => {
    const last = () => run(`return calls.filter(([c, args]) => c === "terminal_type" && args.id === 1).at(-1)?.[1].text`);
    const focused = () => until(async () => assert.ok(await run(`return document.activeElement === $$(".term")[0].querySelector("textarea")`)));
    await run(`openedByApp(1); openedByApp(2); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 })`);
    await choose(0);
    await focused();
    await run(`show(0, "\\u001b[?1004hfirst")`);
    await until(async () => assert.equal(await last(), "\u001b[I"));
    // One tool ends and another begins in the same terminal.
    await run(`show(0, "\\u001b[?1004l")`);
    await until(async () => assert.ok(await run(`return !(await import("/term.js")).terminals.get(1).term.modes.sendFocusMode`)));
    await choose(1);
    await until(async () => assert.ok(await run(`return !pages[1] && Boolean(pages[2])`)));
    await run(`show(0, "\\u001b[?1004h-second")`); // the app answers that it is not in front
    // The text field has the focus before the picture is there, so that brings no report by itself.
    await run(`calls.length = 0; const attach = replies.terminal_attach; replies.terminal_attach = (asked) => new Promise((done) => { window.finish = () => done(attach(asked)); })`);
    await choose(0);
    await focused();
    await run(`finish()`);
    await onScreen("first-second");
    await until(async () => assert.equal(await last(), "\u001b[I", "it is in front"));
  });

  /** Until a terminal has drawn its new size: before that, the page may still bring it to its end. */
  const atRest = (id) => until(async () => assert.ok(await run(`const { live, moving } = (await import("/term.js")).terminals.get(${id}); return live && !moving`), "nothing is on its way"));
  /** A computer that draws late: after `hold` nothing is drawn before `draw`, and the page has no idle moment. A
   *  terminal that is made after this also learns only then that it has come on the screen, and its new height. A
   *  frame that was asked for before `hold` and has not come yet is held too: in a browser it never comes without
   *  that news. */
  const drawsLate = () => run(`const now = requestAnimationFrame.bind(window), idle = requestIdleCallback.bind(window), held = [], Seen = IntersectionObserver;
    let holds = false;
    window.IntersectionObserver = class extends Seen { constructor(tell, how) { super((...news) => (holds ? held.push(() => tell(...news)) : tell(...news)), how); } };
    window.requestAnimationFrame = (f) => (holds ? held.push(f) : now((at) => (holds ? held.push(f) : f(at))));
    window.requestIdleCallback = (f) => (holds ? held.push(() => idle(f)) : idle((left) => (holds ? held.push(() => idle(f)) : f(left))));
    window.hold = async () => { await framed(); holds = true; }; // xterm is at rest only a frame after it is drawn
    window.draw = () => { holds = false; held.splice(0).forEach((f) => f(performance.now())); }`);
  /** Turns the wheel over the terminal on the screen. */
  const turn = async (deltaY) => {
    const [x, y] = await run(`const r = $$("#terms")[0].getBoundingClientRect(); return [r.x + 100, r.y + 100]`);
    await send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY });
  };
  /** Where the first terminal is: its first line on the screen, how far that is from the end, how many rows it has,
   *  and what is drawn. */
  const place = () => run(`const { term } = (await import("/term.js")).terminals.get(1), { baseY, viewportY } = term.buffer.active; return { line: viewportY, up: baseY - viewportY, rows: term.rows, text: screenText() }`);
  /** Two terminals of a computer that draws late. The first one has 300 lines, and is on the screen. */
  const twoDrawnLate = async () => {
    await resize(1280); // for pictures this has twice the pixels, and with that xterm measures everything anew
    await drawsLate();
    await run(`openedByApp(1); openedByApp(2); show(0, Array.from({ length: 300 }, (_, i) => "line " + i + "\\n").join("")); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 })`);
    await choose(0);
    await until(async () => assert.match((await place()).text, /line 299$/));
    await atRest(1);
  };
  /** The user goes to the second terminal, the window gets this height, and they come back to the first one, which
   *  is not drawn yet. */
  const backBeforeItIsDrawn = async (height) => {
    await choose(1);
    await atRest(2);
    if (height) await resize(1280, height);
    await run(`await hold()`);
    await choose(0);
    await until(async () => assert.ok(await run(`return (await import("/term.js")).isLive(1)`)));
  };
  /** What the first tool writes now, piece by piece. */
  const writes = (...pieces) => run(`for (const piece of ${JSON.stringify(pieces)}) { show(0, piece); await new Promise((done) => setTimeout(done, 20)); }`);

  await scene("where the user was reading is found again", async () => {
    await run(`openedByApp(1); show(0, Array.from({ length: 300 }, (_, i) => "line " + i + "\\n").join("")); push({ id: "A", terminal: 1 })`);
    await choose(0);
    await until(async () => assert.match(await run(`return screenText()`), /line 299$/));
    await atRest(1);
    await run(`(await import("/term.js")).terminals.get(1).term.scrollLines(-100)`);
    const before = await until(async () => { const now = await place(); assert.ok(now.text.startsWith(`line ${now.line}line`) && now.text.endsWith("line 200"), "that is drawn"); return now; });
    assert.equal(before.up, 100);
    await run(`calls.length = 0; look = { visible: false, front: false }; beat()`);
    await moved(["detach 1"]);
    await run(`look = { visible: true, front: true }; beat()`);
    await moved(["attach 1"]);
    await atRest(1);
    await until(async () => assert.deepEqual(await place(), before)); // the text is there once it is drawn
    // Also when the window has another size by then, and the tool writes on before it is drawn.
    await drawsLate();
    await run(`calls.length = 0; look = { visible: false, front: false }; beat()`);
    await moved(["detach 1"]);
    await resize(1280, 600);
    await run(`await hold(); look = { visible: true, front: true }; beat()`);
    await moved(["attach 1"]);
    await until(async () => assert.ok(await run(`return (await import("/term.js")).isLive(1)`)));
    await run(`show(0, "more\\nand more\\n"); await wait(100); draw()`);
    await atRest(1);
    await until(async () => { const { up, text } = await place(); assert.deepEqual([up, /line 200$/.test(text)], [102, true], `in a lower window: ${text.slice(-9)}`); });
    await send("Emulation.clearDeviceMetricsOverride");
  });

  for (const what of ["a key", "a turn down"]) await scene(`${what} before a terminal is drawn does not take it from its end`, async () => {
    await twoDrawnLate();
    await backBeforeItIsDrawn(600);
    // Its scroll bar still has the old height, so xterm leaves it above its end while the tool writes.
    await writes("more\n", "and more\nand more\n");
    const { up } = await until(async () => { const now = await place(); assert.ok(now.up > 0, "it stands above its end"); return now; });
    if (what === "a key") {
      await run(`(await import("/term.js")).terminals.get(1).term.focus()`);
      await terminalHasKeys();
      await press("a");
    } else await turn(600);
    await until(async () => { const now = await place(); assert.ok(now.up > 0 && now.up < up, `it goes down a part of the way: from ${up} to ${now.up}`); });
    await run(`draw()`);
    await atRest(1);
    assert.equal((await place()).up, 0, "at its end once it is drawn");
    await writes("later\n");
    await until(async () => assert.match((await place()).text, /later$/, "and it follows its tool"));
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("who turns back to the end follows the tool again, also when the window changes before it is drawn", async () => {
    await twoDrawnLate();
    await run(`(await import("/term.js")).terminals.get(1).term.scrollLines(-10)`);
    await until(async () => assert.equal((await place()).up, 10));
    await backBeforeItIsDrawn();
    const { rows } = await place();
    await until(async () => { await turn(600); assert.equal((await place()).up, 0, "the user turns to the end"); });
    await resize(1280, 600);
    await until(async () => assert.ok((await place()).rows < rows, "it has made room"));
    await writes("more\n", "and more\n");
    await run(`draw()`);
    await atRest(1);
    assert.equal((await place()).up, 0, "still at its end");
    await writes("later\n");
    await until(async () => assert.match((await place()).text, /later$/, "and it follows its tool"));
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("where the user was reading is found again when the window changes once more before it is drawn", async () => {
    await twoDrawnLate();
    await run(`(await import("/term.js")).terminals.get(1).term.scrollLines(-100)`);
    await until(async () => assert.match((await place()).text, /line 200$/));
    await backBeforeItIsDrawn(700);
    const now = await place(), line = now.line + now.up - 100; // the row and the number of a line are the same here
    await resize(1280, 600);
    await until(async () => assert.ok((await place()).rows < now.rows, "it has made room again"));
    await run(`draw()`);
    await atRest(1);
    await until(async () => { const { text } = await place(); assert.ok(text.startsWith(`line ${line}line`), `${line}: ${text.slice(0, 9)}`); });
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("who scrolls up while the terminal gets another size stays there", async () => {
    await run(`openedByApp(1); show(0, Array.from({ length: 300 }, (_, i) => "line " + i + "\\n").join("")); push({ id: "A", terminal: 1 })`);
    await choose(0);
    await until(async () => assert.match(await run(`return screenText()`), /line 299$/));
    await atRest(1);
    const type = (text) => run(`const box = $$("#say-text")[0]; box.value = ${JSON.stringify(text)}; box.dispatchEvent(new Event("input", { bubbles: true }))`);
    await drawsLate();
    const { rows } = await place();
    await run(`await hold()`);
    await type("a\nb\nc");
    await until(async () => assert.ok((await place()).rows < rows, "it has made room"));
    await turn(-600);
    const { up } = await until(async () => { const now = await place(); assert.ok(now.up > 0, "it is scrolled"); return now; });
    await run(`draw()`);
    await atRest(1);
    assert.equal((await place()).up, up, "the page does not take the user back to the end");
    await run(`show(0, "more\\nand more\\n")`);
    await until(async () => assert.equal((await place()).up, up + 2, "nor does what the tool writes"));
    // Who has turned back to the end by then is at the end, and stays there. One turn is only some lines.
    const toEnd = () => until(async () => { await turn(600); assert.equal((await place()).up, 0); });
    await toEnd();
    await run(`await hold()`);
    await type("");
    await until(async () => assert.equal((await place()).rows, rows));
    await until(async () => { await turn(-600); assert.ok((await place()).up > 0); });
    await toEnd();
    await run(`draw()`);
    await atRest(1);
    assert.equal((await place()).up, 0, "at the end again");
    await run(`show(0, "more\\n")`);
    await until(async () => assert.match(await run(`return screenText()`), /more$/, "and it follows its tool"));
  });

  /** How much the page has said that it has drawn of this terminal, each time that it said so. */
  const drew = (id) => run(`return calls.filter(([c, args]) => c === "terminal_drawn" && args.id === ${id}).map(([, { drawn }]) => drawn)`);
  /** 100 KiB of lines, as a terminal gets them, and how much such a piece counts: 256 more than its bytes, as in the
   *  app. `ONE` is a piece of three letters. */
  const many = `window.many = ("x".repeat(62) + "\\n").repeat(1600);`, MANY = 100 * 1024 + 256, ONE = 3 + 256;

  await scene("the page says how much it has drawn of a terminal, and begins anew with each picture", async () => {
    await run(`${many} openedByApp(1); openedByApp(2); show(0, "one"); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 })`);
    await choose(0);
    await run(`show(0, many)`);
    await until(async () => assert.match(await run(`return screenText()`), /^x+$/));
    await run(`await wait(200)`);
    assert.deepEqual(await drew(1), [], "not for so little");
    await run(`show(0, many)`);
    await until(async () => assert.equal((await drew(1)).length, 1));
    await run(`show(0, many); show(0, many)`);
    const said = await until(async () => { const said = await drew(1); assert.ok(said.length > 1); return said; });
    assert.deepEqual(said, [ONE + 2 * MANY, ONE + 4 * MANY], "all that has come, each time");
    // Nothing is said of what is still drawn when the page has left: the next word would be about another picture.
    await run(`calls.length = 0; show(0, many); show(0, many); $$(".row .name")[1].click(); await (await import("/term.js")).terminals.get(1).left`);
    assert.deepEqual(await drew(1), []);
    await moved(["attach 2", "detach 1"]);
    await choose(0);
    const first = 3 + 6 * (MANY - 256) + 256;
    await until(async () => assert.deepEqual(await drew(1), [first], "the first piece is all that there was, in one"));
    await run(`show(0, many); show(0, many)`);
    await until(async () => assert.deepEqual(await drew(1), [first, first + 2 * MANY]));
    // Short ones are hardly any bytes, and each of them needs memory in the page. Told after 128 KiB of the count.
    await run(`calls.length = 0; for (let i = 0; i < 1000; i++) show(0, "abc")`);
    const enough = Math.ceil(128 * 1024 / ONE);
    await until(async () => assert.deepEqual(await drew(1), [first + 2 * MANY + enough * ONE]));
  });

  await scene("what comes before a new terminal has its number is drawn and counted too", async () => {
    await run(`${many} push({ id: "A", job: "a" }); replies.open_here = async ({ output }) => { for (const piece of [many, many, "end"]) output.onmessage(bytes(piece)); await wait(100); return 7; }; await bring(0)`);
    await until(async () => assert.deepEqual(await drew(7), [2 * MANY - 2 * 1600])); // here the lines have no "\r"
    await until(async () => assert.match(await run(`return screenText()`), /end$/));
  });

  await scene("a terminal that the page was too slow for is attached anew, once, and nothing is drawn twice", async () => {
    const typed = async () => (await called("terminal_type")).map((c) => c.text);
    // The app has taken the first terminal away from the page. What it wrote since is only in the next picture.
    const behind = `window.old = pages[1]; delete pages[1];`;
    await run(`openedByApp(1); openedByApp(2); show(0, "\\u001b[?1004hone-"); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 })`);
    await choose(0);
    await until(async () => assert.equal((await typed()).at(-1), "\u001b[I", "it is in front"));
    await run(`show(0, "\\u001b[6n")`);
    await until(async () => assert.equal((await typed()).at(-1), "\u001b[1;5R", "where the cursor is"));
    await run(`calls.length = 0; ${behind} show(0, "two-"); old.onmessage(bytes("two-")); on["terminal-behind"]({ payload: 1 }); old.onmessage(bytes("late-\\u001b[6n")); await wait(100); old.onmessage(bytes("later-"))`);
    await until(async () => assert.ok(await run(`return (await import("/term.js")).isLive(1)`)));
    await onScreen("one-two-");
    assert.deepEqual((await typed()).filter((text) => text !== "\u001b[I"), [], "nothing is answered again, and its tool does not hear that the user has gone");
    assert.equal((await attachings()).filter((what) => what === "attach 1").length, 1);
    await run(`calls.length = 0; old.onmessage(bytes("too late-")); show(0, "three")`);
    await onScreen("one-two-three");
    // Nobody sees the second one, and the page does not know the last one.
    await run(`on["terminal-behind"]({ payload: 2 }); on["terminal-behind"]({ payload: 99 })`);
    await moved([], "nothing to do");
  });

  await scene("a terminal that the page was too slow for stands at its end, or where the user was reading", async () => {
    await run(`openedByApp(1); show(0, Array.from({ length: 300 }, (_, i) => "line " + i + "\\n").join("")); push({ id: "A", terminal: 1 })`);
    await choose(0);
    await until(async () => assert.match((await place()).text, /line 299$/));
    await atRest(1);
    const again = async () => {
      await run(`calls.length = 0; delete pages[1]; on["terminal-behind"]({ payload: 1 })`);
      await until(async () => assert.ok((await attachings()).includes("attach 1")));
      await atRest(1);
    };
    await again();
    assert.equal((await place()).up, 0);
    await writes("more\n");
    await until(async () => assert.match((await place()).text, /more$/, "it follows its tool"));
    await run(`(await import("/term.js")).terminals.get(1).term.scrollLines(-100)`);
    await until(async () => assert.match((await place()).text, /line 201$/));
    const before = await place();
    await again();
    await until(async () => assert.deepEqual(await place(), before));
    // The page is too slow for the new picture too: that one is not drawn yet, and nobody has read in it.
    await run(`const attach = replies.terminal_attach; replies.terminal_attach = async (asked) => { replies.terminal_attach = attach; await attach(asked); delete pages[1]; on["terminal-behind"]({ payload: 1 }); }`);
    await again();
    assert.equal((await attachings()).filter((what) => what === "attach 1").length, 2);
    await until(async () => assert.deepEqual(await place(), before));
  });

  /** The app has given the page up for the first terminal. The new picture comes only after `comes()`. */
  const GIVEN_UP = `const leaves = replies.terminal_detach; replies.terminal_detach = (asked) => new Promise((done) => { window.comes = () => { replies.terminal_detach = leaves; done(leaves(asked)); }; }); delete pages[1]; on["terminal-behind"]({ payload: 1 });`;
  const givenUp = () => run(GIVEN_UP);
  /** The user has gone from the first terminal to another one, and is back. Its new picture comes only after
   *  `comes()`. */
  const cameBack = async () => {
    await run(`openedByApp(2); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 })`);
    await choose(1);
    await atRest(2);
    await run(`const attach = replies.terminal_attach; replies.terminal_attach = (asked) => new Promise((done) => { window.comes = () => { replies.terminal_attach = attach; done(attach(asked)); }; })`);
    await choose(0);
    await until(async () => assert.ok(await run(`return Boolean(window.comes)`)));
  };
  /** The first terminal with 300 lines, on the screen and at its end, or so many lines above it. */
  const longOne = async (up = 0) => {
    await run(`openedByApp(1); show(0, Array.from({ length: 300 }, (_, i) => "line " + i + "\\n").join("")); push({ id: "A", terminal: 1 })`);
    await choose(0);
    await until(async () => assert.match((await place()).text, /line 299$/));
    await atRest(1);
    if (!up) return;
    await run(`(await import("/term.js")).terminals.get(1).term.scrollLines(-${up})`);
    await until(async () => assert.equal((await place()).up, up));
  };
  /** A key, until the app has it. */
  const typesInTheFirst = async () => {
    await run(`calls.length = 0; (await import("/term.js")).terminals.get(1).term.focus()`);
    await terminalHasKeys();
    await press("a");
    await until(async () => assert.ok(await run(`return calls.some(([c, args]) => c === "terminal_type" && args.id === 1 && args.text === "a")`), "the key has come"));
  };
  const followsItsTool = async () => {
    await atRest(1);
    assert.equal((await place()).up, 0, "the user is at the end");
    await writes("later\n");
    await until(async () => assert.match((await place()).text, /later$/, "and follows the tool"));
  };

  // The old picture is still there, and the user can move in it.
  for (const [late, when] of [[givenUp, ""], [cameBack, ", after another terminal"]]) {
    for (const what of ["a key", "a turn down"]) await scene(`who goes back to the end before the new picture is there follows the tool: ${what}${when}`, async () => {
      await longOne(what === "a key" ? 100 : 10); // one turn is only some lines, and each takes a slow computer its time
      await late();
      if (what === "a key") await typesInTheFirst();
      await until(async () => { if (what === "a turn down") await turn(600); assert.equal((await place()).up, 0, "the user goes to the end"); });
      await run(`comes()`);
      await followsItsTool();
    });
  }

  // Where the user was reading is asked when the first piece of the new picture comes. Who types after that is at the
  // end all the same.
  await scene("a key while the new picture is being drawn leads to the end", async () => {
    await longOne(100);
    await run(`const { term } = (await import("/term.js")).terminals.get(1), attach = replies.terminal_attach;
      replies.terminal_attach = async (asked) => { replies.terminal_attach = attach; await attach(asked); term.input("a"); window.typed = true; };
      delete pages[1]; on["terminal-behind"]({ payload: 1 })`);
    await until(async () => assert.ok(await run(`return window.typed`)));
    await followsItsTool();
  });

  /** One turn up from the end, until that is drawn. The row and the number of a line are the same here. */
  const turnsUp = async () => {
    await turn(-600);
    return until(async () => { const now = await place(); assert.ok(now.up > 0 && now.text.startsWith(`line ${now.line}line`), "it is scrolled, and that is drawn"); return now; });
  };
  /** The new picture comes, and the user is where they were. */
  const comesAndStays = async (before) => {
    await run(`comes()`);
    await atRest(1);
    await until(async () => assert.deepEqual(await place(), before));
  };

  for (const what of ["a key", "a key and a turn up"]) await scene(`${what} between two new pictures, of which the first was never drawn to its end: what the user did last counts`, async () => {
    await longOne(100);
    await run(`const attach = replies.terminal_attach; replies.terminal_attach = async (asked) => { replies.terminal_attach = attach; await attach(asked); ${GIVEN_UP} };
      delete pages[1]; on["terminal-behind"]({ payload: 1 })`);
    await until(async () => { assert.ok(await run(`return Boolean(window.comes)`)); assert.match((await place()).text, /line 299$/, "the first one is on the screen"); });
    await typesInTheFirst();
    if (what === "a key") {
      await run(`comes()`);
      await followsItsTool();
    } else await comesAndStays(await turnsUp());
  });

  for (const [late, when] of [[givenUp, ""], [cameBack, ", after another terminal"]]) await scene(`who scrolls up before the new picture is there stays there${when}`, async () => {
    await longOne();
    await late();
    await comesAndStays(await turnsUp());
  });

  await scene("who has typed and scrolls up after that stays there when a new picture comes", async () => {
    await longOne();
    await typesInTheFirst();
    const before = await turnsUp();
    await givenUp();
    await comesAndStays(before);
  });

  // The new picture has the questions of the tool in it, and xterm answers them once more while it is drawn.
  await scene("what the terminal itself answers is no key: the user stays where they were reading", async () => {
    await longOne(100);
    await run(`show(0, "\\u001b[6n\\u001b[c")`);
    const before = await until(async () => { const now = await place(); assert.ok(now.text.startsWith(`line ${now.line}line`), "that is drawn"); return now; });
    assert.equal(before.up, 100);
    await givenUp();
    await run(`window.answers = 0; (await import("/term.js")).terminals.get(1).term.onData(() => { answers++; })`);
    await comesAndStays(before);
    assert.equal(await run(`return answers`), 2, "it has answered");
  });

  // Nobody has scrolled. That the terminal stands above its end for a moment is not where the user reads.
  for (const what of ["the page is too slow for it", "the user goes away and comes back"]) await scene(`a terminal that is not drawn yet gets to its end also when ${what}`, async () => {
    await twoDrawnLate();
    await backBeforeItIsDrawn(600);
    await writes("more\n", "and more\nand more\n");
    await until(async () => assert.ok((await place()).up > 0, "it stands above its end"));
    await run(`calls.length = 0`);
    if (what.startsWith("the page")) await run(`delete pages[1]; on["terminal-behind"]({ payload: 1 })`);
    else {
      await choose(1);
      await moved(["attach 2", "detach 1"]);
      await choose(0);
    }
    await until(async () => assert.ok((await attachings()).includes("attach 1") && await run(`return (await import("/term.js")).isLive(1)`)));
    await run(`draw()`);
    await atRest(1);
    assert.equal((await place()).up, 0, "at its end once it is drawn");
    await writes("later\n");
    await until(async () => assert.match((await place()).text, /later$/, "and it follows its tool"));
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("where the user was reading is found again when the page is too slow before the terminal is drawn", async () => {
    await twoDrawnLate();
    await run(`(await import("/term.js")).terminals.get(1).term.scrollLines(-100)`);
    await until(async () => assert.match((await place()).text, /line 200$/));
    await backBeforeItIsDrawn(600);
    const now = await place(), line = now.line + now.up - 100; // the row and the number of a line are the same here
    await writes("more\n", "and more\nand more\n");
    await run(`calls.length = 0; delete pages[1]; on["terminal-behind"]({ payload: 1 })`);
    await until(async () => assert.ok((await attachings()).includes("attach 1") && await run(`return (await import("/term.js")).isLive(1)`)));
    await run(`draw()`);
    await atRest(1);
    await until(async () => { const { text } = await place(); assert.ok(text.startsWith(`line ${line}line`), `${line}: ${text.slice(0, 9)}`); });
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("who has scrolled up before the terminal is drawn stays there also when the page is too slow for it", async () => {
    await twoDrawnLate();
    await backBeforeItIsDrawn();
    await turn(-600);
    const { up } = await until(async () => { const now = await place(); assert.ok(now.up > 0, "it is scrolled"); return now; });
    await run(`calls.length = 0; delete pages[1]; on["terminal-behind"]({ payload: 1 })`);
    await until(async () => assert.ok((await attachings()).includes("attach 1") && await run(`return (await import("/term.js")).isLive(1)`)));
    await run(`draw()`);
    await atRest(1);
    assert.equal((await place()).up, up);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a card shows no menu from a picture that the page was too slow for", async () => {
    await run(`openedByApp(1, "codex"); show(0, "${menu}"); push({ id: "C", tool: "codex", terminal: 1 })`);
    await choose(0);
    await atRest(1);
    await givenUp();
    await run(`${another}; ${codex(4)}`); // it asks something else by now
    const card = () => run(`return $$(".ask").map((n) => n.textContent)`);
    await until(async () => assert.equal((await card()).length, 1));
    assert.doesNotMatch((await card())[0], /rm -rf dist/);
    await run(`comes()`);
    await until(async () => assert.match((await card())[0], /git push --force/));
  });

  await scene("a tool that begins to listen while the page is given up hears that its terminal is in front", async () => {
    const heard = () => run(`return calls.filter(([c]) => c === "terminal_type").map(([, { text }]) => text)`);
    await run(`openedByApp(1); push({ id: "A", terminal: 1 })`);
    await choose(0);
    await terminalHasKeys();
    await run(`show(0, "\\u001b[?1004hfirst")`);
    await until(async () => assert.equal((await heard()).at(-1), "\u001b[I"));
    // One tool ends and another begins in the same terminal. The app tells that one that it is not in front.
    await run(`show(0, "\\u001b[?1004l")`);
    await until(async () => assert.ok(await run(`return !(await import("/term.js")).terminals.get(1).term.modes.sendFocusMode`)));
    await givenUp();
    await run(`show(0, "\\u001b[?1004h-second"); calls.length = 0; comes()`);
    await onScreen("first-second");
    await until(async () => assert.deepEqual(await heard(), ["\u001b[I"], "it is in front"));
  });

  // Which of the page's next calls of `write` are refused. The third one asks whether all is drawn, and is made
  // again. The fifth one begins the new picture, so that needs another one.
  for (const refused of [[1], [1, 2, 4]]) await scene(`a terminal that takes no more is attached anew, and nothing is thrown, ${refused.length} x`, async () => {
    await run(`openedByApp(1); show(0, "one-"); push({ id: "A", terminal: 1 })`);
    await choose(0);
    await onScreen("one-");
    // As xterm does when too much waits. The app's channel would give nothing more to the page after that.
    const thrown = await run(`const { term } = (await import("/term.js")).terminals.get(1), { write } = term;
      let nth = 0; calls.length = 0;
      term.write = (...what) => { if (${JSON.stringify(refused)}.includes(nth++)) throw new Error("write data discarded"); write.apply(term, what); };
      try { for (const piece of ["\\u001b[6n", "two-", "three-"]) show(0, piece); return null; } catch (error) { return String(error); }`);
    assert.equal(thrown, null);
    await onScreen("one-two-three-", "all of it, and nothing twice");
    await until(async () => assert.ok(await run(`return (await import("/term.js")).isLive(1)`)));
    assert.equal((await attachings()).filter((what) => what === "attach 1").length, refused.includes(4) ? 2 : 1);
    assert.deepEqual((await called("terminal_type")).map((c) => c.text), ["\u001b[1;5R"], "what was asked before is answered, once");
    await run(`show(0, "four")`);
    await onScreen("one-two-three-four");
  });

  await scene("a terminal that the page was too slow for as it ended shows its last words", async () => {
    await run(`for (const id of [1, 2, 3]) { openedByApp(id); show(id - 1, "one-"); } push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 }, { id: "C", terminal: 3 })`);
    const behind = (id) => `on["terminal-behind"]({ payload: ${id} });`, ended = (id) => `on["terminal-ended"]({ payload: ${id} });`;
    for (const [id, news] of [[1, behind(1) + ended(1)], [2, ended(2) + behind(2)]]) {
      await choose(id - 1);
      await until(async () => assert.ok(await run(`return (await import("/term.js")).isLive(${id})`)));
      await run(`calls.length = 0; delete pages[${id}]; show(${id - 1}, "bye"); ${news}`);
      await onScreen("one-bye", `${id}`);
      await moved([`attach ${id}`, `detach ${id}`]);
    }
    // The user has gone to another one by then. It is attached once they come back.
    await choose(2);
    await until(async () => assert.ok(await run(`return (await import("/term.js")).isLive(3)`)));
    await run(`delete pages[3]; ${ended(3)}`);
    await choose(0);
    await run(`calls.length = 0; show(2, "bye"); ${behind(3)}`);
    await moved([]);
    await choose(2);
    await moved(["attach 3"]);
    await onScreen("one-bye");
  });

  await scene("who reads a terminal that the page was too slow for gets the new picture", async () => {
    await run(`openedByApp(1); openedByApp(2); show(0, "one"); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 }); const attach = replies.terminal_attach;
      replies.terminal_attach = async () => { replies.terminal_attach = attach; };
      const { look, onScreen } = await import("/term.js"); window.read = null; look(1, () => { read = onScreen(1, "one"); })`);
    await moved(["attach 1"], "nothing comes of the first picture");
    await run(`on["terminal-behind"]({ payload: 1 })`);
    await until(async () => assert.equal(await run(`return read`), true));
  });

  await scene("a new terminal that the page was too slow for before it had its number is attached anew", async () => {
    await run(`push({ id: "A", job: "a" }); replies.open_here = async ({ output }) => { output.onmessage(bytes("one-")); on["terminal-behind"]({ payload: 7 }); written[7] = "one-two"; return 7; }; await bring(0)`);
    await onScreen("one-two");
    assert.equal((await attachings()).filter((what) => what === "attach 7").length, 1);
  });

  await scene("the phone command needs one look at its terminal, also when the user has gone to another one", async () => {
    await run(`openedByApp(1); openedByApp(2); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 });
      replies.to_phone = async ({ step }) => { if (step === "type") { $$(".row .name")[1].click(); setTimeout(() => show(0, "\\u001b[2J\\u001b[H❯ /remote-control"), 900); } }`);
    await choose(0);
    await moved(["attach 1"]);
    await click("#side-phone");
    await click("#confirm-yes");
    await until(async () => assert.deepEqual((await called("to_phone")).map((c) => c.step), ["type", "enter"]));
    await moved(["attach 1", "attach 2", "detach 1", "detach 1"]);
  });

  await scene("a look at a terminal that ended before its picture came does not wait for ever", async () => {
    await run(`replies.terminal_attach = async () => {}; openedByApp(1); push({ id: "A", terminal: 1 })`);
    await choose(0);
    await moved(["attach 1"]);
    await run(`look = { visible: false, front: false }; beat()`);
    await moved(["detach 1"]);
    await run(`on["terminal-ended"]({ payload: 1 })`);
    const back = (ends) => run(`const { look } = await import("/term.js"); const looks = look(${ends}).then(() => "came back"); await wait(50); on["terminal-ended"]({ payload: ${ends} }); return Promise.race([looks, wait(3000).then(() => "still waits")])`);
    assert.equal(await back(1), "came back");
    await run(`openedByApp(2)`);
    assert.equal(await back(2), "came back", "also when it ends during the look");
  });

  const enter = (modifiers = 0) => send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13, modifiers });
  /** The message box: what is in it, whether one can type there, and its line of words. */
  const sayBox = () => run(`const box = $$("#say-text")[0]; return $$("#say")[0].checkVisibility() ? [box.value, !box.disabled, $$("#say-note")[0].textContent] : null`);
  const said = async () => (await called("say")).map((c) => [c.key, c.text]);
  const hint = "Enter sends, Shift+Enter makes a new line. Paste or drop a file to attach it.";
  const ask = "It is asking a question. Answer it first.";
  const away = "It runs in another terminal. Send asks you first, and then moves it here with your message.";
  const unsent = "It is typed in the terminal but was not sent: Bellboard was not sure that Enter would send exactly this. Look there, and press Enter if it is right.";
  /** Agents A, B and so on, each in a terminal of the app, and the first one on the screen. */
  const inTerminals = async (...ids) => {
    await run(`${ids.map((_, i) => `openedByApp(${i + 1});`).join(" ")} push(${ids.map((id, i) => `{ id: "${id}", terminal: ${i + 1} }`)})`);
    await choose(0);
    await until(async () => assert.deepEqual(await sayBox(), ["", true, hint]));
  };

  await scene("a terminal that nobody scrolled stays at its end, also when it gets smaller", async () => {
    const ends = (id) => run(`const { baseY, viewportY } = (await import("/term.js")).terminals.get(${id}).term.buffer.active; return [baseY > 200, baseY - viewportY]`);
    const lines = `Array.from({ length: 300 }, (_, i) => "line " + i + "\\n").join("") + "end"`;
    for (let id = 1; id <= 12; id++) { // it depends on when it is drawn: without its care, one of three was wrong
      const atEnd = async (why) => {
        await atRest(id);
        await until(async () => assert.deepEqual(await ends(id), [true, 0], `${id}: how far it is from its end, ${why}`));
      };
      // It was in a bigger window before.
      await run(`on["terminal-opened"]({ payload: { id: ${id}, key: null, tool: "claude", folder: "/w/shop", cols: 100, rows: ${29 + id} } }); show(${id - 1}, ${lines}); push({ id: "P${id}", terminal: ${id} }); await wait(${id * 3}); $$(".row .name")[0].click(); await wait(200)`);
      await atEnd("at first");
      await run(`for (let i = 0; i < 5; i++) { show(${id - 1}, "\\nmore"); await wait(5); }`);
      await atEnd("later");
    }
    // While its tool writes, the message box grows and gets smaller.
    await run(`const box = $$("#say-text")[0]; for (let i = 0; i < 40; i++) { box.value = "a\\n".repeat(i % 6); box.dispatchEvent(new Event("input", { bubbles: true })); show(11, "\\nmore " + i); await wait(i % 9); }`);
    await atRest(12);
    await until(async () => assert.deepEqual(await ends(12), [true, 0]));
  });

  await scene("a message goes to the agent on the screen, as it was typed", async () => {
    await inTerminals("A", "B");
    await click("#say-text");
    await press("ab");
    await enter(8);
    await press("cd");
    assert.deepEqual([await said(), (await sayBox())[0]], [[], "ab\ncd"], "Shift and Enter make a new line");
    // Enter that only ends the choice of a character. WebKit says so with a number, when that has ended already.
    await run(`for (const how of [{ isComposing: true }, { keyCode: 229 }]) $$("#say-text")[0].dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, ...how }))`);
    assert.deepEqual([await said(), (await sayBox())[0]], [[], "ab\ncd"]);
    await enter();
    assert.deepEqual([await said(), await sayBox()], [[["claude:A", "ab\ncd"]], ["", true, hint]], "Enter sends, and the box is empty");
    await enter();
    assert.equal((await said()).length, 1, "nothing is not a message");
    // Whatever stands there is given to the app as it is: that cleans it.
    await run(`const box = $$("#say-text")[0]; box.value = " a\\u001b[201~\\u0003\\t<b> \\n"; box.dispatchEvent(new Event("input", { bubbles: true }))`);
    await click("#say-send");
    assert.deepEqual((await said()).at(-1), ["claude:A", " a\u001b[201~\u0003\t<b> \n"]);
    assert.equal(await run(`return document.activeElement.id`), "say-text", "the next one can be typed at once");
    assert.deepEqual(await called("terminal_type"), [], "no key goes to the terminal by itself");
    await choose(1);
    await run(`await wait(50); $$("#say-text")[0].focus()`);
    await press("x");
    await enter();
    assert.deepEqual((await said()).at(-1), ["claude:B", "x"]);
  });

  await scene("the box says why nobody can type in it", async () => {
    await run(`paths.gemini = "/h/bin/gemini"; openedByApp(1); push({ id: "O", terminal: 1, ...asks("t", "Bash", "ls") }, { id: "G", tool: "gemini" }, { id: "S", status: "blocked", pid: null, job: "s" })`);
    await choose(0);
    assert.deepEqual([await sayBox(), await run(`return $$("#say-send")[0].disabled`)], [["", false, ask], true]);
    assert.deepEqual(await run(`const box = $$("#say-text")[0], grey = document.body.appendChild(document.createElement("p")); grey.className = "small";
      const same = getComputedStyle(box, "::placeholder").color === getComputedStyle(grey).color; grey.remove(); return [getComputedStyle(box).opacity, same]`), ["1", true], "what stands in the closed box can be read like all other small words");
    for (const other of [1, 2]) {
      await choose(other);
      assert.equal(await sayBox(), null, "it cannot be moved here");
    }
    await run(`push({ id: "A", terminal: 1 })`);
    await choose(0);
    await terminalHasKeys();
    await run(`$$("#say-text")[0].focus()`);
    await press("half");
    await run(`push({ id: "A", terminal: 1, ...asks("t", "Bash", "ls") })`);
    assert.deepEqual(await sayBox(), ["half", false, ask]);
    await press("y");
    await enter();
    assert.deepEqual([await said(), await called("terminal_type")], [[], []], "a key that was meant for the box answers nothing");
    assert.deepEqual(await run(`push({ id: "A", terminal: 1 }); return [$$("#say-text")[0].disabled, document.activeElement.id]`), [false, "say-text"], "the box has the keys again at once");
    await press("!");
    assert.deepEqual(await sayBox(), ["half!", true, hint], "the user goes on where the question came");
    await run(`on["terminal-ended"]({ payload: 1 }); push()`);
    assert.equal(await sayBox(), null, "nobody is there any more");
  });

  /** What the app was asked to open. */
  const opened = async () => (await called("open_here")).map(({ what }) => what);
  /** What the page says went wrong with the agent on the screen. */
  const sideError = () => run(`return $$("#side-error")[0].textContent`);

  await scene("a message to an agent in another terminal is typed like any other, and Send asks before it moves the agent here with it", async () => {
    await run(`push({ id: "O", status: "busy" }, { id: "P" })`);
    await choose(0);
    assert.deepEqual([await sayBox(), await run(`return [$$("#say-send")[0].disabled, $$("#say-text")[0].placeholder]`)], [["", true, away], [true, "Message to O"]]);
    await click("#say-text");
    await press("go on");
    assert.deepEqual([await sayBox(), await run(`return $$("#say-send")[0].disabled`)], [["go on", true, away], false]);
    await choose(1);
    assert.deepEqual(await sayBox(), ["", true, away], "each has its own draft");
    await choose(0);
    assert.equal((await sayBox())[0], "go on");
    await click("#say-text");
    await enter();
    assert.deepEqual(await question("Move “O” here and send?"), ["It is ended in its own window first, and the same conversation goes on here with your message. A step in progress is cut off.", "Move and send"]);
    await decide(false);
    assert.deepEqual([await sayBox(), await opened(), await run(`return document.activeElement.id`)], [["go on", true, away], [], "say-text"], "after Cancel everything is as it was");
    // With the button this time.
    await run(`replies.open_here = () => new Promise((done) => { window.finish = () => done(++made); })`);
    await click("#say-send");
    await question("Move “O” here and send?");
    await decide(true);
    await shows(opened, [{ continue: { key: "claude:O", account: null, shown: "", first: "go on" } }]);
    assert.deepEqual(await sayBox(), ["go on", false, "Reading…"], "it stays in sight until the agent is here");
    await run(`finish()`);
    await shows(sayBox, ["", false, "Reading…"], "the app has it now");
    await run(`push({ id: "O", terminal: 1 }, { id: "P" })`);
    await shows(sayBox, ["", true, hint]);
    await shows(() => run(`return document.activeElement.id`), "say-text", "the user goes on in the box, and not on the line where the app types");
    assert.deepEqual(await said(), [], "the app sends it itself, once the agent waits");
    await strike("ArrowUp", 38);
    assert.equal((await sayBox())[0], "go on", "like the last message of every other");
    // It could not be typed after all.
    await run(`const box = $$("#say-text")[0]; box.value = ""; box.dispatchEvent(new Event("input", { bubbles: true })); on["first-unsent"]({ payload: { key: "claude:O", id: 1, why: "asking", text: "go on" } })`);
    await shows(async () => (await sayBox())[0], "go on", "it is not lost");
  });

  await scene("a message stays in the box when its agent cannot come here, and can be copied when that has ended", async () => {
    await run(`push({ id: "O" })`);
    await choose(0);
    await click("#say-text");
    await press("go on");
    const sends = async () => { await click("#say-text"); await enter(); await question("Move “O” here and send?"); };
    for (const [why, words] of [["stillRunning", /still running/], ["tooLong", /at most 20,000 characters/], ["failed", /did not work/]]) {
      await run(`replies.open_here = () => Promise.reject("${why}")`);
      await sends();
      await decide(true);
      await until(async () => assert.match(await sideError(), words));
      assert.deepEqual(await sayBox(), ["go on", true, away], why);
    }
    // It begins to ask something while the user reads the question: that is theirs to answer first.
    await run(`calls.length = 0`);
    await sends();
    await run(`push({ id: "O", ...asks("t", "Bash", "ls") })`);
    await decide(true);
    assert.deepEqual([await opened(), await sayBox()], [[], ["go on", true, ask]]);
    // It ends meanwhile.
    await run(`push({ id: "O" })`);
    await sends();
    await run(`push()`);
    await decide(true);
    assert.deepEqual([await opened(), await sayBox()], [[], null]);
    assert.deepEqual(await run(`return [$$("#unsent")[0].checkVisibility(), $$("#unsent-text")[0].value]`), [true, "go on"]);
  });

  await scene("while an agent in another terminal asks something, a message to it can be typed and not sent", async () => {
    await run(`push({ id: "O", ...asks("t", "Bash", "ls") })`);
    await choose(0);
    await click("#say-text");
    await press("half");
    await enter();
    assert.deepEqual([await sayBox(), await run(`return [$$("#say-send")[0].disabled, $$("dialog[open]").length]`), await opened()], [["half", true, ask], [true, 0], []]);
    await run(`push({ id: "O" })`);
    assert.deepEqual([await sayBox(), await run(`return $$("#say-send")[0].disabled`)], [["half", true, away], false]);
  });

  await scene("what was typed to an agent in another terminal comes along when it is moved here without that", async () => {
    await run(`push({ id: "O" })`);
    await choose(0);
    await click("#say-text");
    await press("half");
    await click("#side-here");
    await question("Move “O” here?");
    await decide(true);
    await shows(opened, [{ continue: { key: "claude:O", account: null, shown: "" } }], "nobody has sent it");
    await run(`push({ id: "O", terminal: 1 })`);
    await shows(sayBox, ["half", true, hint]);
  });

  await scene("an agent in the background gets a message without a question, as nothing ends for it", async () => {
    await run(`push({ id: "J", job: "j", kind: "background", status: "busy" })`);
    await choose(0);
    assert.deepEqual(await sayBox(), ["", true, "It runs in the background. Send opens it here with your message."]);
    await click("#say-text");
    await press("go on");
    await enter();
    await shows(opened, [{ continue: { key: "claude:J", account: null, shown: "", first: "go on" } }]);
    assert.equal(await run(`return $$("dialog[open]").length`), 0);
  });

  await scene("a message that was not sent is in the terminal or in the box, and the box says which", async () => {
    await inTerminals("A");
    await run(`replies.say = () => Promise.reject(window.why); why = "unsent"; $$("#say-text")[0].focus()`);
    const tries = async () => {
      await press("hi");
      await enter();
      return until(async () => { const now = await sayBox(); assert.notEqual(now[2], hint); return now; });
    };
    assert.deepEqual(await tries(), ["", true, unsent]);
    await press("x");
    assert.deepEqual(await sayBox(), ["x", true, hint], "it was read");
    await strike("Backspace", 8);
    const codes = [["asking", /asking a question/], ["inShell", /^You opened this terminal for yourself, so Bellboard types nothing in it/],["tooLong", /at most 20,000 characters/], ["oneLine", /one line/], ["gone", /no longer there/], ["notHere", /Move it here/],
      ["taken", /^Something else is already typed on the input line in the terminal\. Send it or clear it there first\.$/],
      ["noLine", /^The terminal does not show an input line right now, so nothing was typed\. Look at the terminal\.$/]];
    for (const [why, words] of codes) {
      await run(`why = "${why}"`);
      const [text, , note] = await tries();
      assert.deepEqual([text, words.test(note)], ["hi", true], `${why}: ${note}`);
      await run(`const box = $$("#say-text")[0]; box.value = ""; box.dispatchEvent(new Event("input", { bubbles: true }))`);
    }
    // The answer takes some time, and the user goes on.
    await run(`replies.say = () => new Promise((_, no) => { window.finish = () => no("asking"); })`);
    await press("one");
    await enter();
    await press("two");
    await run(`finish()`);
    await until(async () => assert.equal((await sayBox())[0], "one\ntwo", "nothing that was typed is lost"));
    // The user has pressed Enter in the terminal, so it is sent now.
    await run(`replies.say = () => Promise.reject("unsent")`);
    await enter();
    await until(async () => assert.equal((await sayBox())[2], unsent));
    await run(`push({ id: "A", terminal: 1, status: "busy" })`);
    assert.deepEqual(await sayBox(), ["", true, hint]);
  });

  await scene("each agent has its own draft, and the last message comes back", async () => {
    await inTerminals("A", "B");
    const type = async (text) => { await run(`await wait(50); $$("#say-text")[0].focus()`); await press(text); };
    await type("for A");
    await choose(1);
    assert.deepEqual(await sayBox(), ["", true, hint]);
    await type("for B");
    await choose(0);
    assert.equal((await sayBox())[0], "for A");
    await run(`push({ id: "A2", terminal: 1 }, { id: "B", terminal: 2 })`); // after /clear
    assert.equal((await sayBox())[0], "for A");
    await run(`$$("#say-text")[0].focus()`);
    await enter();
    assert.deepEqual(await said(), [["claude:A2", "for A"]]);
    await strike("ArrowUp", 38);
    await press("!");
    assert.equal((await sayBox())[0], "for A!", "and one can type on at its end");
    await strike("ArrowUp", 38);
    assert.equal((await sayBox())[0], "for A!", "only in an empty box");
    await choose(1);
    await run(`const box = $$("#say-text")[0]; box.value = ""; box.dispatchEvent(new Event("input", { bubbles: true })); box.focus()`);
    await strike("ArrowUp", 38);
    assert.equal((await sayBox())[0], "", "nothing was sent to this one");
  });

  await scene("the box grows to six rows, and the terminal makes room without a jump", async () => {
    await inTerminals("A");
    await run(`show(0, Array.from({ length: 300 }, (_, i) => "line " + i + "\\n").join("") + "end")`);
    await until(async () => assert.match(await run(`return screenText()`), /line 299end$/));
    const at = () => run(`await wait(100); const { term } = (await import("/term.js")).terminals.get(1), { baseY, viewportY } = term.buffer.active;
      return { box: $$("#say-text")[0].getBoundingClientRect().height, say: $$("#say")[0].getBoundingClientRect().height, rows: term.rows, up: baseY - viewportY, last: screenText().endsWith("line 299end"),
        over: $$("#terms")[0].getBoundingClientRect().bottom - $$("#say")[0].getBoundingClientRect().top, below: $$("#say")[0].getBoundingClientRect().bottom - innerHeight, slides: $$("#say-text")[0].scrollHeight > $$("#say-text")[0].clientHeight }`);
    const fill = (text) => run(`const box = $$("#say-text")[0]; box.value = ${JSON.stringify(text)}; box.dispatchEvent(new Event("input", { bubbles: true }))`);
    /** Once the terminal has made room and has drawn it: its end is in sight, and nothing covers it. */
    const settled = (check) => until(async () => {
      const early = await at();
      assert.ok(check(early), JSON.stringify(early));
      await atRest(1);
      const now = await at();
      assert.deepEqual([now.up, now.last, Math.round(now.over), Math.round(now.below)], [0, true, 0, 0], "the end of the terminal stays in sight");
      return now;
    });
    const one = await settled(() => true);
    await fill("a\nb\nc");
    const three = await settled((now) => now.rows < one.rows);
    await fill("a\nb\nc\nd\ne\nf");
    const six = await settled((now) => now.rows < three.rows);
    const line = (three.box - one.box) / 2;
    assert.ok(line > 14 && Math.abs(six.box - one.box - 5 * line) < 1, `${[one.box, three.box, six.box]}`);
    await fill("word ".repeat(2000));
    const many = await settled(() => true);
    assert.deepEqual([many.box, many.rows, many.slides, six.slides], [six.box, six.rows, true, false], "from there on it slides");
    assert.deepEqual((await called("terminal_size")).at(-1).rows, six.rows, "the tool knows its size");
    // While a message is on its way the app compares the screen of the terminal, so that keeps its size.
    await run(`window.answers = []; replies.say = () => new Promise((sent, not) => answers.push({ sent, not }))`);
    const kept = async (why) => {
      const now = await at();
      assert.deepEqual([now.box, now.rows, await called("terminal_size")], [six.box, six.rows, []], why);
    };
    await fill("a\nb\nc\nd\ne\nf");
    await settled((now) => now.rows === six.rows);
    await run(`$$("#say-text")[0].focus(); calls.length = 0`);
    await enter();
    assert.equal((await sayBox())[0], "", "the box is empty at once");
    await kept("until the app has answered");
    await run(`answers.shift().not("noLine")`);
    await until(async () => assert.equal((await sayBox())[0], "a\nb\nc\nd\ne\nf", "it comes back"));
    await kept("and then it needs the same room");
    await enter();
    await press("x");
    await kept("also when the user types on");
    await enter();
    await press("y");
    await enter(8);
    await press("z");
    await run(`answers.shift().sent()`);
    await kept("the second message is still on its way");
    await run(`answers.shift().sent(); delete replies.say`);
    const two = await settled((now) => now.rows > six.rows);
    assert.deepEqual([(await sayBox())[0], Math.round(two.box - one.box - line)], ["y\nz", 0], "it is as high as what it holds now");
    await run(`(await import("/term.js")).terminals.get(1).term.scrollLines(-100)`);
    await run(`$$("#say-text")[0].focus()`);
    await enter();
    await until(async () => assert.equal((await at()).rows, one.rows));
    await atRest(1);
    const after = await at();
    assert.deepEqual([after.box, after.say, after.up >= 95], [one.box, one.say, true], `who reads further up stays there: ${after.up}`);
    // Its line of words has always the same room.
    for (const width of [1280, 560]) for (const lang of ["en", "zh"]) {
      await resize(width);
      const heights = [];
      for (const what of [`{ id: "A", terminal: 1 }`, `{ id: "A", terminal: 1, ...asks("t", "Bash", "ls") }`]) heights.push(await run(`settings.lang = "${lang}"; push(${what}); return $$("#say")[0].getBoundingClientRect().height`));
      const before = await run(`push({ id: "A", terminal: 1 }); replies.say = () => Promise.reject("unsent"); const box = $$("#say-text")[0]; box.value = "x"; box.dispatchEvent(new Event("input", { bubbles: true })); const before = $$("#say-note")[0].textContent; $$("#say-send")[0].click(); return before`);
      const [cut, note] = await until(async () => {
        const now = await run(`const n = $$("#say-note")[0]; return [n.scrollHeight > n.clientHeight || n.scrollWidth > n.clientWidth, n.textContent]`);
        assert.notEqual(now[1], before, "the box says that it was not sent");
        return now;
      });
      heights.push(await run(`return $$("#say")[0].getBoundingClientRect().height`));
      assert.ok(note.length > 30 && !cut, `${width} ${lang}: ${note}`);
      assert.equal(new Set(heights).size, 1, `${width} ${lang}: ${heights}`);
      await run(`box = $$("#say-text")[0]; box.value = "x"; box.dispatchEvent(new Event("input", { bubbles: true })); box.value = ""; box.dispatchEvent(new Event("input", { bubbles: true }))`);
    }
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a terminal that comes up does not take the keys from the message box", async () => {
    await inTerminals("A", "B");
    // A terminal takes the keys in the next frame.
    await run(`$$("#say-text")[0].focus(); on["go-to"]({ payload: "claude:B" }); await new Promise(requestAnimationFrame)`);
    await press("b");
    assert.deepEqual([(await sayBox())[0], await called("terminal_type")], ["b", []]);
    const refused = `return [$$("#say-text")[0], $$(".xterm-helper-textarea")[0]].map((n) => !n.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })))`;
    assert.deepEqual(await run(refused), [false, true], "the menu with Paste is for the box");
  });

  await scene("the first message of a new agent", async () => {
    await run(`paths.gemini = "/h/bin/gemini"; push({ id: "A" }); $$("[data-new]")[0].click(); $$("#folder")[0].value = "/w/shop"`);
    const field = (tool) => run(`$$("#tools input").find((n) => n.value === "${tool}").click(); return $$("#first")[0].checkVisibility()`);
    assert.deepEqual([await field("codex"), await field("gemini"), await field("claude")], [true, false, true], "only for tools that say when they wait");
    assert.equal(await run(`$$("#outside")[0].click(); return $$("#first")[0].checkVisibility()`), false, "nor in another terminal app");
    await run(`$$("#outside")[0].click(); $$("#first")[0].value = "fix it\\nplease "; replies.open_here = () => Promise.reject("noFolder"); $$("#new-start")[0].click()`);
    await until(async () => assert.match(await run(`return $$("#new-error")[0].textContent`), /was not found/));
    assert.equal(await run(`return $$("#first")[0].value`), "fix it\nplease ", "it can be tried again");
    await run(`replies.open_here = async () => ++made; $$("#new-start")[0].click()`);
    await until(async () => assert.deepEqual((await called("open_here")).at(-1).what.new.first, "fix it\nplease "));
    await run(`push({ id: "N", terminal: 1 })`);
    await until(async () => assert.deepEqual(await sayBox(), ["", true, hint]));
    // It could not be typed: the user has it back, and not what they have sent since.
    await run(`$$("#say-text")[0].focus()`);
    await press("other");
    await enter();
    await run(`on["first-unsent"]({ payload: { key: "claude:N", id: 1, why: "notIdle", text: "fix it\\nplease " } })`);
    const [text, , note] = await sayBox();
    assert.deepEqual([text, /first message was not sent.*busy/i.test(note)], ["fix it\nplease ", true], note);
    // The next one has none, and the user looks at something else when the news comes.
    await run(`$$("[data-new]")[0].click()`);
    assert.equal(await run(`return $$("#first")[0].value`), "");
    await run(`$$("#new-start")[0].click()`);
    await until(async () => assert.equal((await called("open_here")).at(-1).what.new.first, null));
    await run(`push({ id: "N", terminal: 1 }, { id: "M", terminal: 2 })`);
    await until(async () => assert.deepEqual(await sayBox(), ["", true, hint], "the new one is on the screen"));
    await run(`on["first-unsent"]({ payload: { key: "claude:N", id: 1, why: "unsent", text: "fix it\\nplease " } })`);
    assert.deepEqual([await run(`return $$("#notice")[0].checkVisibility() && $$("#notice")[0].textContent`), (await sayBox())[2]], [`N: ${unsent}`, hint]);
    await choose(0);
    assert.deepEqual(await run(`return [$$("#notice")[0].hidden, $$("#side-error")[0].textContent]`), [true, ""]);
    assert.equal((await sayBox())[2], unsent, "said once, where one can do something about it");
    // One that the app has started from the line. This page has never seen its message, and may be a newer one.
    await run(`openedByApp(7); push({ id: "L", terminal: 7 }); await till(() => $$(".row .name").length === 1); $$(".row .name")[0].click()`);
    await until(async () => assert.deepEqual(await sayBox(), ["", true, hint]));
    await run(`on["first-unsent"]({ payload: { key: "claude:L", id: 7, why: "asking", text: "from the line" } })`);
    await until(async () => assert.equal((await sayBox())[0], "from the line", "it is not lost"));
  });

  await scene("a first message that was cancelled is what the user sees first when the dialog opens again", async () => {
    await resize(1000, 460);
    await run(`push({ id: "A" }); $$("[data-new]")[0].click(); $$("#folder")[0].value = "/w/shop"; $$("#first")[0].focus()`);
    await press("go on");
    await click("#new-cancel");
    /** The field, whether it is in sight above the foot of the dialog, and what has the keys. */
    const opens = () => run(`$$("[data-new]")[0].click(); await framed(); const node = $$("#first")[0], { x, y, width, height } = node.getBoundingClientRect();
      return [node.value, y + height <= $$("#new-foot")[0].getBoundingClientRect().top && node.contains(document.elementFromPoint(x + width / 2, y + 8)), document.activeElement.id]`);
    assert.deepEqual(await opens(), ["go on", true, "first"], "it goes with the next agent, whatever that is for");
    await pressEnter();
    assert.deepEqual([await run(`return [$$("#new")[0].open, $$("#first")[0].value]`), await called("open_here")], [[true, "go on\n"], []], "Enter there starts nothing");
    // Where the agent gets none, there is nothing to see.
    await run(`$$("#outside")[0].click(); $$("#new-cancel")[0].click()`);
    assert.equal((await opens())[2], "folder");
    await run(`$$("#outside")[0].click(); $$("#first")[0].value = " "; $$("#new-cancel")[0].click()`);
    assert.equal((await opens())[2], "folder", "that is no message");
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a first message whose agent has ended stands under its terminal, where it can be copied", async () => {
    const kept = () => run(`const node = $$("#unsent")[0], text = $$("#unsent-text")[0]; return node?.checkVisibility() ? [node.querySelector("label").textContent, text.value, text.readOnly] : null`);
    const notice = () => run(`return $$("#notice")[0].checkVisibility() ? $$("#notice")[0].textContent : ""`);
    const words = "This message was not sent. You can copy it here.";
    // It has ended before the page knows the number of its terminal.
    await run(`push({ id: "A" }); window.ends = (id, text) => { on["first-unsent"]({ payload: { key: null, id, why: "ended", text } }); on["terminal-ended"]({ payload: id }); };
      replies.open_here = async () => { ends(made + 1, "fix it\\nplease"); return ++made; };
      $$("[data-new]")[0].click(); $$("#tools input").find((n) => n.value === "claude").click(); $$("#folder")[0].value = "/w/shop"; $$("#first")[0].value = "fix it\\nplease"; $$("#new-start")[0].click()`);
    await shows(kept, [words, "fix it\nplease", true]);
    assert.deepEqual([await sayBox(), await notice()], [null, ""], "nobody is there to send it to");
    assert.equal(await run(`return $$("#unsent-text")[0].dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }))`), true, "the menu with Copy is there");
    // One that the app has started from the line, while the user looks at that.
    await run(`openedByApp(7); ends(7, "from the line")`);
    await shows(notice, "shop: The first message was not sent. Its tool had ended before that.");
    assert.equal((await kept())[1], "fix it\nplease");
    const last = () => run(`$$("#side-tabs [role=tab]").at(-1).click()`);
    await last();
    await shows(async () => [await kept(), await notice()], [[words, "from the line", true], ""]);
    await run(`openedByApp(8); on["terminal-ended"]({ payload: 8 })`);
    await last();
    await shows(kept, null, "nothing is left of this one");
    await run(`$$("#side-tabs [role=tab]")[0].click(); settings.lang = "zh"; push({ id: "A" })`);
    await shows(kept, ["這則訊息沒有送出，你可以在這裏複製。", "fix it\nplease", true]);
  });

  const space = async () => { for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key: " ", code: "Space", text: type === "keyDown" ? " " : undefined, windowsVirtualKeyCode: 32 }); };
  /** `team`: three subagents, of which one runs and one belongs to a workflow. `talks`: whose conversation the
   *  page has asked for. The answer says whose it is. */
  const team = `window.talks = [];
    replies.talk = async (asked) => { talks.push(asked); const stamp = [7, asked.sub ? 2 : 1]; return String(asked.seen) === String(stamp) ? null : [stamp, [{ who: "you", text: "to " + (asked.sub ?? asked.key), at: 1 }]]; };
    window.sub = (id, state, more) => ({ id, type: "general-purpose", description: "", model: "inherit", state, lastAt: Date.now() - 130000, doing: state === "running" ? { text: "Read /w/shop/src/a.ts", at: 1 } : null, ...more });
    window.team = [sub("x1", "running", { description: "Look for the bug", model: "sonnet" }), sub("x2", "quiet", { description: "Write the test" }), sub("run1/w1", "finished")];
    window.withSubs = (id, terminal, list = team, subagentTotal = list.length) => ({ id, terminal, subagents: list, subagentTotal, subagentRunning: list.filter((a) => a.state === "running").length });`;
  /** The line of the subagents beside the terminal, whether its list is open, and how many are in it. */
  const strip = () => run(`const line = $$("#side-subs-line")[0]; return line.checkVisibility() ? [line.textContent, line.getAttribute("aria-expanded"), $$("#side-subs-list .pick").filter((n) => n.checkVisibility()).length] : null`);
  /** What stands under that line: the conversation (that of the subagent, if one is open), whose it is, and whether the
   *  terminal and the message box are there. */
  const under = () => run(`const seen = (what) => $$(what)[0].checkVisibility(), talk = seen("#sub-talk") ? "#sub-talk" : "#talk"; return [seen(talk) && $$(talk)[0].textContent, seen("#side-sub") && $$("#side-sub b, #side-sub .state").map((n) => n.textContent).join(), seen("#terms"), seen("#say")]`);
  const focused = () => run(`await new Promise(requestAnimationFrame); await wait(50); const has = document.activeElement; return has.closest(".term") ? "terminal" : has.dataset.key ?? has.id`);
  const line = "3 subagents, 1 running";

  await scene("the subagents of an agent are one line above its terminal, and a click opens their list", async () => {
    await run(`${team} openedByApp(1); openedByApp(2); push(withSubs("A", 1), { id: "B", terminal: 2 })`);
    await choose(0);
    const at = () => run(`const box = (what) => $$(what)[0].getBoundingClientRect(), list = $$("#side-subs-list")[0];
      return { strip: box("#side-subs").height, line: box("#side-subs-line").height, gap: Math.round(box("#terms").top - box("#side-subs").bottom), terms: box("#terms").height, side: box("#side").height, slides: list.scrollHeight > list.clientHeight }`);
    assert.deepEqual(await strip(), [line, "false", 0]);
    const closed = await at();
    assert.ok(closed.gap === 0 && closed.strip - closed.line <= 1, `one line, right above the terminal: ${JSON.stringify(closed)}`);
    const [before] = await until(async () => { const sizes = await called("terminal_size"); assert.equal(sizes.length, 1); return sizes; });
    await run(`calls.length = 0`);
    await click("#side-subs-line");
    assert.deepEqual(await strip(), [line, "true", 3]);
    const rows = () => run(`return $$("#side-subs-list .pick").map((n) => [".name", ".state", ".model", ".ago", ".doing"].map((what) => { const part = n.querySelector(what); return part.checkVisibility() ? part.textContent : null; }))`);
    assert.deepEqual(await rows(), [["Look for the bug", "Running", "general-purpose · sonnet", "2 min ago", "Read src/a.ts"], ["Write the test", "Quiet", "general-purpose", "2 min ago", null], ["general-purpose", "Finished", "", "2 min ago", null]]);
    assert.deepEqual(await run(`return [".name", ".model"].map((what) => $$("#side-subs-list .pick")[0].querySelector(what).title)`), ["Look for the bug", "general-purpose · sonnet"], "in full, where it is cut");
    const [after] = await until(async () => { const sizes = await called("terminal_size"); assert.equal(sizes.length, 1); return sizes; });
    assert.ok(after.rows < before.rows && after.cols === before.cols, "the terminal fits again");
    const opened = await at();
    assert.ok(opened.strip <= opened.side / 3 && opened.gap === 0 && !opened.slides, JSON.stringify(opened));

    // One ends and many begin. The tool in the terminal must hear nothing of that.
    await run(`calls.length = 0; push(withSubs("A", 1, [...Array.from({ length: 19 }, (_, i) => sub("y" + i, "running")), team[2]], 30), { id: "B", terminal: 2 })`);
    assert.deepEqual([await strip(), await run(`return $$("#side-subs-list .more")[0].textContent`)], [["30 subagents, 19 running", "true", 20], "10 more not shown"]);
    const more = await at();
    assert.deepEqual([more.strip, more.terms, more.slides, await called("terminal_size")], [opened.strip, opened.terms, true, []], "the list slides, and the terminal keeps its place");
    await run(`push(withSubs("A", 1, [team[2]]), { id: "B", terminal: 2 })`);
    assert.deepEqual([(await strip())[1], (await at()).terms, await called("terminal_size")], ["true", opened.terms, []], "also when most of them are gone");

    // Each agent has its own choice, and it is still there when the user comes back.
    await run(`window.many = () => push(withSubs("A", 1, Array.from({ length: 20 }, (_, i) => sub("y" + i, "running"))), { id: "B", terminal: 2 }, withSubs("C")); many()`);
    await choose(1);
    assert.equal(await strip(), null, "it has none");
    await choose(2);
    assert.equal((await strip())[1], "false");
    await choose(0);
    assert.equal((await strip())[1], "true");
    // In a small window the terminal keeps its rows, and the message box its place, before the list gets any.
    const kept = () => run(`const box = (what) => $$(what)[0].getBoundingClientRect(), text = box("#say-text"), shown = $$(".term").find((n) => n.checkVisibility()).querySelector(".xterm-screen").getBoundingClientRect();
      return { rows: Math.round((box("#terms").bottom - shown.bottom) * 10) / 10, box: document.elementFromPoint(text.x + text.width / 2, text.y + text.height / 2).id, below: Math.round(box("#say").bottom - innerHeight) }`);
    for (const [width, height, draft] of [[1280, 820], [560, 420], [560, 480, true], [560, 520, true], [560, 600, true], [560, 420, true], [1280, 820]]) {
      await resize(width, height);
      await run(`const text = $$("#say-text")[0]; text.value = ${draft ? `"1\\n2\\n3\\n4\\n5\\n6"` : `""`}; text.dispatchEvent(new Event("input", { bubbles: true }))`);
      await until(async () => {
        const now = { ...await at(), ...await kept() };
        const what = `${width}x${height}${draft ? " with a long draft" : ""}: ${JSON.stringify(now)}`;
        assert.ok(now.strip <= now.side / 3 + 0.5 && now.slides, `at most a third, ${what}`);
        assert.deepEqual([now.box, now.below], ["say-text", 0], `the message box can be clicked, ${what}`);
        // With six lines in the smallest window there is no room for five rows, also when the list is closed.
        if (!draft || height > 420) assert.ok(now.rows >= 0, `the terminal has room for its rows, ${what}`);
        assert.ok(now.strip >= now.line && (draft || now.strip > now.line + 20), `the line stays, and without a draft some of the list too, ${what}`);
      });
    }
    await run(`const text = $$("#say-text")[0]; text.value = ""; text.dispatchEvent(new Event("input", { bubbles: true }))`);
    await send("Emulation.clearDeviceMetricsOverride");
    for (const [key, expected] of [[enter, "false"], [space, "true"], [enter, "false"]]) {
      await run(`$$("#side-subs-line")[0].focus()`);
      await key();
      await shows(async () => (await strip())[1], expected, "with the keyboard");
    }
    assert.deepEqual((await run(`return talks`)).filter((asked) => asked.sub), [], "nothing about a subagent was read for all this");
  });

  await scene("a list that was opened with one subagent has room for more, and says when there are more than it shows", async () => {
    await run(`${team} openedByApp(1); window.some = (n) => push(withSubs("A", 1, Array.from({ length: n }, (_, i) => sub("y" + i, "running", { description: "Task " + i })))); some(1)`);
    await choose(0);
    await until(async () => assert.equal((await called("terminal_size")).length, 1));
    await run(`calls.length = 0`);
    await click("#side-subs-line");
    await until(async () => assert.equal((await called("terminal_size")).length, 1, "one new size for one click"));
    const list = () => run(`const list = $$("#side-subs-list")[0], end = list.getBoundingClientRect().bottom, rows = $$("#side-subs-list .pick");
      return { strip: $$("#side-subs")[0].getBoundingClientRect().height, terms: $$("#terms")[0].getBoundingClientRect().height, whole: rows.filter((n) => n.getBoundingClientRect().bottom <= end).length,
        slides: list.scrollHeight > list.clientHeight, bar: list.offsetWidth - list.clientWidth, own: getComputedStyle(list, "::-webkit-scrollbar").width }`);
    const one = await list();
    assert.deepEqual([one.whole, one.slides, one.bar], [1, false, 0]);
    await run(`calls.length = 0; some(12)`);
    const twelve = await list();
    assert.deepEqual([twelve.strip, twelve.terms, twelve.slides, await called("terminal_size")], [one.strip, one.terms, true, []], "the terminal hears nothing of it");
    assert.ok(twelve.whole >= 2, `more than the one that was there: ${JSON.stringify(twelve)}`);
    // A system that hides its scroll bars does not hide one that has a look of its own.
    assert.ok(twelve.bar > 0 && twelve.own === `${twelve.bar}px`, `there is more, and one can see that: ${JSON.stringify(twelve)}`);
    // Closed and open again it takes what it needs by now.
    await click("#side-subs-line");
    await click("#side-subs-line");
    const again = await list();
    assert.ok(again.strip > twelve.strip && again.whole > twelve.whole, JSON.stringify(again));
  });

  await scene("the keyboard keeps its place in the list when a subagent finishes", async () => {
    await run(`${team} openedByApp(1); const [a, b, c] = ["a", "b", "c"].map((id) => sub(id, "running", { description: id })); window.crew = [a, b, c]; push(withSubs("A", 1, crew))`);
    await choose(0);
    await until(async () => assert.equal(await focused(), "terminal"));
    await click("#side-subs-line");
    await run(`$$("#side-subs-list .pick")[1].focus()`);
    assert.equal(await focused(), "sub:b");
    // Those that run stand first, so the first one goes to the end.
    await run(`push(withSubs("A", 1, [crew[1], crew[2], { ...crew[0], state: "finished" }]))`);
    assert.deepEqual([await run(`return $$("#side-subs-list .pick").map((n) => n.dataset.key)`), await focused()], [["sub:b", "sub:c", "sub:a"], "sub:b"]);
    await run(`push(withSubs("A", 1, [crew[2], { ...crew[0], state: "finished" }, { ...crew[1], state: "finished" }]))`);
    assert.equal(await focused(), "sub:b", "also when it is the one that moves");
    await enter();
    await until(async () => assert.equal((await under())[0], "to b"));
    await run(`$$("#say-text")[0].focus(); push(withSubs("A", 1, crew))`);
    assert.equal(await focused(), "say-text", "and nothing takes the keys from where they are");
  });

  await scene("a click on a subagent opens its conversation beside the terminal of its agent, which goes on, and can be closed again", async () => {
    await run(`${team} openedByApp(1); openedByApp(2); show(0, "one"); push(withSubs("A", 1), { id: "B", terminal: 2 })`);
    await choose(0);
    await moved(["attach 1"]);
    await run(`await wait(50); $$("#say-text")[0].focus()`);
    await press("half");
    await click("#side-subs-line");
    /** Where the board, the agent and the subagent are, from the left: each with whether it can be seen, and how wide it is. */
    const columns = () => run(`return [".left", "#side-main", "#side-sub"].map((what) => { const { left, right } = $$(what)[0].getBoundingClientRect(); return [Math.round(left), Math.round(right)]; })`);
    for (const width of [1280, 1900]) {
      await resize(width);
      await click("#side-subs-list .pick:nth-child(2)");
      await until(async () => assert.deepEqual(await under(), ["to x2", "Write the test,Quiet", true, true], `${width}`));
      const [board, agent, sub] = await columns();
      assert.equal(board[1] > 0, width > 1280, "where there is no room for all three the board gives its own");
      assert.ok(agent[0] >= board[1] && sub[0] >= agent[1] && sub[1] === width, JSON.stringify([board, agent, sub]));
      assert.ok(agent[1] - agent[0] >= 500 && sub[1] - sub[0] >= 380, `both are wide enough to read: ${JSON.stringify([agent, sub])}`);
      await run(`show(0, " and ${width}")`);
      await shows(() => run(`return screenText().endsWith("and ${width}")`), true);
      assert.deepEqual([await focused(), await sayBox()], ["sub:x2", ["half", true, hint]], "nothing is lost of what was typed");
      // The terminal is as wide as its place now, and is typed to as ever.
      await shows(() => run(`const [its, place] = [".xterm-screen", ".term"].map((what) => $$(what).find((n) => n.checkVisibility()).getBoundingClientRect()); return its.right <= place.right && place.right - its.right < 40`), true);
      await moved([], "the page has never left the terminal");
      await run(`$$(".term").find((n) => n.checkVisibility()).querySelector("textarea").focus()`);
      await press("y");
      await shows(() => called("terminal_type"), [{ id: 1, text: "y" }]);
      await click("#side-subs-list .pick:nth-child(3)");
      await until(async () => assert.deepEqual(await under(), ["to run1/w1", "general-purpose,Finished", true, true], "another one takes its place"));
      await click(width > 1280 ? "#side-subs-list .pick:nth-child(3)" : "#side-back");
      await until(async () => assert.deepEqual([(await under()).slice(1), await focused()], [[false, true, true], "sub:run1/w1"], "its row closes it too"));
      assert.ok((await columns())[0][1] > 0, "the board is there again");
    }
    await moved([], "nor when it was closed");
    await click("#side-subs-list .pick:nth-child(1)");
    await until(async () => assert.equal((await under())[0], "to x1"));
    await run(`$$("#side-tabs [role=tab]")[1].click()`);
    await until(async () => assert.deepEqual([(await under()).slice(1), (await columns())[0][1] > 0], [[false, true, true], true], "it goes with its agent"));
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("in a narrow window a subagent is in front of its agent, and closing it leads to where the user was", async () => {
    await resize(640);
    await run(`${team} openedByApp(1); push(withSubs("A", 1))`);
    await choose(0);
    await moved(["attach 1"]);
    await run(`await wait(50); $$("#say-text")[0].focus()`);
    await press("half");
    await click("#side-subs-line");
    await click("#side-subs-list .pick:nth-child(2)");
    await until(async () => assert.deepEqual(await under(), ["to x2", "Write the test,Quiet", false, false]));
    assert.deepEqual([await focused(), await run(`return $$("#side-back")[0].title`), await run(`return $$("#side-name")[0].textContent`)], ["side-back", "Close the conversation of this subagent", "A"]);
    assert.deepEqual(await run(`return $$("#side-subs-list .pick").map((n) => n.getAttribute("aria-current"))`), [null, "true", null]);
    await moved(["detach 1"], "a terminal that nobody sees costs nothing");
    assert.deepEqual(await run(`return talks[0]`), { key: "claude:A", seen: null, sub: "x2" });
    await run(`talks.length = 0; beat()`);
    await until(async () => assert.deepEqual(await run(`return talks[0]`), { key: "claude:A", seen: [7, 2], sub: "x2" }, "only what was added is read"));
    await run(`push(withSubs("A", 1, [team[0], { ...team[1], state: "running" }]))`);
    assert.equal((await under())[1], "Write the test,Running", "its state goes on");
    await run(`push(withSubs("A", 1))`);

    await click("#side-subs-list .pick:nth-child(3)");
    await until(async () => assert.deepEqual(await under(), ["to run1/w1", "general-purpose,Finished", false, false], "one of a workflow is asked for with its run"));
    await moved([], "from one to the other the terminal is left alone");
    assert.equal(await focused(), "side-back");
    await enter();
    assert.deepEqual([(await under()).slice(1), await focused(), await sayBox()], [[false, true, true], "sub:run1/w1", ["half", true, hint]], "the row has the keys again, and the draft is there");
    await moved(["attach 1"]);
    await space();
    await until(async () => assert.deepEqual([(await under())[0], await focused()], ["to run1/w1", "side-back"]));
    await moved(["detach 1"]);
    // Its row can be gone by then.
    await run(`push(withSubs("A", 1, [team[0]]))`);
    assert.equal((await under())[1], "general-purpose,", "nobody knows its state any more");
    await space();
    assert.equal(await focused(), "side-subs-line");
    await moved(["attach 1"]);
    assert.deepEqual(await called("terminal_type"), [], "no key of all these went to the agent");
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("an agent outside of this window has its subagents above its conversation", async () => {
    await run(`${team} push(withSubs("O"))`);
    await choose(0);
    await until(async () => assert.deepEqual(await under(), ["to claude:O", false, false, true]));
    assert.deepEqual(await strip(), [line, "false", 0]);
    await click("#side-subs-line");
    await click("#side-subs-list .pick");
    await until(async () => assert.deepEqual(await under(), ["to x1", "Look for the bug,Running", false, true]));
    assert.equal(await run(`return $$("#talk")[0].checkVisibility() && $$("#talk")[0].textContent`), "to claude:O", "beside that of its agent");
    await run(`talks.length = 0`);
    await click("#side-back");
    assert.deepEqual(await under(), ["to claude:O", false, false, true], "it is there at once");
    await until(async () => assert.deepEqual(await run(`return talks[0]`), { key: "claude:O", seen: [7, 1], sub: null }, "and is read again only when something was added"));
    // An answer that comes late is not taken for the conversation that is shown by then.
    await run(`const answer = replies.talk; window.late = new Map(); replies.talk = (asked) => new Promise((done) => late.set(asked.sub, async () => done(await answer(asked))))`);
    await click("#side-subs-list .pick:nth-child(1)");
    await until(async () => assert.equal(await run(`return late.has("x1")`), true));
    await click("#side-subs-list .pick:nth-child(2)");
    await run(`replies.talk = async ({ sub }) => [[8, 8], [{ who: "agent", text: "now " + sub, at: 1 }]]; late.get("x1")()`);
    await until(async () => assert.equal((await under())[0], "now x2"));
    assert.deepEqual(await attachings(), []);
    // It ends while one of its subagents is read.
    await run(`push()`);
    assert.deepEqual([(await under()).slice(0, 2), await run(`return $$("#side-name")[0].textContent`)], [["now x2", "Write the test,"], "Ended"], "what it said can still be read");
  });

  await scene("closing a subagent leads to the place in the conversation where the user was reading", async () => {
    await run(`${team} replies.talk = async ({ key, sub, seen }) => (seen ? null : [[1, 1], Array.from({ length: 80 }, (_, i) => ({ who: "agent", text: (sub ?? key) + " " + i, at: i }))]); push(withSubs("O"))`);
    await choose(0);
    const read = (what = "#talk") => run(`await new Promise(requestAnimationFrame); const box = $$("${what}")[0]; return { top: Math.round(box.scrollTop), left: Math.round(box.scrollHeight - box.clientHeight - box.scrollTop), first: box.firstElementChild?.textContent }`);
    await until(async () => assert.equal((await read()).first, "claude:O 0"));
    await click("#side-subs-line");
    const thereAndBack = async () => {
      await click("#side-subs-list .pick");
      await until(async () => { const { first, left } = await read("#sub-talk"); assert.deepEqual([first, left], ["x1 0", 0], "a subagent's begins at its end"); });
      await click("#side-back");
      return read();
    };
    await run(`$$("#talk")[0].scrollTop = $$("#talk .turn")[20].offsetTop - $$("#talk")[0].offsetTop`);
    const before = await read();
    assert.ok(before.top > 0 && before.left > 0);
    assert.deepEqual(await thereAndBack(), before);
    await run(`$$("#talk")[0].scrollTop = 1e6`);
    assert.equal((await thereAndBack()).left, 0, "one who was at the end is there again");
    // Where the subagent was in front, and the agent out of sight.
    await resize(640);
    await run(`$$("#talk")[0].scrollTop = 400`);
    assert.equal((await thereAndBack()).top, 400);
    // Who has read on beside it stays where they are then.
    await resize(1280);
    await click("#side-subs-list .pick");
    await run(`$$("#talk")[0].scrollTop = 200`);
    await click("#side-back");
    assert.equal((await read()).top, 200);
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("that there is no conversation is said once it is known, not while the answer is on its way", async () => {
    await run(`${team} window.late = []; replies.talk = (asked) => new Promise((done) => late.push([asked.sub ?? asked.key, done])); push(withSubs("O"))`);
    const nothing = "No conversation to show yet";
    const text = async () => (await under())[0];
    const answer = async (who, what) => {
      await until(async () => assert.equal(await run(`return late.at(-1)?.[0]`), who));
      await run(`late.pop()[1](${what}); await wait(0)`);
    };
    await choose(0);
    assert.equal(await text(), "");
    await answer("claude:O", `[[1, 0], []]`);
    assert.equal(await text(), nothing);
    await click("#side-subs-line");
    for (const [i, who, what] of [[1, "x1", `null`], [2, "x2", `[[1, 0], []]`]]) {
      await click(`#side-subs-list .pick:nth-child(${i})`);
      assert.equal(await text(), "", "no word that is gone a moment later");
      await answer(who, what);
      assert.equal(await text(), nothing, "without waiting for the next news");
    }
  });

  /** What stands in the conversation at these places, as text. */
  const texts = (what) => run(`return $$(${JSON.stringify(what)}).map((n) => n.textContent)`);

  await scene("what an agent said has its headings, lists, table and code, and none of the marks that it wrote them with", async () => {
    const text = ["## Plan **B**", "", "It has `two` parts, *both* small:", "", "- one", "  - under one", "- [x] done", "", "| What | Score |", "|---|--:|", "| **Valid** | +7 |", "| Spam | −10 |", "",
      "```sh", "ls **", "```", "See [the notes](https://example.com/notes)."].join("\n");
    await run(`replies.talk = async ({ seen }) => (seen ? null : [[1, 1], [{ who: "you", text: "## as I wrote it, **every** mark", at: 1 }, { who: "agent", text: ${JSON.stringify(text)}, at: 2 }]]); push({ id: "O" })`);
    await choose(0);
    await shows(() => texts("#talk .agent h4"), ["Plan B"]);
    assert.deepEqual(await texts("#talk .agent :is(h4 strong, p code, p em)"), ["B", "two", "both"]);
    assert.deepEqual(await texts("#talk .agent li"), ["oneunder one", "under one", "done"]);
    assert.deepEqual(await run(`return $$("#talk .agent li input").map((box) => [box.type, box.checked, box.disabled])`), [["checkbox", true, true]]);
    assert.deepEqual(await texts("#talk .agent :is(th, td)"), ["What", "Score", "Valid", "+7", "Spam", "−10"]);
    assert.deepEqual(await run(`return $$("#talk .agent td").map((cell) => getComputedStyle(cell).textAlign)`), ["left", "right", "left", "right"]);
    assert.deepEqual(await run(`return $$("#talk .agent .code").map((code) => [code.dataset.lang, code.firstElementChild.textContent])`), [["sh", "ls **"]]);
    assert.deepEqual(await texts("#talk .agent :is(.link, .url)"), ["the notes", "(https://example.com/notes)"]);
    assert.equal(await run(`return $$("#talk a, #talk [href]").length`), 0, "where a link leads is read, and nothing is followed");
    assert.equal(await run(`const all = $$("#talk .agent")[0].cloneNode(true); all.querySelectorAll("pre").forEach((code) => code.remove()); return /[*|#\`]|\\]\\(/.test(all.textContent)`), false, "no mark is left");
    assert.deepEqual(await texts("#talk .you p"), ["## as I wrote it, **every** mark"], "what the user wrote stays as it was written");
  });

  await scene("a table that is too wide moves by itself, and the conversation never moves sideways", async () => {
    const wide = Array.from({ length: 14 }, (_, i) => `column${i}`).join(" | ");
    await run(`replies.talk = async ({ seen }) => (seen ? null : [[1, 1], [{ who: "agent", text: ${JSON.stringify(`| ${wide} |\n|${"---|".repeat(14)}\n| ${wide} |\n\n${"long".repeat(120)}\n\n\`\`\`\n${"code".repeat(120)}\n\`\`\``)}, at: 1 }]]); push({ id: "O" })`);
    await choose(0);
    for (const width of [1280, 560]) {
      await resize(width);
      await shows(() => run(`const over = (n) => n.scrollWidth > n.clientWidth; return [over($$("#talk")[0]), over($$("#talk .table")[0]), $$("#talk td").length]`), [false, true, 14], `in a window of ${width}`);
    }
    await resize(1280);
  });

  await scene("a block of code is copied with the button on it, which says so for a moment", async () => {
    await run(`Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (text) => { window.copied = text; } } });
      replies.talk = async ({ seen }) => (seen ? null : [[1, 1], [{ who: "agent", text: "Run it:\\n\`\`\`\\nnpm test\\n  --run login\\n\`\`\`\\nThat is all.", at: 1 }]]); push({ id: "O" })`);
    await choose(0);
    await shows(() => texts("#talk .copy"), ["Copy"]);
    await run(`settings.lang = "zh"; push({ id: "O" })`);
    await shows(() => texts("#talk .copy"), ["複製"]);
    await run(`settings.lang = "en"; push({ id: "O" })`);
    await shows(() => texts("#talk .copy"), ["Copy"]);
    await run(`$$("#talk .copy")[0].focus()`);
    assert.match(await run(`return getComputedStyle($$("#talk .copy")[0]).outlineStyle`), /solid|auto/, "the keys reach it, and that is seen");
    await space();
    await shows(() => run(`return [window.copied, $$("#talk .copy")[0].textContent]`), ["npm test\n  --run login", "Copied"]);
    await shows(() => texts("#talk .copy"), ["Copy"], "and then it is ready again");
    // A window that keeps the page from the clipboard: the old way still copies.
    await run(`Object.defineProperty(navigator, "clipboard", { configurable: true, value: undefined }); window.old = [];
      document.execCommand = (what) => { old.push([what, document.activeElement.value]); return true; }; $$("#talk .copy")[0].click()`);
    await shows(() => run(`return [old, $$("textarea").filter((n) => !n.id).length]`), [[["copy", "npm test\n  --run login"]], 0]);
  });

  await scene("of many steps that an agent took without a word, the last three are in sight, and a button shows the ones before", async () => {
    await run(`window.steps = (n) => Array.from({ length: n }, (_, i) => ({ who: "tool", text: "Read  /w/shop/src/" + i + ".ts", at: 10 + i }));
      window.told = (...turns) => { replies.talk = async ({ seen }) => (String(seen) === String([turns.length, 1]) ? null : [[turns.length, 1], turns]); };
      told({ who: "you", text: "look", at: 1 }, ...steps(3), { who: "agent", text: "so far", at: 5 }, ...steps(7)); push({ id: "O" })`);
    await choose(0);
    const seen = () => run(`return $$("#talk > *").filter((n) => n.checkVisibility()).map((n) => (n.matches(".fold") ? [n.textContent, n.getAttribute("aria-expanded")] : n.textContent))`);
    const step = (...which) => which.map((i) => `Read  /w/shop/src/${i}.ts`);
    await shows(seen, ["look", ...step(0, 1, 2), "so far", ["Show 4 earlier steps", "false"], ...step(4, 5, 6)]);
    assert.deepEqual(await texts("#talk .ran b"), Array(10).fill("Read"), "what it used stands before what it used it on");
    await run(`told({ who: "you", text: "look", at: 1 }, ...steps(3), { who: "agent", text: "so far", at: 5 }, ...steps(8)); beat()`);
    await shows(seen, ["look", ...step(0, 1, 2), "so far", ["Show 5 earlier steps", "false"], ...step(5, 6, 7)], "the next step takes the place of the one before");
    await run(`$$("#talk")[0].scrollTop = 0; $$("#talk .fold")[0].focus()`);
    await space();
    await shows(seen, ["look", ...step(0, 1, 2), "so far", ["Hide 5 earlier steps", "true"], ...step(0, 1, 2, 3, 4, 5, 6, 7)]);
    assert.equal(await run(`return document.activeElement === $$("#talk .fold")[0]`), true, "the keys are still on the button");
    await run(`told({ who: "you", text: "look", at: 1 }, ...steps(3), { who: "agent", text: "so far", at: 5 }, ...steps(9), { who: "agent", text: "done", at: 30 }, ...steps(1)); settings.lang = "zh"; push({ id: "O" })`);
    await shows(seen, ["look", ...step(0, 1, 2), "so far", ["隱藏之前的 6 個步驟", "true"], ...step(0, 1, 2, 3, 4, 5, 6, 7, 8), "done", ...step(0)], "what the user opened stays open");
    await space();
    await shows(seen, ["look", ...step(0, 1, 2), "so far", ["顯示之前的 6 個步驟", "false"], ...step(6, 7, 8), "done", ...step(0)]);
    await run(`settings.lang = "en"; told({ who: "tool", text: "Read  /w/shop/src/0.ts", at: 10 }, ...steps(4).slice(1), { who: "agent", text: "x", at: 20 }); push({ id: "O" })`);
    await shows(seen, [["Show 1 earlier step", "false"], ...step(1, 2, 3), "x"]);
  });

  await scene("what stands in a conversation is drawn once: a look that finds nothing new touches nothing, and the next words leave the earlier ones as they are", async () => {
    await run(`window.talkAsks = 0; window.told = (...turns) => { replies.talk = async ({ seen }) => { talkAsks++; return String(seen) === String([turns.length, 1]) ? null : [[turns.length, 1], turns]; }; };
      window.first = [{ who: "you", text: "look", at: 1 }, { who: "agent", text: "## Found\\n\\n| a | b |\\n|---|---|\\n| 1 | 2 |\\n\\n\`\`\`sh\\nnpm test\\n\`\`\`", at: 2 }, { who: "tool", text: "Read  /w/shop/a.ts", at: 3 }];
      told(...first); push({ id: "O" })`);
    await choose(0);
    await shows(() => run(`return [$$("#talk > .turn").length, $$("#talk table").length, $$("#talk .code").length]`), [3, 1, 1]);
    // Each turn gets a mark. One that is drawn again is a new node without it, and whatever is written into the
    // conversation is counted.
    await run(`for (const node of $$("#talk > .turn")) node.mine = true;
      window.changes = 0; new MutationObserver((list) => { changes += list.length; }).observe($$("#talk")[0], { childList: true, subtree: true, characterData: true, attributes: true });
      for (let i = 0; i < 3; i++) { const before = talkAsks; beat(); await till(() => talkAsks > before); await framed(); }`);
    assert.deepEqual(await run(`return [changes, $$("#talk > .turn").map((n) => n.mine === true)]`), [0, [true, true, true]], "the app was asked three times, had nothing new, and nothing was touched");
    await run(`told(...first, { who: "agent", text: "Done.", at: 9 }); beat(); await till(() => $$("#talk > .turn").length === 4); await framed()`);
    assert.deepEqual(await run(`return [changes, $$("#talk > .turn").map((n) => n.mine === true)]`), [1, [true, true, true, false]], "one new turn is put in, and that is all");
  });

  /** The cards above the message box: the name on each, what it is, and whether something can be done with it. */
  const cards = () => run(`return $$("#say-files")[0].checkVisibility() ? $$("#say-files .file").map((card) => [card.querySelector(".file-open").textContent, card.dataset.kind, !card.querySelector(".file-off").disabled]) : null`);
  /** A picture as a program writes it, and the app's side of attaching: it keeps what was pasted under a number, tells
   *  of the paths that are there, and gives every picture but a broken one. `paste`: what the browser tells the box when
   *  the user pastes these words and files, and whether the page has taken that for itself. */
  const attaching = `window.png = new Uint8Array(await (await new Promise((done) => { const sheet = Object.assign(document.createElement("canvas"), { width: 4, height: 4 }), pen = sheet.getContext("2d"); pen.fillStyle = "rgb(200, 30, 30)"; pen.fillRect(0, 0, 4, 4); sheet.toBlob(done, "image/png"); })).arrayBuffer());
    window.about = (path, kind = "file", size = 1234) => ({ path, name: path.split("/").pop(), kind, size: kind === "folder" ? null : size });
    window.keptAs = []; window.copied = [];
    replies.copied = async () => copied;
    replies.keep_pasted = async (bytes, more) => { keptAs.push([more.headers.name, bytes.length]); return bytes.length > 500 ? Promise.reject("tooLarge") : about("/data/pasted/" + keptAs.length + "-" + more.headers.name, "picture", bytes.length); };
    replies.attached = async ({ paths }) => paths.filter((path) => !path.includes("gone")).map((path) => about(path, path.endsWith(".png") ? "picture" : path.includes(".") ? "file" : "folder"));
    replies.picture = async ({ path }) => (path.includes("broken") ? Promise.reject("noPicture") : png.buffer.slice(0));
    replies.inside = async ({ path }) => window.insideOf?.(path) ?? null;
    window.drop = (...paths) => on["tauri://drag-drop"]({ payload: { paths, position: { x: 10, y: 10 } } });
    window.paste = (text, ...files) => { const data = new DataTransfer(); if (text) data.setData("text/plain", text); for (const file of files) data.items.add(file);
      const event = new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }); $$("#say-text")[0].dispatchEvent(event); return event.defaultPrevented; };`;

  await scene("a picture that is pasted is kept by the app, stands above the message box, and goes to the agent as a path after the words", async () => {
    await run(attaching);
    await inTerminals("A", "B");
    await click("#say-text");
    assert.equal(await cards(), null, "nothing is attached yet");
    assert.equal(await run(`return paste("", new File([png], "", { type: "image/png" }))`), true, "it is no text for the box");
    await shows(cards, [["1-pasted.png", "picture", true]]);
    assert.deepEqual(await run(`return [keptAs, png.length < 500]`), [[["pasted.png", await run(`return png.length`)]], true], "the app got its bytes, and a name for them");
    await shows(() => run(`const sheet = $$("#say-files .thumb canvas")[0]; return sheet ? [sheet.width, ...[...sheet.getContext("2d").getImageData(28, 28, 1, 1).data].map((part) => Math.round(part / 10))] : null`), [56, 20, 3, 3, 26], "it is drawn small on its card");
    assert.deepEqual([await sayBox(), await run(`return $$("#say-send")[0].disabled`)], [["", true, hint], false], "it can be sent without a word");
    await press("look");
    await enter();
    await shows(said, [["claude:A", "look [attached: /data/pasted/1-pasted.png]"]]);
    await shows(cards, null, "it has gone with the message");
    assert.deepEqual(await sayBox(), ["", true, hint]);
    // Two at once. The one that is too large is not attached, and the box says so.
    await run(`calls.length = 0; paste("", new File([png], "Screen Shot 1.png", { type: "image/png" }), new File([new Uint8Array(600)], "huge.png", { type: "image/png" }))`);
    await shows(async () => [await cards(), (await sayBox())[2]], [[["2-Screen-Shot-1.png", "picture", true]], "What was pasted is too large, so it was not attached: at most 64 MB."]);
    await enter();
    await shows(said, [["claude:A", "[attached: /data/pasted/2-Screen-Shot-1.png]"]], "the path alone is a message");
  });

  await scene("files that were copied are attached where they are, and words that come with a picture of them are pasted as words", async () => {
    await run(attaching);
    await inTerminals("A");
    await click("#say-text");
    const two = [["src", "folder", true], ["My Notes.txt", "file", true]];
    await run(`copied = [about("/w/shop/src", "folder"), about("/w/shop/My Notes.txt")]; paste("My Notes.txt", new File(["x"], "My Notes.txt"))`);
    await shows(cards, two);
    assert.deepEqual([await run(`return keptAs`), (await sayBox())[0]], [[], ""], "the app keeps no copy of them, and the name of a file is no text for the box");
    await run(`paste("src", new File(["x"], "src"))`);
    await run(`await wait(100)`);
    assert.deepEqual(await cards(), two, "the same file is there once");
    // A program that copies words puts a picture of them beside them. The words were meant.
    await run(`copied = []; paste("42", new File([png], "image.png", { type: "image/png" }))`);
    await shows(async () => (await sayBox())[0], "42");
    assert.deepEqual([await cards(), await run(`return keptAs`)], [two, []]);
    assert.equal(await run(`return paste("words alone")`), false, "words alone are pasted as ever");
    await enter();
    await shows(said, [["claude:A", '42 [attached: /w/shop/src/, "/w/shop/My Notes.txt"]']]);
    // Nothing of it is anywhere: the box says so.
    await run(`const data = new DataTransfer(); data.items.add(new File(["x"], "gone")); data.items.clear(); const event = new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true });
      Object.defineProperty(data, "types", { value: ["Files"] }); $$("#say-text")[0].dispatchEvent(event)`);
    await shows(async () => (await sayBox())[2], "No file or folder was found to attach.");
  });

  await scene("a file that is dropped on the window is attached for the agent whose message box is open, and nowhere else", async () => {
    await run(attaching);
    await inTerminals("A", "B");
    const marked = () => run(`return [$$("#say")[0].classList.contains("drop"), getComputedStyle($$("#say .grow")[0], "::before").content]`);
    await run(`on["tauri://drag-enter"]({ payload: { paths: ["/w/shop/a.png"], position: { x: 10, y: 10 } } })`);
    assert.deepEqual(await marked(), [true, '"Drop to attach it to this message"']);
    await run(`on["tauri://drag-leave"]({ payload: null })`);
    assert.deepEqual(await marked(), [false, "none"]);
    await run(`on["tauri://drag-enter"]({ payload: { paths: [], position: { x: 1, y: 1 } } }); drop("/w/shop/a.png", "/w/shop/gone.txt", "/w/shop/src")`);
    await shows(cards, [["a.png", "picture", true], ["src", "folder", true]]);
    assert.deepEqual([(await marked())[0], await called("attached")], [false, [{ paths: ["/w/shop/a.png", "/w/shop/gone.txt", "/w/shop/src"] }]], "the app is asked what they are");
    // Each agent has its own.
    await choose(1);
    await shows(cards, null);
    await run(`drop("/w/shop/b.txt")`);
    await shows(cards, [["b.txt", "file", true]]);
    await choose(0);
    await shows(cards, [["a.png", "picture", true], ["src", "folder", true]]);
    await run(`drop("/w/shop/gone.txt")`);
    await shows(async () => [await cards(), (await sayBox())[2]], [[["a.png", "picture", true], ["src", "folder", true]], "No file or folder was found to attach."]);
    // Behind an open dialog nothing is taken: the user is somewhere else.
    await run(`calls.length = 0; $$("#look")[0].showModal(); on["tauri://drag-enter"]({ payload: { paths: ["/w/shop/c.txt"], position: { x: 1, y: 1 } } })`);
    assert.equal((await marked())[0], false);
    await run(`drop("/w/shop/c.txt"); await wait(100); $$("#look")[0].close()`);
    assert.deepEqual([await called("attached"), (await cards()).length], [[], 2]);
    // A conversation of the Codex app has no box to type in, so nothing is attached for it.
    await run(`push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 }, { id: "O", tool: "codex", key: "codex:desktop-O", kind: "desktop", pid: null }); await wait(50); calls.length = 0`);
    await choose(2);
    await shows(() => run(`return $$("#say-text")[0].checkVisibility()`), false);
    await run(`on["tauri://drag-enter"]({ payload: { paths: ["/w/shop/c.txt"], position: { x: 1, y: 1 } } }); drop("/w/shop/c.txt"); await wait(100)`);
    assert.deepEqual([(await marked())[0], await called("attached"), await cards()], [false, [], null]);
  });

  await scene("files are pasted and dropped for an agent in another terminal too, and go with the message that moves it here", async () => {
    await run(`${attaching} push({ id: "O" })`);
    await choose(0);
    await click("#say-text");
    await run(`paste("", new File([png], "", { type: "image/png" }))`);
    await shows(cards, [["1-pasted.png", "picture", true]]);
    await run(`on["tauri://drag-enter"]({ payload: { paths: ["/w/shop/b.txt"], position: { x: 10, y: 10 } } })`);
    assert.equal(await run(`return $$("#say")[0].classList.contains("drop")`), true);
    await run(`drop("/w/shop/b.txt")`);
    const both = [["1-pasted.png", "picture", true], ["b.txt", "file", true]];
    await shows(cards, both);
    await press("look");
    await enter();
    await question("Move “O” here and send?");
    await decide(false);
    assert.deepEqual([await cards(), (await sayBox())[0]], [both, "look"]);
    await run(`replies.open_here = () => new Promise((done) => { window.finish = () => done(++made); })`);
    await enter();
    await question("Move “O” here and send?");
    await decide(true);
    await shows(opened, [{ continue: { key: "claude:O", account: null, shown: "", first: "look [attached: /data/pasted/1-pasted.png, /w/shop/b.txt]" } }]);
    assert.deepEqual((await cards()).map(([, , free]) => free), [false, false], "they are on their way");
    await run(`drop("/w/shop/late.txt"); await wait(100); finish()`);
    await shows(cards, [["late.txt", "file", true]], "what came after the message waits for the next one");
    await run(`push({ id: "O", terminal: 1 })`);
    await shows(async () => (await sayBox()).slice(0, 2), ["", true]);
  });

  await scene("a file that is dropped on a plain terminal, or pasted into any terminal, is typed there as where it is, and nobody presses Enter", async () => {
    // PowerShell doubles a quote, the other shells end the quotes around it.
    const quote = process.platform === "win32" ? "''" : "'\\''";
    await run(`${attaching} openedByApp(1, "shell"); openedByApp(2); push(plain(1), { id: "B", terminal: 2 });
      window.pasteIn = (n, text, ...files) => { const data = new DataTransfer(); if (text) data.setData("text/plain", text); for (const file of files) data.items.add(file);
        const event = new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }); $$(".term")[n].querySelector("textarea").dispatchEvent(event); return event.defaultPrevented; }`);
    await choose(0);
    const typed = async () => (await called("terminal_type")).map((c) => [c.id, c.text]);
    const marked = () => run(`return [$$("#terms")[0].classList.contains("drop"), $$("#say")[0].classList.contains("drop")]`);
    await shows(() => run(`return [$$("#say")[0].checkVisibility(), $$(".term").map((n) => n.checkVisibility())]`), [false, [true, false]]);
    await run(`calls.length = 0; on["tauri://drag-enter"]({ payload: { paths: ["/w/shop/a.png"], position: { x: 1, y: 1 } } })`);
    assert.deepEqual(await marked(), [true, false], "the terminal says that it takes it");
    await run(`on["tauri://drag-leave"]({ payload: {} })`);
    assert.deepEqual(await marked(), [false, false]);
    // One with a space and a quote, and one whose name would press Enter and run something.
    await run(`on["tauri://drag-enter"]({ payload: { paths: ["/w/shop/a.png"], position: { x: 1, y: 1 } } }); drop("/w/shop/a.png", "/w/my shop/it's.txt", "/w/shop/bad\\nrm -rf x")`);
    await shows(typed, [[1, `/w/shop/a.png '/w/my shop/it${quote}s.txt' `]], "each as the shell takes it, with a space after it and no Enter, and never a name with a key in it");
    assert.deepEqual([await marked(), await called("attached"), await called("say"), await run(`return document.activeElement === $$(".term")[0].querySelector("textarea")`)], [[false, false], [], [], true], "nothing is attached to a message, and the keys are in the terminal");
    // Behind an open dialog nothing is taken: the user is somewhere else.
    await run(`calls.length = 0; $$("#look")[0].showModal(); on["tauri://drag-enter"]({ payload: { paths: ["/w/shop/c.txt"], position: { x: 1, y: 1 } } })`);
    assert.deepEqual(await marked(), [false, false]);
    await run(`drop("/w/shop/c.txt"); await wait(100); $$("#look")[0].close()`);
    assert.deepEqual(await typed(), []);
    // Files that were copied are pasted as where they are. The words on the clipboard are only their names.
    await run(`copied = [about("/w/shop/b c.txt"), about("/w/shop/src", "folder")]`);
    assert.equal(await run(`return pasteIn(0, "b c.txt", new File(["x"], "b c.txt"))`), true);
    await shows(typed, [[1, "'/w/shop/b c.txt' /w/shop/src "]]);
    // Also in the terminal of an agent: there the user types to the tool itself.
    await choose(1);
    await run(`calls.length = 0`);
    assert.equal(await run(`return pasteIn(1, "b c.txt", new File(["x"], "b c.txt"))`), true);
    await shows(typed, [[2, "'/w/shop/b c.txt' /w/shop/src "]]);
    assert.equal(await cards(), null, "and nothing of it stands above the message box");
    // A picture that is nowhere yet is kept by the app first.
    await run(`calls.length = 0; copied = []`);
    assert.equal(await run(`return pasteIn(1, "", new File([png], "", { type: "image/png" }))`), true);
    await shows(typed, [[2, "/data/pasted/1-pasted.png "]]);
    // Words are pasted as ever, also where a picture of them comes along.
    await run(`calls.length = 0; pasteIn(1, "plain words"); pasteIn(1, " and more", new File([png], "", { type: "image/png" }))`);
    await shows(typed, [[2, "plain words"], [2, " and more"]]);
    assert.deepEqual(await called("keep_pasted"), [], "nothing was kept for that");
    // What cannot be kept is not typed, and the agent's message box says why.
    await run(`calls.length = 0; pasteIn(1, "", new File([new Uint8Array(600)], "large.png", { type: "image/png" }))`);
    await shows(async () => (await sayBox())[2], "What was pasted is too large, so it was not attached: at most 64 MB.");
    assert.deepEqual(await typed(), []);
  });

  await scene("a look at the board that finds nothing new changes nothing in the page, also with a terminal, attached files and the use of the accounts in sight", async () => {
    await run(`${attaching} ${accounts} openedByApp(1); window.still = () => push({ id: "A", terminal: 1 }, { id: "B" }); still()`);
    await choose(0);
    await run(`drop("/w/shop/a.png", "/w/shop/src")`);
    await shows(cards, [["a.png", "picture", true], ["src", "folder", true]]);
    await shows(() => run(`return [$$("#usage .meter").length, $$("#say-files canvas").length]`), [2, 1]);
    // Whatever is put into the page, taken out of it or written over is counted. A word or a mark that is written again
    // as it was costs next to nothing and is no change. The clock stands still meanwhile: a minute that ends is news.
    // What a terminal draws inside itself is not counted: it draws when its program writes and when it gets the keys,
    // a moment later and by itself, and on GitHub's Windows that moment once came here.
    await run(`await framed(); const clock = Date.now, at = Date.now(); Date.now = () => at; window.changed = [];
      const named = (node) => node.id || node.className || node.nodeName, inside = (node) => (node.nodeType === 1 ? node : node.parentElement)?.closest(".term");
      new MutationObserver((list) => { for (const one of list) if (!inside(one.target) && (one.type !== "attributes" || one.oldValue !== one.target.getAttribute(one.attributeName)))
        changed.push([one.type, one.attributeName ?? "", named(one.target), "in", named(one.target.parentElement ?? one.target)].join(" ")); }).observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true, attributeOldValue: true });
      for (let i = 0; i < 3; i++) { still(); await framed(); await wait(60); }
      Date.now = clock`);
    assert.deepEqual(await run(`return changed`), []);
  });

  await scene("what is attached can be taken off with the keys, and a click shows it larger: a picture, the names in a folder, or where a file is", async () => {
    await run(attaching);
    await inTerminals("A");
    const x = "<img src=x onerror=window.hacked=1>";
    await run(`window.insideOf = (path) => (path.endsWith("src") ? { names: [{ name: "lib", folder: true }, { name: ${JSON.stringify(x)}, folder: false }], more: 7 } : path.endsWith("empty") ? { names: [], more: 0 } : null);
      drop("/w/shop/a.png", "/w/shop/src", "/w/shop/notes.txt", "/w/shop/broken.png", "/w/shop/empty", "/w/shop/locked", "/w/shop/" + ${JSON.stringify(x)} + ".txt")`);
    // A long name has its middle left out on the card. The agent gets all of it.
    const short = "<img src=x on…ked=1>.txt";
    await shows(async () => (await cards())?.map(([name]) => name), ["a.png", "src", "notes.txt", "broken.png", "empty", "locked", short]);
    await shows(() => run(`return $$("#say-files .file").map((card) => card.querySelector(".thumb").firstElementChild.localName)`), ["canvas", "svg", "svg", "svg", "svg", "svg", "svg"], "what the window cannot draw keeps the sign of a file");
    /** The dialog: its name, what it says about it, where it is, and what stands in its middle. */
    const look = () => run(`const body = $$("#look-body")[0]; return $$("#look")[0].open ? [$$("#look-h")[0].textContent, $$("#look-about")[0].textContent, $$("#look-path")[0].textContent,
      body.checkVisibility() ? [...body.children].map((part) => (part.localName === "canvas" ? [part.width, part.height] : part.localName === "ul" ? [...part.children].map((row) => [row.textContent, row.className]) : part.textContent)) : null] : null`);
    const opens = async (i, ...expected) => {
      await click(`#say-files .file:nth-child(${i}) .file-open`);
      await shows(look, expected);
      await click("#look .btn.go");
      await shows(look, null);
    };
    await opens(1, "a.png", "Picture, 1.2 KB", "/w/shop/a.png", [[4, 4]]);
    await opens(2, "src", "Folder", "/w/shop/src", [[["lib", "folder"], [x, ""]], "and 7 more"]);
    await opens(3, "notes.txt", "File, 1.2 KB", "/w/shop/notes.txt", null);
    await opens(4, "broken.png", "Picture, 1.2 KB", "/w/shop/broken.png", ["This picture cannot be shown here. The agent still gets where it is."]);
    await opens(5, "empty", "Folder", "/w/shop/empty", ["This folder is empty."]);
    await opens(6, "locked", "Folder", "/w/shop/locked", ["What is in this folder cannot be read here."]);
    assert.deepEqual(await run(`return [$$("img").length, window.hacked ?? 0]`), [0, 0], "a name is text, on a card and in a folder");
    // Without a mouse: each card has two buttons, and they say what they do.
    assert.deepEqual(await run(`return $$("#say-files .file:nth-child(2) button").map((b) => b.getAttribute("aria-label"))`), ["Show src", "Remove src"]);
    await run(`settings.lang = "zh"; push({ id: "A", terminal: 1 })`);
    await shows(() => run(`return $$("#say-files .file:nth-child(2) button").map((b) => b.getAttribute("aria-label"))`), ["顯示「src」", "移除「src」"]);
    await run(`settings.lang = "en"; push({ id: "A", terminal: 1 }); $$("#say-text")[0].focus()`);
    // Shift and Tab lead from the box back over the cards: the two buttons of the last one, then the one before it.
    for (let i = 0; i < 3; i++) for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, modifiers: 8 });
    assert.deepEqual(await run(`const has = document.activeElement; return [has.getAttribute("aria-label"), /solid|auto/.test(getComputedStyle(has).outlineStyle)]`), ["Remove locked", true], "the keys are seen on it");
    await space();
    await shows(async () => (await cards()).map(([name]) => name), ["a.png", "src", "notes.txt", "broken.png", "empty", short]);
    assert.equal(await run(`return document.activeElement.id`), "say-text", "and the user goes on writing");
    await run(`$$("#say-files .file:nth-child(1) .file-open")[0].focus()`);
    await space();
    await shows(async () => (await look())?.[0], "a.png");
    await strike("Escape", 27);
    await shows(look, null);
    assert.equal(await run(`return document.activeElement.getAttribute("aria-label")`), "Show a.png", "the keys are back where they were");
    await click("#say-text");
    await enter();
    await shows(async () => (await said())[0]?.[1], `[attached: /w/shop/a.png, /w/shop/src/, /w/shop/notes.txt, /w/shop/broken.png, /w/shop/empty/, "/w/shop/${x}.txt"]`);
  });

  await scene("what was attached comes back with the words when the message was not sent, unless it stands in the terminal", async () => {
    await run(attaching);
    await inTerminals("A");
    await click("#say-text");
    await run(`replies.say = () => Promise.reject(window.why); window.why = "taken"; drop("/w/shop/a.png")`);
    await shows(cards, [["a.png", "picture", true]]);
    await press("go");
    await enter();
    await shows(async () => [await cards(), (await sayBox())[0]], [[["a.png", "picture", true]], "go"]);
    assert.deepEqual(await said(), [["claude:A", "go [attached: /w/shop/a.png]"]]);
    await run(`window.why = "unsent"`);
    await enter();
    await shows(async () => [await cards(), (await sayBox())[0]], [null, ""], "the words and the path stand in the terminal, so here they would be twice");
    // That warning stays when something is attached then: what stands in the terminal is still not sent.
    await run(`drop("/w/shop/b.txt")`);
    await shows(async () => [await cards(), (await sayBox())[2]], [[["b.txt", "file", true]], unsent]);
    // What says that nothing was attached goes when something is.
    await run(`drop("/w/shop/gone.txt")`);
    await shows(async () => (await sayBox())[2], "No file or folder was found to attach.");
    await run(`drop("/w/shop/c.txt")`);
    await shows(async () => [(await cards()).length, (await sayBox())[2]], [2, hint]);
  });

  await scene("while a message is on its way, what goes with it stays above the box, and the terminal keeps its size", async () => {
    await run(attaching);
    await inTerminals("A");
    await click("#say-text");
    await run(`replies.say = () => new Promise((done) => { window.sent = done; }); drop("/w/shop/a.png", "/w/shop/src")`);
    await shows(cards, [["a.png", "picture", true], ["src", "folder", true]]);
    const height = () => run(`await framed(); return Math.round($$("#terms")[0].getBoundingClientRect().height)`);
    const before = await height();
    await enter();
    await shows(cards, [["a.png", "picture", false], ["src", "folder", false]], "nothing can be done with them now");
    assert.equal(await height(), before);
    // What comes meanwhile is for the next message.
    await run(`drop("/w/shop/b.txt"); await wait(100)`);
    assert.deepEqual(await cards(), [["a.png", "picture", false], ["src", "folder", false]]);
    await run(`sent()`);
    await shows(cards, [["b.txt", "file", true]]);
  });

  await scene("the line under the message box has room for its words in both languages, also with wider letters", async () => {
    await inTerminals("A");
    for (const width of [560, 861, 1280]) for (const lang of ["en", "zh"]) {
      await resize(width);
      await run(`settings.lang = "${lang}"; push({ id: "A", terminal: 1 })`);
      await shows(() => run(`await framed(); const note = $$("#say-note")[0]; note.style.letterSpacing = "0.4px"; const cut = note.scrollHeight > note.clientHeight; note.style.letterSpacing = "";
        return [cut, note.textContent === (await import("/i18n.js")).TEXT.${lang}.say.hint]`), [false, true], `${width}, ${lang}`);
      for (const [word, more] of [["away", ""], ["behind", `, job: "j", kind: "background"`]]) {
        await run(`push({ id: "O"${more} })`);
        await choose(0);
        await shows(() => run(`await framed(); const note = $$("#say-note")[0]; note.style.letterSpacing = "0.4px"; const cut = note.scrollHeight > note.clientHeight; note.style.letterSpacing = "";
          return [cut, note.textContent === (await import("/i18n.js")).TEXT.${lang}.say.${word}]`), [false, true], `${word}, ${width}, ${lang}`);
      }
      await run(`push({ id: "A", terminal: 1 })`);
      await choose(0);
    }
    await resize(1280);
  });

  await scene("the words of a subagent stay when its agent ends", async () => {
    await run(`${team} openedByApp(1); show(0, "bye"); push(withSubs("A", 1))`);
    await choose(0);
    await click("#side-subs-line");
    await click("#side-subs-list .pick");
    await until(async () => assert.equal((await under())[0], "to x1"));
    await run(`on["terminal-ended"]({ payload: 1 }); push(); calls.length = 0`);
    assert.deepEqual([await under(), await strip()], [["to x1", "Look for the bug,", true, false], null], "the user may still read them");
    await run(`beat()`);
    await moved([], "nothing happens by itself");
    await click("#side-back");
    await onScreen("bye");
    assert.deepEqual((await under()).slice(1), [false, true, false], "the last words of the agent");
    await moved([]);
  });

  /** The strip of terminals: the name and the state of each, and whether it is the one on the screen. */
  const tabs = () => run(`return $$("#side-tabs")[0].checkVisibility() ? $$("#side-tabs [role=tab]").map((n) => [n.textContent, n.dataset.state, n.getAttribute("aria-selected") === "true"]) : null`);
  const isTabs = (expected, why) => until(async () => assert.deepEqual(await tabs(), expected, why));
  /** The shortcut of a terminal in the strip, as it is written on this computer. */
  const nth = (n) => (process.platform === "darwin" ? "⌘" : "Ctrl+Shift+") + n;
  /** The page as it is on a Mac, or on Windows, whatever this computer is. */
  const as = async (mac) => {
    await send("Emulation.setUserAgentOverride", mac ? { userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)", platform: "MacIntel" } : { userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)", platform: "Win32" });
    await run(`window.old = true`);
    await send("Page.reload");
    await until(async () => assert.ok(await run(`return !window.old && Boolean(window.on?.["quit-asked"])`), "the page is there again"));
  };
  /** A key with all that a keyboard says about it, down and up. */
  const chord = async (key, code, number, modifiers, text) => {
    for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key, code, windowsVirtualKeyCode: number, modifiers, text: type === "keyDown" ? text : undefined });
  };
  const CMD = 4, CTRL = 2, SHIFT = 8;
  const shortcutOn = (mac) => (what) => {
    const digit = /^nth:(\d)$/.exec(what)?.[1];
    const [key, above, code, number, shift, text] = digit ? [digit, "!@#$%^&*("[digit - 1], `Digit${digit}`, 48 + Number(digit)] : {
      next: ["]", "}", "BracketRight", 221, true], prev: ["[", "{", "BracketLeft", 219, true], wide: ["Enter", "Enter", "Enter", 13, true, "\r"],
      new: ["t", "T", "KeyT", 84], say: ["l", "L", "KeyL", 76], settings: [",", "<", "Comma", 188],
    }[what];
    const withShift = shift || (!mac && what !== "settings");
    return chord(withShift ? above : key, code, number, (mac ? CMD : CTRL) + (withShift ? SHIFT : 0), text);
  };
  const inWhole = () => run(`await wait(50); const box = $$("#side")[0].getBoundingClientRect(); return [document.body.hasAttribute("data-wide"), $$("#main")[0].checkVisibility(), box.left < 1 && box.right > innerWidth - 1]`);

  await scene("a plain terminal is the last of the tools, and needs only a folder", async () => {
    await run(`push({ id: "O" }); $$("[data-new]")[0].click(); await wait(50); $$("#folder")[0].value = "/w/shop"`);
    assert.deepEqual(await run(`return $$("#tools .tool").map((n) => n.textContent)`), ["Claude Code", "Codex", "Terminal"]);
    const rows = () => run(`return ["#account-row", "#first-row", "#outside-check", "#phone-check", "#folder"].map((what) => $$(what)[0].checkVisibility())`);
    await run(`madeAccounts = [{ id: "claude", tool: "claude", name: "", chosen: true, signedIn: true, plan: "", email: "", limits: [], at: 1 }]; push({ id: "O" }); $$("#tools input")[0].click()`);
    assert.deepEqual(await rows(), [true, true, true, true, true]);
    const words = () => run(`return $$("#launch-hint")[0].textContent + $$("#phone-hint")[0].textContent`);
    const before = await words();
    const title = () => run(`return $$("#new-h")[0].textContent`);
    assert.equal(await title(), "New agent");
    // What was chosen for an agent does not count for it.
    await run(`$$("#phone")[0].click(); $$("#outside")[0].click(); $$("#first")[0].value = "fix it"; $$("#tools input")[2].click()`);
    assert.deepEqual(await rows(), [false, false, false, false, true]);
    assert.ok(![before, ""].includes(await words()), "it says something else");
    assert.equal(await title(), "New terminal");
    assert.deepEqual(await run(`const n = $$(".bar [data-new]")[0]; return [n.textContent, n.getAttribute("aria-label")]`), ["New agent or terminal", "New agent or terminal"], "the button that leads there says so too");
    await run(`$$("#new-start")[0].click()`);
    const [asked] = await until(async () => { const list = await called("open_here"); assert.equal(list.length, 1); return list; });
    assert.deepEqual([asked.what, await called("launch"), await called("add_account")], [{ shell: { folder: "/w/shop" } }, [], []]);
    await isTabs([["shop", "gone", true]], "it is in the strip before the board knows it");
    assert.deepEqual([await sayBox(), await run(`return $$("#side-tool")[0].textContent`)], [null, "Terminal"]);
    await run(`push({ id: "O" }, plain(1))`);
    await isTabs([["shop", "open", true]]);
    assert.equal(await sayBox(), null);
    const now = () => run(`const { cols, rows } = (await import("/term.js")).terminals.get(1).term; return { cols, rows }`);
    assert.deepEqual([await now(), await called("terminal_size")], [{ cols: asked.cols, rows: asked.rows }, []], "it was opened with the size that it keeps");
    assert.equal(await run(`$$("[data-new]")[0].click(); await wait(50); return $$("#first")[0].value`), "fix it", "that is still there for an agent");
    await run(`settings.lang = "zh"; push(plain(1)); await wait(50)`);
    assert.equal(await run(`return $$("#tools .tool")[2].textContent`), "Terminal");
  });

  await scene("a plain terminal has no message box, nothing for a phone, and is closed, not stopped", async () => {
    await run(`openedByApp(1, "shell"); openedByApp(2); window.both = () => push(plain(1), { id: "B", terminal: 2 }); both()`);
    const row = () => run(`const seen = (what) => { const n = $$(".row")[0].querySelector(what); return n.checkVisibility() ? n.textContent : null; }; return [seen(".name"), seen(".tag"), seen(".state"), seen(".doing"), seen(".end") ?? $$(".row .end")[0].textContent]`);
    await shows(row, ["shop", "Terminal", "Open", null, "Close"], "one line, as there is nothing to say about it");
    await choose(0);
    const side = () => run(`return ["#say", "#side-phone", "#side-here", "#side-show"].map((what) => $$(what)[0].checkVisibility()).concat($$("#side-stop")[0].textContent)`);
    await shows(side, [false, false, false, false, "Close"]);
    await until(async () => assert.equal((await called("terminal_size")).length, 1));
    // The user starts an agent in it. That is a program in the user's own shell: nothing around it changes.
    await run(`calls.length = 0; push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 })`);
    await isTabs([["A", "idle", true], ["B", "idle", false]]);
    await shows(side, [false, false, false, false, "Stop"]);
    await run(`await framed()`);
    assert.deepEqual(await called("terminal_size"), []);
    // Nor does the terminal move when the menu of the accounts comes, which is a little higher than a button.
    const top = () => run(`await framed(); return [$$("#side-account")[0].checkVisibility(), $$("#terms")[0].getBoundingClientRect().top]`);
    const [, stood] = await top();
    await run(`const usual = { id: "claude", tool: "claude", name: "", chosen: true, signedIn: true, plan: "", email: "", limits: [], at: 1 };
      madeAccounts = [usual, { ...usual, id: "claude:work", name: "work", chosen: false }]; push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 })`);
    assert.deepEqual(await top(), [true, stood]);
    await run(`madeAccounts = []; both()`);
    await isTabs([["shop", "open", true], ["B", "idle", false]]);
    await click("#side-stop");
    const [says, yes] = await question("Close “shop”?");
    assert.equal(yes, "Close");
    assert.doesNotMatch(says, /conversation/);
    await decide(true);
    await shows(async () => (await called("stop")).map((c) => c.key), ["shell:1"]);
    await isTabs([["shop", "open", true], ["B", "idle", false]], "it is there until it has ended");
    await run(`on["terminal-ended"]({ payload: 1 })`);
    await isTabs([["B", "idle", true]], "the user has closed it, so nothing of it stays");
    await shows(() => called("terminal_close"), [{ id: 1 }], "nor in the app");
    await until(async () => assert.equal(await focused(), "terminal", "the keys go to the one that came, not to its Stop button"));
    await press("l");
    await shows(async () => (await called("terminal_type")).map((c) => [c.id, c.text]), [[2, "l"]]);
    // One that ends by itself, as after "exit", stays like any other.
    await run(`openedByApp(3, "shell"); push(plain(3), { id: "B", terminal: 2 }); on["terminal-ended"]({ payload: 3 }); push({ id: "B", terminal: 2 })`);
    await isTabs([["shop", "ended", false], ["B", "idle", true]]);
  });

  await scene("what an agent asks in a plain terminal is answered there, and not from the board", async () => {
    await run(`for (const id of [1, 2, 3]) openedByApp(id, "shell"); openedByApp(4); show(2, "${menu}"); show(3, "Bash command\\n npm test\\n1. Yes");
      push({ id: "A", terminal: 1, since: 1, ...asks("ta", "Bash", "npm test") },
        { id: "Q", terminal: 2, since: 2, status: "waiting", ask: { id: "tq", kind: "question", tool: "", text: "", shown: "", simple: true, questions: [{ text: "Which colour?", multi: false, choices: [{ label: "Red", description: "" }, { label: "Blue", description: "" }] }] } },
        { id: "C", tool: "codex", terminal: 3, since: 3, status: "waiting", says: { state: "blocked", need: "permission", text: "", number: 4 } },
        { id: "B", terminal: 4, since: 4, ...asks("tb", "Bash", "npm test") })`);
    const cards = () => run(`return $$(".ask").map((n) => [n.querySelector("b").textContent, [...n.querySelectorAll(".request, .question, .choice")].map((one) => one.textContent), [...n.querySelectorAll("button")].map((one) => one.textContent)])`);
    await until(async () => assert.deepEqual(await cards(), [
      ["A", ["npm test"], ["Answer here"]],
      ["Q", ["Which colour?", "Red", "Blue"], ["Answer here"]],
      ["C", ["Would you like to run the following command?\n$ rm -rf dist", "Yes, proceed", "No, and tell Codex what to do differently"], ["Answer here"]],
      ["B", ["npm test"], ["Allow once", "Refuse", "Answer here"]],
    ], "the question is there, and one way to answer it"));
    // What cannot be clicked looks like the words of the question, and not like a button that is switched off.
    const looks = await run(`const look = (n) => { const { borderTopWidth, backgroundColor, boxShadow } = getComputedStyle(n); return [borderTopWidth, backgroundColor, boxShadow].join(); };
      return $$(".ask .choices").map((list) => [new Set([...list.children].map((n) => n.getBoundingClientRect().left)).size, ...[...list.children].map((n) => look(n) === look($$(".ask .question")[0]))])`);
    assert.deepEqual(looks, [[1, true, true], [1, true, true]], "one under the other, without a frame");
    await run(`await wait(700); $$(".ask button")[0].click()`);
    await until(async () => assert.equal(await focused(), "terminal"));
    assert.equal(await run(`return $$("#side-name")[0].textContent`), "A");
    await press("1");
    assert.deepEqual([(await called("terminal_type")).map((c) => [c.id, c.text]), await called("answer"), await called("pick")], [[[1, "1"]], [], []], "the user has typed it");
  });

  await scene("every terminal of this window is in the strip, and a click shows it", async () => {
    await run(`push({ id: "O" })`);
    await choose(0);
    assert.equal(await tabs(), null, "there is none");
    await run(`openedByApp(1); openedByApp(2); openedByApp(3); window.all = (more) => push({ id: "B", terminal: 2 }, { id: "O" }, { id: "<b>A</b>", terminal: 1, status: "waiting", ...more }, { id: "C", terminal: 3, status: "busy" }); all()`);
    await isTabs([["B", "idle", false], ["<b>A</b>", "waiting", false], ["C", "working", false]], "as they stand on the board, and none of them is shown");
    await moved([], "to be in the strip costs nothing");
    const places = await run(`const box = (n) => n.getBoundingClientRect(), all = $$("#side-tabs [role=tab]");
      return { top: Math.round(box($$("#side-tabs")[0]).top - box($$("#side")[0]).top), under: box($$("#side-tabs")[0]).bottom <= box($$(".side-head")[0]).top, lines: new Set(all.map((n) => box(n).top)).size,
        lamps: all.map((n) => getComputedStyle(n.querySelector(".lamp")).backgroundColor === getComputedStyle($$(".ask .lamp")[0]).backgroundColor), said: all[1].getAttribute("aria-label"), title: all[1].title, others: $$("#side-tabs [role=tab] + button").filter((n) => n.checkVisibility()).length }`);
    assert.deepEqual(places, { top: 0, under: true, lines: 1, lamps: [false, true, false], said: "<b>A</b>, Waiting for you", title: `<b>A</b>\nClaude Code · Waiting for you\n/w/shop\n${nth(2)}`, others: 0 });
    await click("#side-tabs .tab:nth-child(2) [role=tab]");
    await moved(["attach 1"]);
    await isTabs([["B", "idle", false], ["<b>A</b>", "waiting", true], ["C", "working", false]]);
    assert.deepEqual([await run(`return $$("#side-name")[0].textContent`), await focused()], ["<b>A</b>", "terminal"], "and one can type there at once");
    await click("#side-tabs .tab:nth-child(3) [role=tab]");
    await moved(["attach 3", "detach 1"]);
    // Beside Settings the strip is still there, and leads back.
    await run(`on["settings-asked"]({ payload: null })`);
    await click("#side-tabs .tab:nth-child(1) [role=tab]");
    await moved(["attach 2", "detach 3"]);
    assert.equal(await run(`return $$("#settings")[0].hidden`), true);
    await click("#side-tabs [data-new]");
    assert.equal(await run(`await wait(50); return $$("#new")[0].open`), true);
  });

  await scene("the strip with the keyboard", async () => {
    await inTerminals("A", "B", "C");
    await choose(1);
    await until(async () => assert.equal(await focused(), "terminal"));
    const at = () => run(`const all = $$("#side-tabs [role=tab]"); return [document.activeElement.textContent, all.map((n) => n.tabIndex), all.findIndex((n) => n.getAttribute("aria-selected") === "true")]`);
    assert.deepEqual((await at())[1], [-1, 0, -1], "one stop for the Tab key");
    await run(`$$("#side-tabs [aria-selected=true]")[0].focus(); calls.length = 0`);
    for (const [key, code, expected] of [["ArrowRight", 39, "C"], ["ArrowRight", 39, "A"], ["ArrowLeft", 37, "C"], ["Home", 36, "A"], ["End", 35, "C"], ["ArrowLeft", 37, "B"], ["ArrowLeft", 37, "A"]]) {
      await strike(key, code);
      assert.equal((await at())[0], expected, key);
    }
    assert.deepEqual(await at(), ["A", [0, -1, -1], 1], "the focus moves, and nothing else");
    await run(`push({ id: "A", terminal: 1, status: "busy" }, { id: "B", terminal: 2 }, { id: "C", terminal: 3 })`);
    assert.deepEqual(await at(), ["A", [0, -1, -1], 1], "and stays there when there is news");
    await moved([]);
    const ring = await run(`const { outlineStyle, outlineWidth } = getComputedStyle(document.activeElement); return [outlineStyle, outlineWidth]`);
    assert.deepEqual(ring, ["solid", "3px"], "one can see where it is");
    await enter();
    await moved(["attach 1", "detach 2"]);
    assert.deepEqual([(await at())[2], await focused(), await called("terminal_type")], [0, "terminal", []]);
    await run(`$$("#side-tabs [role=tab]")[2].focus(); $$("#search")[0].focus()`);
    assert.deepEqual((await at())[1], [0, -1, -1], "whoever leaves the strip comes back to the one on the screen");
  });

  await scene("a terminal that ends keeps its place in the strip and its last words, until its chip is closed", async () => {
    await run(`for (const id of [1, 2, 3]) openedByApp(id); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 }, { id: "C", terminal: 3 })`);
    await choose(1);
    await moved(["attach 2"]);
    await run(`show(0, "bye"); on["terminal-ended"]({ payload: 1 }); push({ id: "B", terminal: 2 }, { id: "C", terminal: 3 })`);
    await isTabs([["A", "ended", false], ["B", "idle", true], ["C", "idle", false]]);
    const ended = "#side-tabs [data-state=ended]";
    assert.deepEqual(await run(`const n = $$("${ended}")[0]; return [n.title, n.getAttribute("aria-label"), n.querySelector(".lamp").checkVisibility(), n.nextElementSibling.getAttribute("aria-label"), $$("#side-tabs [role=tab] + button").filter((b) => b.checkVisibility()).length]`),
      [`A\nClaude Code · Ended\n/w/shop\n${nth(1)}`, "A, Ended", false, "Close A", 1]);
    await moved([], "nobody has asked for its last words");
    await click(ended);
    await moved(["attach 1", "detach 2"]);
    await onScreen("bye");
    await press("x");
    assert.deepEqual([await called("terminal_type"), await sayBox(), await run(`return ["#side-name", "#side-tool", "#side-state", "#side-folder"].map((what) => $$(what)[0].textContent)`)], [[], null, ["A", "Claude Code", "Ended", "/w/shop"]], "nothing can be typed there");
    // It has no use for the Tab key any more, which leads to its chip and to what closes it.
    const stops = [];
    for (let i = 0; i < 12 && !(await run(`return document.activeElement.matches("${ended}")`)); i++) {
      await strike("Tab", 9, SHIFT);
      stops.push(await focused());
    }
    assert.ok(await run(`return document.activeElement.matches("${ended}")`), `Shift and Tab led to ${stops.join(", ")}`);
    await click(ended);
    await until(async () => assert.equal(await focused(), "terminal"));
    // Not pressed: forward it leads out of the page, into the toolbar of Chrome.
    assert.equal(await run(`return document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", keyCode: 9, bubbles: true, cancelable: true }))`), true, "nor does it hold the way forward");
    await click(`${ended} + button`);
    assert.deepEqual(await called("terminal_close"), [{ id: 1 }], "the app forgets it too");
    await isTabs([["B", "idle", true], ["C", "idle", false]], "the next one is shown");
    assert.deepEqual(await run(`return $$("#side-tabs [role=tab]").map((n) => n.title.split("\\n").at(-1))`), [nth(1), nth(2)], "and each has the number of its place");
    await moved(["attach 2", "detach 1"]);
    await until(async () => assert.equal(await focused(), "terminal", "and one can type there"));
    await strike("Tab", 9);
    await strike("Tab", 9, SHIFT);
    assert.deepEqual((await called("terminal_type")).map((c) => [c.id, c.text]), [[2, "\t"], [2, "\u001b[Z"]], "a program that runs has all keys");
    // Closing one that is not on the screen changes nothing else.
    await run(`on["terminal-ended"]({ payload: 3 }); push({ id: "B", terminal: 2 }); calls.length = 0`);
    await isTabs([["B", "idle", true], ["C", "ended", false]]);
    await click(`${ended} + button`);
    await isTabs([["B", "idle", true]]);
    await until(async () => assert.equal(await focused(), "terminal", "the keys are where they were"));
    assert.deepEqual(await called("terminal_close"), [{ id: 3 }]);
    await moved([]);
    // With the keyboard, one after the other.
    await run(`openedByApp(4); openedByApp(5); push({ id: "B", terminal: 2 }, { id: "D", terminal: 4 }, { id: "E", terminal: 5 }); for (const id of [2, 4, 5]) on["terminal-ended"]({ payload: id }); push()`);
    await isTabs([["B", "ended", true], ["D", "ended", false], ["E", "ended", false]]);
    await run(`$$("#side-tabs [role=tab]")[1].focus()`);
    await strike("Delete", 46);
    await isTabs([["B", "ended", true], ["E", "ended", false]]);
    assert.equal(await run(`return document.activeElement.textContent`), "E", "the focus stays in the strip");
    await strike("Backspace", 8);
    await isTabs([["B", "ended", true]]);
    assert.equal(await run(`return document.activeElement.textContent`), "B");
    await strike("Delete", 46);
    assert.deepEqual([await tabs(), await run(`return $$("#side")[0].hidden`)], [null, true], "there is nothing left to show");
    assert.deepEqual((await called("terminal_close")).map((c) => c.id), [4, 5, 2]);
  });

  await scene("a double click on the cross of a terminal that has ended closes that one, and not the next one too", async () => {
    await run(`for (const id of [1, 2, 3]) openedByApp(id); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 }, { id: "C", terminal: 3 })`);
    await choose(0);
    await run(`for (const id of [1, 2, 3]) on["terminal-ended"]({ payload: id }); push()`);
    await isTabs([["A", "ended", true], ["B", "ended", false], ["C", "ended", false]]);
    const cross = "#side-tabs [role=tab] + button";
    const at = await middle(cross);
    await clickAt(at);
    await isTabs([["B", "ended", true], ["C", "ended", false]]);
    await until(async () => assert.ok(await run(`return document.elementFromPoint(${at}) === $$("${cross}")[0]`), "the next cross is under the pointer"));
    await clickAt(at, 2);
    await isTabs([["B", "ended", true], ["C", "ended", false]]);
    assert.deepEqual(await called("terminal_close"), [{ id: 1 }], "its last words are still there");
    await clickAt(at);
    await isTabs([["C", "ended", true]]);
  });

  await scene("many terminals are one line that slides, and the one on the screen is in sight", async () => {
    await run(`openedByApp(1); window.many = (n, waits) => push(...Array.from({ length: n }, (_, i) => ({ id: "agent number " + (i + 1), terminal: i + 1, status: i + 1 === waits ? "waiting" : "idle" }))); many(1)`);
    await choose(0);
    await until(async () => assert.equal((await called("terminal_size")).length, 1));
    const at = () => run(`const box = (n) => n.getBoundingClientRect(), root = $$("#side-tabs")[0], list = root.querySelector("[role=tablist]"), all = $$("#side-tabs [role=tab]"), chosen = box(all.find((n) => n.getAttribute("aria-selected") === "true"));
      return { height: box(root).height, terms: box($$("#terms")[0]).height, lines: new Set(all.map((n) => box(n).top)).size, slides: list.scrollWidth > list.clientWidth, seen: chosen.left >= box(list).left - 1 && chosen.right <= box(list).right + 1,
        add: box(root.querySelector("[data-new]")).right <= box(root).right, left: root.dataset.left, right: root.dataset.right }`);
    await run(`await framed()`);
    const one = await at();
    assert.deepEqual([one.slides, one.seen, one.left, one.right], [false, true, "", ""]);
    await run(`calls.length = 0; for (let id = 2; id <= 14; id++) openedByApp(id); many(14)`);
    await shows(at, { ...one, slides: true, right: "more" }, "one line of the same height, so the terminal hears nothing");
    await run(`await framed()`);
    assert.deepEqual(await run(`return $$("#side-tabs [role=tab]").slice(7, 11).map((n) => n.title.split("\\n").at(-1))`), [nth(8), nth(9), "/w/shop", "/w/shop"], "there are nine such keys");
    assert.deepEqual(await called("terminal_size"), []);
    // Who waits out of sight has a mark there, and a click on that leads to them. Whoever can be seen needs none.
    const marks = await run(`const list = $$("#side-tabs [role=tablist]")[0].getBoundingClientRect(), found = [];
      for (let i = 1; i <= 14; i++) { many(14, i); const seen = $$("#side-tabs [role=tab] .lamp")[i - 1].getBoundingClientRect().right < list.right - 28; found.push([seen, $$("#side-tabs")[0].dataset.right]); } return found`);
    for (const [i, [seen, mark]] of marks.entries()) assert.equal(mark, seen ? "more" : "waiting", `number ${i + 1}`);
    assert.deepEqual([marks[0][1], marks[13][1]], ["more", "waiting"]);
    const add = await run(`const r = $$("#side-tabs [data-new]")[0].getBoundingClientRect(); return [r.left - 12, r.top + r.height / 2]`);
    for (const type of ["mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type, x: add[0], y: add[1], button: "left", clickCount: 1 });
    await until(async () => assert.deepEqual(await run(`const root = $$("#side-tabs")[0]; return [root.dataset.right, root.dataset.left, root.querySelector("[aria-selected=true]").textContent]`), ["", "more", "agent number 1"]));
    await run(`$$("#side-tabs [role=tab]")[13].click(); many(14, 1)`);
    await shows(async () => { const { seen, left, right, add } = await at(); return [seen, left, right, add]; }, [true, "waiting", "", true]);
    const slid = () => run(`return $$("#side-tabs [role=tablist]")[0].scrollLeft`);
    await run(`$$("#side-tabs [role=tablist]")[0].scrollLeft = 0; many(14, 2); await framed()`);
    assert.equal(await slid(), 0, "whoever slides it is left alone");
    const [x, y] = await run(`const r = $$("#side-tabs [role=tablist]")[0].getBoundingClientRect(); return [r.x + 40, r.y + r.height / 2]`);
    await send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: 120 });
    await until(async () => assert.ok(await slid() > 0, "a wheel slides it too"));
    await resize(560, 420);
    await shows(async () => { const { seen, height, lines, add } = await at(); return [seen, height, lines, add]; }, [true, one.height, 1, true], "in the smallest window");
    await send("Emulation.clearDeviceMetricsOverride");
  });

  await scene("a terminal can have the whole window, and the way back is on the screen", async () => {
    await run(`window.counted = { waiting: 1 }`);
    await inTerminals("A", "B");
    const [before] = await until(async () => { const sizes = await called("terminal_size"); assert.equal(sizes.length, 1); return sizes; });
    assert.deepEqual(await inWhole(), [false, true, false]);
    const button = () => run(`const n = $$("#side-wide")[0]; return [n.checkVisibility(), n.textContent, n.getAttribute("aria-label")]`);
    assert.deepEqual(await button(), [true, "", "Use the whole window"]);
    await run(`calls.length = 0`);
    await click("#side-wide");
    assert.deepEqual([await inWhole(), await button()], [[true, false, true], [true, "Show board", "Show board"]]);
    const [after] = await until(async () => { const sizes = await called("terminal_size"); assert.equal(sizes.length, 1); return sizes; });
    assert.ok(after.cols > before.cols, `${before.cols}, ${after.cols}`);
    await run(`await wait(300); push({ id: "A", terminal: 1, status: "busy" }, { id: "B", terminal: 2 })`);
    assert.equal((await called("terminal_size")).length, 1, "one new size");
    await click("#side-tabs .tab:nth-child(2) [role=tab]");
    assert.deepEqual([await inWhole(), await run(`return $$("#side-name")[0].textContent`)], [[true, false, true], "B"], "also for the next one");
    await run(`on["settings-asked"]({ payload: null }); await wait(50)`);
    assert.deepEqual(await run(`return ["#settings", "#side"].map((what) => $$(what)[0].checkVisibility())`), [true, false], "Settings needs the room");
    await click("#settings-done");
    assert.deepEqual(await inWhole(), [true, false, true]);
    await click("#side-wide");
    assert.deepEqual(await inWhole(), [false, true, false]);
    await click("#side-wide");
    await click("#counts [data-state=waiting]");
    assert.deepEqual(await inWhole(), [false, true, false], "a click on a number asks for the board");
    await run(`$$("#counts [data-state=waiting]")[0].click()`);
    await click("#side-wide");
    await click("#side-close");
    assert.equal(await run(`return $$("#main")[0].checkVisibility()`), true);
    await choose(0);
    assert.deepEqual(await inWhole(), [false, true, false], "each time it is the user's choice");
    await resize(700);
    assert.equal((await button())[0], false, "in a narrow window it has all of it already");
    await send("Emulation.clearDeviceMetricsOverride");
    await run(`localStorage.clear()`);
  });

  await scene("a folder that is not there costs nobody their place", async () => {
    await run(`${team} openedByApp(1); openedByApp(2); push({ id: "B", terminal: 2 }, withSubs("A", 1))`);
    // The app looks for the folder, and by then the page has been drawn without the dialog and what was behind it.
    const tries = async () => {
      await run(`replies.open_here = () => new Promise((_, no) => setTimeout(() => no("noFolder"), 300)); $$("#new-error")[0].textContent = ""; $$("[data-new]")[0].click(); await wait(50); $$("#folder")[0].value = "/w/shpo"; $$("#new-start")[0].click()`);
      await until(async () => assert.match(await run(`return $$("#new")[0].open && $$("#new-error")[0].textContent`), /was not found/));
    };
    const side = () => run(`await wait(50); return $$("#side")[0].hidden ? null : [$$("#side-name")[0].textContent, $$("#side-state")[0].textContent]`);
    await tries();
    assert.equal(await side(), null, "there was nothing");
    await click("#new-cancel");
    await choose(1);
    await click("#side-wide");
    await until(async () => assert.equal(await focused(), "terminal"));
    await tries();
    const place = [[true, false, true], ["A", "Idle"], [["B", "idle", false], ["A", "idle", true]]];
    assert.deepEqual([await inWhole(), await side(), await tabs()], place, "what was there stands behind the dialog");
    await click("#new-cancel");
    assert.deepEqual([await inWhole(), await side(), await tabs()], place, "and is there without it");
    await until(async () => assert.equal(await focused(), "terminal"));
    await press("x");
    assert.deepEqual((await called("terminal_type")).map((c) => [c.id, c.text]), [[1, "x"]], "one can go on typing");
    await run(`$$("#say-text")[0].focus()`);
    await press("ab");
    await tries();
    await click("#new-cancel");
    assert.deepEqual([await focused(), (await sayBox())[0]], ["say-text", "ab"], "or on writing, and not to the terminal");
    // The conversation of a subagent, and Settings, are places too.
    await click("#side-subs-line");
    await click("#side-subs-list .pick");
    const reads = await until(async () => { const now = await under(); assert.equal(now[0], "to x1"); return now; });
    await tries();
    await until(async () => assert.deepEqual(await under(), reads));
    assert.equal(await run(`$$("#new-cancel")[0].click(); return $$("#side-back")[0].checkVisibility()`), true);
    await click("#side-back");
    await run(`on["settings-asked"]({ payload: "accounts" })`);
    await tries();
    await click("#new-cancel");
    assert.deepEqual(await settingsAt(), [true, "accounts"]);
    // Who has gone somewhere else by then stays there.
    await click("#settings-done");
    await run(`replies.open_here = () => new Promise((_, no) => { window.finish = () => no("noFolder"); }); $$("[data-new]")[0].click(); await wait(50); $$("#new-start")[0].click(); await wait(50); $$("#side-tabs [role=tab]")[0].click(); finish()`);
    await until(async () => assert.equal(await run(`return $$("#new")[0].open`), true));
    assert.deepEqual(await side(), ["B", "Idle"]);
  });

  await scene("a folder with a typing error can be corrected at once", async () => {
    await run(`push({ id: "A" }); $$(".bar [data-new]")[0].click(); await wait(50); $$("#tools input")[1].click(); $$("#folder")[0].value = "/w/sho"; $$("#folder")[0].focus()`);
    const refused = async (why, words) => {
      await run(`calls.length = 0; $$("#new-error")[0].textContent = ""; replies.open_here = () => new Promise((_, no) => setTimeout(() => no("${why}"), 300)); $$("#new-start")[0].click()`);
      await until(async () => assert.match(await run(`return $$("#new")[0].open && $$("#new-error")[0].textContent`), words));
    };
    await refused("noFolder", /was not found/);
    assert.equal(await focused(), "folder", "not the first tool, where an arrow key would choose another one");
    await strike("End", 35);
    await press("p");
    assert.deepEqual(await run(`return [$$("#folder")[0].value, $$("#tools input:checked")[0].value]`), ["/w/shop", "codex"]);
    await run(`calls.length = 0; replies.open_here = async () => 1; $$("#new-start")[0].click()`);
    await until(async () => assert.deepEqual((await called("open_here")).map(({ what }) => what.new.folder), ["/w/shop"]));
  });

  for (const mac of [true, false]) await scene(`the shortcuts, ${mac ? "on a Mac" : "on Windows"}`, async () => {
    await as(mac);
    const key = shortcutOn(mac);
    await run(`openedByApp(1); openedByApp(2); openedByApp(3, "shell"); push({ id: "A", terminal: 1 }, { id: "O" }, { id: "B", terminal: 2 }, plain(3)); addEventListener("keydown", (event) => { window.kept = event.defaultPrevented; })`);
    const goes = async (what, name, why = what) => {
      await key(what);
      await until(async () => assert.equal(await run(`return $$("#side-tabs [aria-selected=true]")[0]?.textContent`), name, why));
    };
    const lastLine = `(n) => n.title.split("\\n").at(-1)`;
    await goes("next", "A", "nothing was chosen yet");
    // Who points at something learns its keys.
    const written = (name) => (mac ? name.replace("Shift+", "⇧").replace("Cmd+", "⌘") : `Ctrl+Shift+${name.split("+").at(-1)}`);
    assert.deepEqual(await run(`return $$("#side-tabs [role=tab]").map(${lastLine})`), ["Cmd+1", "Cmd+2", "Cmd+3"].map(written));
    assert.equal(await run(`return $$("#side-tabs [data-new]")[0].title`), `New agent or terminal (${written("Cmd+T")})\nNext terminal (${written("Shift+Cmd+]")})\nPrevious terminal (${written("Shift+Cmd+[")})`);
    assert.equal(await run(`return $$("#say-text")[0].title`), `Message to A (${written("Cmd+L")})`);
    // On a Mac the menu of the app says it. Windows has no such menu.
    const settingsTitle = () => run(`return $$("#open-settings")[0].title`);
    assert.equal(await settingsTitle(), mac ? "" : "Settings (Ctrl+,)");
    await run(`on.newer({ payload: { version: "9.9.9", notes: "", percent: null } })`);
    assert.equal(await settingsTitle(), mac ? "Update to 9.9.9" : "Update to 9.9.9\nSettings (Ctrl+,)");
    await until(async () => assert.equal(await focused(), "terminal"));
    for (const [what, name] of [["next", "B"], ["next", "shop"], ["next", "A"], ["prev", "shop"], ["prev", "B"], ["nth:3", "shop"], ["nth:1", "A"], ["nth:9", "A"], ["nth:2", "B"]]) await goes(what, name);
    assert.equal(await focused(), "terminal");
    await key("wide");
    assert.deepEqual(await inWhole(), [true, false, true]);
    await goes("next", "shop");
    await terminalHasKeys();
    await key("wide");
    assert.deepEqual(await inWhole(), [false, true, false]);
    // A dialog has all keys. (Enter in one of its fields starts an agent, so that one is not tried.)
    await key("new");
    const open = () => run(`await wait(50); return $$("#new")[0].open`);
    assert.equal(await open(), true);
    for (const what of ["next", "nth:1", "say", "settings"]) await key(what);
    assert.deepEqual([await inWhole(), (await tabs())[2], (await settingsAt())[0]], [[false, true, false], ["shop", "open", true], false]);
    await strike("Escape", 27);
    assert.equal(await open(), false);
    // The message box, where there is one.
    await key("say");
    assert.equal(await focused(), "terminal", "a plain terminal has none");
    await goes("prev", "B");
    await key("say");
    assert.equal(await focused(), "say-text");
    // The other key for something new, here and in a terminal. With other keys held down it is not the window's: on a
    // Mac, Ctrl+N goes to the next line. (That is not really pressed: Chrome could open a window of its own.)
    const passes = (...held) => run(`return document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "n", code: "KeyN", ...${JSON.stringify(Object.fromEntries(held.map((one) => [one, true])))}, bubbles: true, cancelable: true }))`);
    const another = () => chord(mac ? "n" : "N", "KeyN", 78, mac ? CMD : CTRL + SHIFT);
    for (const held of mac ? [["ctrlKey"], ["metaKey", "shiftKey"]] : [["metaKey"], ["ctrlKey"]]) assert.deepEqual([await passes(...held), await open()], [true, false], held.join());
    await another();
    assert.equal(await open(), true);
    await strike("Escape", 27);
    assert.equal(await focused(), "say-text");
    await goes("nth:3", "shop");
    await terminalHasKeys();
    await another();
    assert.equal(await open(), true, "in a terminal too");
    await strike("Escape", 27);
    await goes("nth:2", "B");
    await run(`$$("#say-text")[0].focus()`);
    await run(`on["quit-asked"]({ payload: { open: 1, waiting: 0 } })`);
    await until(async () => assert.equal(await run(`return $$("#confirm")[0].open`), true));
    assert.deepEqual([await passes(...(mac ? ["metaKey"] : ["ctrlKey", "shiftKey"])), await open()], [true, false], "a question comes first");
    await strike("Escape", 27);
    await until(async () => assert.equal(await focused(), "say-text"));
    await press("ab");
    await goes("nth:1", "A");
    assert.equal(await focused(), "say-text", "who types there goes on there");
    await goes("nth:3", "shop");
    assert.equal(await focused(), "terminal", "unless there is none");
    await run(`$$("#search")[0].focus()`);
    await goes("nth:2", "B");
    assert.deepEqual([await focused(), (await sayBox())[0]], ["terminal", "ab"]);
    // On a Mac the menu of the app has this one, and must get it.
    await key("settings");
    assert.deepEqual([(await settingsAt())[0], await run(`return kept`)], [!mac, !mac]);
    await goes("nth:1", "A");
    assert.equal((await settingsAt())[0], false);
    await until(async () => assert.equal(await focused(), "terminal"));
    // While a character is chosen every key is part of that.
    await run(`const mods = ${mac ? "{ metaKey: true }" : "{ ctrlKey: true, shiftKey: true }"};
      for (const how of [{ isComposing: true }, { keyCode: 229 }]) document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "2", code: "Digit2", bubbles: true, cancelable: true, ...mods, ...how }))`);
    assert.equal((await tabs())[0][2], true);
    assert.deepEqual(await called("terminal_type"), [], "the programs in the terminals have heard nothing of all this");
    // And whatever is no shortcut is theirs.
    for (const [name, code, number] of [["c", "KeyC", 67], ["l", "KeyL", 76], ["n", "KeyN", 78], ["r", "KeyR", 82], ["t", "KeyT", 84]]) await chord(name, code, number, CTRL);
    if (mac) await chord("k", "KeyK", 75, CMD);
    assert.deepEqual((await called("terminal_type")).map((c) => c.text), ["\u0003", "\u000c", "\u000e", "\u0012", "\u0014"]);
    assert.equal(await open(), false, "nor does the window do something else with them");
    assert.deepEqual((await tabs())[0], ["A", "idle", true]);
    await send("Emulation.setUserAgentOverride", { userAgent: "" });
  });

  for (const mac of [true, false]) await scene(`Settings lists the shortcuts, ${mac ? "on a Mac" : "on Windows"}`, async () => {
    await as(mac);
    await run(`push(); on["settings-asked"]({ payload: "general" })`);
    const list = () => run(`await wait(50); const box = $$("#shortcuts")[0]; return [box.querySelector("h3").textContent, ...[...box.querySelectorAll(".pref")].map((r) => [r.querySelector("b").textContent, r.querySelector(".control").textContent]), box.lastElementChild.textContent]`);
    const keys = mac ? ["⌘T", "⌘N", "⇧⌘]", "⇧⌘[", "⌘1", "⌘9", "⇧⌘↩", "⌘L", "⌘,"] : ["Ctrl+Shift+T", "Ctrl+Shift+N", "Ctrl+Shift+]", "Ctrl+Shift+[", "Ctrl+Shift+1", "Ctrl+Shift+9", "Ctrl+Shift+Enter", "Ctrl+Shift+L", "Ctrl+,"];
    const written = (or, to) => [`${keys[0]} ${or} ${keys[1]}`, keys[2], keys[3], `${keys[4]} ${to} ${keys[5]}`, ...keys.slice(6)];
    const named = (names, or, to) => names.map((name, i) => [name, written(or, to)[i]]);
    const english = named(["New agent or terminal", "Next terminal", "Previous terminal", "Terminal 1 to 9", "Use the whole window", "Message box", "Settings"], "or", "to");
    assert.deepEqual(await list(), ["Keyboard shortcuts", ...english, "They work in a terminal too. Every other key belongs to the program in the terminal."]);
    assert.deepEqual(await run(`return $$("#shortcuts kbd").map((n) => n.textContent)`), keys, "each is a box of its own");
    await run(`window.changes = 0; new MutationObserver((all) => { changes += all.length; }).observe($$("#shortcuts")[0], { subtree: true, childList: true, characterData: true, attributes: true }); push(); push({ id: "A" })`);
    assert.equal(await run(`await wait(50); return changes`), 0, "it is not built again with the page");
    await run(`settings.lang = "zh"; push()`);
    const [title, ...rest] = await list();
    assert.deepEqual([title, rest.slice(0, -1)], ["鍵盤快速鍵", named(["開新 Agent 或 Terminal", "下一個 Terminal", "上一個 Terminal", "第 1 至第 9 個 Terminal", "用整個視窗顯示", "訊息欄", "設定"], "或", "至")]);
    await send("Emulation.setUserAgentOverride", { userAgent: "" });
  });

  await scene("a shortcut from the message box leads to the terminal of an agent that waits", async () => {
    await as(true);
    await inTerminals("A", "B");
    await run(`$$("#say-text")[0].focus()`);
    await press("ab");
    await run(`push({ id: "A", terminal: 1 }, { id: "B", terminal: 2, status: "waiting" })`);
    assert.equal(await focused(), "say-text", "the news about B takes nothing away");
    await shortcutOn(true)("nth:2");
    await isTabs([["A", "idle", false], ["B", "waiting", true]]);
    assert.deepEqual((await sayBox()).slice(0, 2), ["", false], "one cannot write to it now");
    await until(async () => assert.equal(await focused(), "terminal", "so the keys go to its terminal"));
    await press("1");
    assert.deepEqual((await called("terminal_type")).map((c) => [c.id, c.text]), [[2, "1"]], "and the answer arrives");
    await send("Emulation.setUserAgentOverride", { userAgent: "" });
  });

  await scene("an agent that begins to wait rings three times, and nothing moves for ever", async () => {
    const moves = () => run(`await wait(50); return document.getAnimations().map(({ animationName, effect }) => [animationName, effect.pseudoElement, effect.getComputedTiming().iterations, effect.getComputedTiming().duration])`);
    // Whatever this computer is set to: a build machine may ask for less motion.
    const motion = (value) => send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value }] });
    await motion("no-preference");
    await run(`push({ id: "A", job: "a" })`);
    assert.deepEqual(await moves(), []);
    await run(`push({ id: "A", job: "a", status: "waiting" })`);
    await until(async () => {
      const rings = await moves();
      const saw = await run(`return "the row is " + $$(".row")[0]?.dataset.state + ", less motion is " + matchMedia("(prefers-reduced-motion: reduce)").matches`);
      assert.deepEqual(rings, [["ring", "::after", 3, 1200]], `${saw}, and what moves is ${JSON.stringify(rings)}`);
    });
    await run(`document.getAnimations().forEach((a) => a.finish()); push({ id: "A", job: "a", status: "waiting", since: 1 })`);
    assert.deepEqual(await moves(), [], "it still waits, and is still");
    await motion("reduce");
    await run(`push({ id: "A", job: "a" }); await wait(50); push({ id: "A", job: "a", status: "waiting" })`);
    assert.deepEqual(await moves(), [], "not for someone who wants less motion");
    await run(`push({ id: "A", job: "a", subagentTotal: 1 }); on["settings-asked"]({ payload: "calls" }); await wait(50)`);
    const turns = () => run(`return [getComputedStyle($$(".switch i")[0]).transitionDuration, ($$("#settings-done")[0].click(), getComputedStyle($$(".subs-toggle")[0], "::before").transitionDuration)]`);
    assert.deepEqual(await turns(), ["0s", "0s"], "nor do a switch and an arrow turn slowly");
    await motion("no-preference");
    // Programs can ask for a cursor that blinks, in two ways.
    // xterm draws a cursor only in a terminal that has had the keys, which `bring` waits for.
    await run(`push({ id: "A", job: "a" }); await bring(0); show(0, "\\u001b[?12h\\u001b[1 qhello")`);
    await until(async () => assert.deepEqual(await run(`return [$$(".xterm-rows")[0].textContent.includes("hello"), $$(".xterm-cursor").length]`), [true, 1], "the terminal has drawn what came"));
    assert.deepEqual(await moves(), [], "nor a cursor");
  });

  await scene("the graphics processor draws the terminal that is on the screen, and no other one", async () => {
    await run(`graphics = true; window.draws = 0;
      const { drawElementsInstanced } = WebGL2RenderingContext.prototype;
      WebGL2RenderingContext.prototype.drawElementsInstanced = function (...all) { draws++; return drawElementsInstanced.apply(this, all); };
      window.contexts = new Set(); const known = HTMLCanvasElement.prototype.getContext;
      HTMLCanvasElement.prototype.getContext = function (kind, more) { const its = known.call(this, kind, more); if (kind === "webgl2" && its) contexts.add(its); return its; };
      openedByApp(1); openedByApp(2); push({ id: "A", terminal: 1 }, { id: "B", terminal: 2 }); show(0, "first"); show(1, "second")`);
    // For each terminal whether it is drawn so, and whether it has the elements that xterm makes by itself.
    const how = () => run(`return [$$(".term").map((n) => [n.querySelectorAll("canvas").length > 0, n.querySelectorAll(".xterm-rows").length > 0]), [...contexts].filter((its) => !its.isContextLost()).length]`);
    const [quick, plain] = [[true, false], [false, true]];
    await shows(how, [[plain, plain], 0], "nobody sees them");
    await run(`$$(".row .name")[0].click()`);
    await shows(how, [[quick, plain], 1]);
    await run(`$$(".row .name")[1].click()`);
    await shows(how, [[plain, quick], 1], "the first one gives back what it had");
    // It is as large as its place, whatever the width of a letter is now.
    const fits = () => run(`const [its, place] = [".xterm-screen", ".term"].map((what) => $$(what)[1].getBoundingClientRect()); return [place.width - its.width, place.height - its.height].map((rest) => rest >= 0 && rest < 50)`);
    await shows(fits, [true, true]);
    await run(`$$(".term")[1].querySelector("textarea").focus(); show(1, "\\u001b[?12h\\u001b[1 q and more"); await wait(400); draws = 0; show(1, "."); await till(() => draws); await wait(300); draws = 0; await wait(1500)`);
    assert.equal(await run(`return draws`), 0, "a cursor that a program wants to blink does not");
    await run(`look = { visible: false, front: false }; beat()`);
    await shows(how, [[plain, plain], 0], "a window that nobody sees holds none");
    await run(`look = {}; beat()`);
    await shows(how, [[plain, quick], 1]);
    // As after a sleep. xterm waits some seconds whether the system gives it back.
    await run(`[...contexts].at(-1).getExtension("WEBGL_lose_context").loseContext()`);
    await shows(how, [[plain, plain], 0]);
    await shows(() => run(`return screenText().includes("second and more.")`), true, "what it showed is still there");
    await shows(fits, [true, true]);
    await run(`$$(".row .name")[0].click()`);
    await shows(how, [[quick, plain], 1], "and the next one has it again");
    await run(`$$(".row .name")[1].click()`);
    await shows(how, [[plain, quick], 1]);
    assert.deepEqual(await run(`return broken`), []);
  });

  /** `on`: the user has a contrast theme of Windows. */
  const theme = async (on) => {
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "light" }, { name: "forced-colors", value: on ? "active" : "none" }] });
    await shows(() => run(`return matchMedia("(forced-colors: active)").matches`), on);
  };
  const themed = `${accounts} madeAccounts[1].limits = [limit(300, 75)]; settings.updates = false; settings.showUse = "all"; window.counted = { working: 2, waiting: 1, idle: 1 }; push({ id: "A", status: "busy" }, { id: "B", status: "busy", account: "work" });`;
  await scene("with a contrast theme of Windows a switch, a lamp and a bar still show how things are", async () => {
    await run(`${themed} on["settings-asked"]({ payload: "calls" })`);
    /** The colours of a switch that is off and of one that is on, of the lamps, and of the bars. */
    const colours = () => run(`return ["#settings-body [role=switch]", "#counts .lamp", "#usage .meter b"].map((what, i) => $$(what).slice(0, i ? 3 : 2).map((n) => getComputedStyle(n).backgroundColor))`);
    await theme(false);
    const plain = await colours();
    assert.deepEqual(plain.map((one) => new Set(one).size), [2, 3, 3], `each has its own: ${plain.join(" ")}`);
    await theme(true);
    await shows(colours, plain, "and keeps it");
    await send("Emulation.setEmulatedMedia", { features: [] });
  });

  await scene("with a contrast theme of Windows what is chosen has the colours of the theme for that", async () => {
    await run(`${themed} $$(".row .name")[0].click(); $$("#counts .chip")[0].click()`);
    await theme(true);
    /** Of each of these: whether it is chosen, and whether it and all its words look like that. */
    const looks = (what) => run(`const probe = document.body.appendChild(document.createElement("i")); probe.style.cssText = "forced-color-adjust: none; background: Highlight; color: HighlightText";
      const { backgroundColor, color } = getComputedStyle(probe); probe.remove();
      return $$("${what}").map((n) => [n.matches(".chosen, [aria-pressed=true], [aria-current]"), getComputedStyle(n).backgroundColor === backgroundColor && [n, ...n.querySelectorAll("*")].filter((n) => n.textContent).every((n) => getComputedStyle(n).color === color)].join())`);
    const [yes, no] = ["true,true", "false,false"];
    await shows(() => looks("#counts .chip"), [yes, no, no]);
    await shows(() => looks("#board .row"), [yes, no]);
    await run(`on["settings-asked"]({ payload: "general" })`);
    await shows(() => looks("#settings-nav button"), [yes, no, no, no, no, no, no, no]);
    await shows(async () => [...new Set(await looks("#settings-body .seg button"))].sort(), [no, yes]);
    await send("Emulation.setEmulatedMedia", { features: [] });
  });

  await scene("text from a session is never HTML", async () => {
    const seen = await run(`const x = "<img src=x onerror=window.hacked=1><b>hi</b>";
      // What an agent said is read as markdown: its marks make elements, and its words stay words in each of them.
      const marked = ["a", "\`\`\`" + x, x, "\`\`\`", "# " + x, "- " + x, "> " + x, "| " + x + " |", "|---|", "| **" + x + "** \`" + x + "\` |", "[" + x + "](javascript:window.hacked=1) ![" + x + "](https://example.invalid/p.png)"].join("\\n");
      replies.talk = async () => [[1, 1], [{ who: "you", text: x, at: 1 }, { who: "agent", text: marked, at: 2 }, { who: "tool", text: x + "  " + x, at: 3 }]];
      const { ask } = asks("t", x, x);
      push({ id: x, cwd: x, status: "waiting", doing: { text: x, at: 1 }, ask: { ...ask, questions: [{ text: x, multi: false, choices: [{ label: x, description: x }] }] },
        subagents: [{ id: x, type: x, description: x, model: x, state: "running", lastAt: 1, doing: { text: x, at: 1 } }], subagentTotal: 1, subagentRunning: 1 });
      await wait(50); $$(".row .name")[0].click(); await wait(200); const turns = $$(".turn").length;
      $$(".row .subs-toggle")[0].click(); $$("#side-subs-line")[0].click(); $$("#side-subs-list .pick")[0].click(); await wait(200);
      const drawn = $$("#sub-talk :is(h3, li, blockquote p, th, td strong, td code, .code pre, .link, .ran b, .ran span)").map((n) => n.textContent === x);
      return [$$("img").length, window.hacked ?? 0, turns, $$("#sub-talk .turn").length, $$(".sub .name, #side-sub-name").map((n) => n.textContent === x), drawn, $$(".talk :is(a, b:not(.ran > b), script, [href], [src], [onerror])").length]`);
    assert.deepEqual(seen, [0, 0, 3, 3, [true, true, true], Array(11).fill(true), 0]);
    // The strip has the name while it runs, and also after that.
    const strip = await run(`const x = "<img src=x onerror=window.hacked=1><b>hi</b>", tab = () => [$$("#side-tabs .tab-name")[0].textContent === x, $$("#side-tabs [role=tab]")[0].dataset.state];
      openedByApp(1); push({ id: x, cwd: x, terminal: 1 }); $$(".row .name")[0].click(); await wait(100); const runs = tab();
      on["terminal-ended"]({ payload: 1 }); push({ id: "O" }); await wait(100);
      return [$$("img").length, window.hacked ?? 0, runs, tab()]`);
    assert.deepEqual(strip, [0, 0, [true, "idle"], [true, "ended"]]);
  });

  if (shots) for (const lang of ["en", "zh"]) for (const look of ["light", "dark"]) await scene(`pictures: ${lang}, ${look}`, async () => {
    const picture = async (moment) => {
      await run(`await wait(250)`);
      writeFileSync(join(shots, `${moment}-${lang}-${look}.png`), Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    };
    const [r, g, b] = look === "dark" ? [43, 43, 46] : [236, 236, 238]; // about what the glass of a Mac window looks like
    await send("Emulation.setDefaultBackgroundColorOverride", { color: { r, g, b, a: 1 } });
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: look }] });
    await resize(1280);
    await run(`settings.lang = "${lang}"; ${accounts} const now = Date.now();
      madeAccounts[0].email = "me@example.com"; Object.assign(madeAccounts[1], { email: "me@work.example", plan: "team", limits: [limit(300, 75), limit(10080, 20)] });
      madeAccounts.push({ ...madeAccounts[2], id: "antigravity", tool: "antigravity", plan: "", limits: [{ ...limit(10080, 3), models: "Gemini" }, { ...limit(10080, 0), models: "Claude and GPT" }] });
      window.counted = { working: 2, waiting: 1, idle: 1, stalled: 1 };
      window.fill = () => push({ id: "fix the login page", status: "waiting", since: now - 95000, startedAt: now - 4e6, terminal: 1, ...asks("t", "Bash", "npm test -- --run login") },
        { id: "new checkout", status: "busy", since: now - 40000, startedAt: now - 9e6, doing: { text: "Edit src/cart.ts", at: now - 3000 }, meter: { used: 84000, window: 200000 } },
        { id: "read the logs", tool: "codex", status: "busy", since: now - 8000, startedAt: now - 5e5, doing: { text: "rg timeout logs/", at: now - 1000 } },
        { id: "write the notes", status: "idle", since: now - 600000, startedAt: now - 7e6, doing: { text: "The notes are ready.", at: now - 600000 } },
        { id: "old import", kind: "background", job: "j", status: "blocked", pid: null, startedAt: now - 9e7 });
      fill()`);
    await picture("board");
    await run(`$$("#filter-open")[0].click(); $$("#filters .chip")[0].click()`);
    await picture("filter");
    await run(`$$("#filter-clear")[0].click(); $$("#filter-open")[0].click()`);
    await run(`Object.assign(settings, { showUse: "all", showTimes: true }); fill()`);
    await picture("board-all");
    await run(`Object.assign(settings, { showUse: "off", showStep: false, showTimes: false, showMeter: false }); fill()`);
    await picture("board-least");
    await run(`Object.assign(settings, { showUse: "limit", showStep: true, showMeter: true }); push()`);
    await picture("empty");
    await run(`paths = { claude: paths.claude }; push()`);
    await picture("empty-one-tool");
    await run(`window.had = paths; paths = {}; push()`);
    await picture("empty-no-tool");
    await run(`paths = had; settings.showUse = "all"; fill()`);
    // The bar, with four accounts and with one.
    for (const [name, list] of [["bar", "madeAccounts"], ["bar-one-account", "madeAccounts.slice(0, 1)"]]) {
      await run(`window.kept = madeAccounts; madeAccounts = ${list}; fill()`);
      for (const [size, width] of [["wide", 1280], ["middle", 900], ["narrow", 560]]) {
        await resize(width, 420);
        await picture(`${name}-${size}`);
      }
      await run(`madeAccounts = kept; fill()`);
    }
    await run(`settings.showUse = "limit"; fill()`);
    await resize(1280);
    // How the plans run: limits that began at different times, one ahead of its time and one behind it.
    await run(`window.hadAccounts = JSON.stringify(madeAccounts); const of = (minutes, percent, left, more) => ({ minutes, percent, resetsAt: Date.now() / 1000 + left, ...more });
      const limits = [[of(300, 43, 5400), of(10080, 91, 250000)], [of(300, 75, 12600), of(10080, 20, 430000)], [of(10080, 14, 380000)], [of(10080, 3, 500000, { models: "Gemini" }), of(10080, 0, 500000, { models: "Claude and GPT" })]];
      madeAccounts.forEach((one, i) => { one.limits = limits[i] ?? []; }); fill(); $$("#usage")[0].click()`);
    await picture("use");
    await resize(560, 720);
    await picture("narrow-use");
    await resize(1280);
    await run(`$$("#use")[0].close(); madeAccounts = JSON.parse(hadAccounts); settings.showUse = "off"; fill()`);
    await picture("bar-word");
    await run(`settings.showUse = "limit"; fill()`);
    await click("#open-settings");
    const ids = await run(`return $$("#settings-nav button").map((n) => n.dataset.key)`);
    for (const id of ids) {
      await run(`$$("#settings-nav [data-key=${id}]")[0].click()`);
      await picture(`settings-${id}`);
    }
    await run(`$$("#settings-nav [data-key=accounts]")[0].click(); $$("#settings-body")[0].scrollTop = 1e4`);
    await picture("accounts-end");
    await run(`$$("#settings-nav [data-key=about]")[0].click(); on.newer({ payload: { version: "9.9.9", notes: "", percent: null } })`);
    await picture("about-newer");
    await resize(560, 720);
    for (const id of ids) {
      await run(`$$("#settings-nav [data-key=${id}]")[0].click()`);
      await picture(`narrow-settings-${id}`);
    }
    // In the smallest window, from the top and at the end. One tool is in a folder with a long name.
    await run(`paths.gemini = "/opt/${"a-folder-with-a-long-name/".repeat(5)}bin/gemini"; fill()`);
    await resize(560, 420);
    for (const id of ["agents", "phone", "general"]) {
      await run(`$$("#settings-nav [data-key=${id}]")[0].click()`);
      await picture(`smallest-${id}`);
      await run(`$$("#settings-body")[0].scrollTop = 1e4`);
      await picture(`smallest-${id}-end`);
    }
    await resize(1280);
    await run(`$$("#settings-nav [data-key=agents]")[0].click()`);
    await picture("agents-long-path");
    await run(`settings.phoneNew = true; $$("#settings-nav [data-key=phone]")[0].click(); fill(); $$("#settings-body [role=switch]")[0].focus()`);
    await strike("Shift", 16);
    await picture("phone-on");
    await run(`$$("#settings-done")[0].click(); $$("[data-new]")[0].click(); $$("#folder")[0].value = "/w/shop"`);
    await picture("new-phone");
    await resize(560, 420);
    await picture("smallest-new-phone");
    await run(`settings.phoneNew = false; delete paths.gemini; $$("#new-cancel")[0].click(); fill()`);
    await resize(560, 720);
    await picture("narrow-board");
    await resize(1280);
    await run(`$$(".row .name")[1].click(); await wait(50)`);
    await picture("side-board");
    await run(`on["settings-asked"]({ payload: "accounts" })`);
    await picture("side-accounts");
    // The message box.
    const type = (value) => run(`const box = $$("#say-text")[0]; box.value = ${JSON.stringify(value)}; box.dispatchEvent(new Event("input", { bubbles: true })); box.focus()`);
    const now = { id: "fix the login page", terminal: 1 };
    await run(`$$("#settings-done")[0].click(); openedByApp(1); show(0, "● The form now keeps what was typed when the server is slow.\\n  12 tests pass.\\n\\n────────────────────\\n❯ "); push(${JSON.stringify(now)}); await wait(50); $$(".row .name")[0].click()`);
    await picture("say-empty");
    await type("Add a test for the slow server:\n- no answer for ten seconds\n- then an answer that is wrong");
    await picture("say-draft");
    // With a picture of the screen, a folder and a file attached. The picture is one that a program has drawn.
    await run(`${attaching} window.png = new Uint8Array(await (await new Promise((done) => { const sheet = Object.assign(document.createElement("canvas"), { width: 960, height: 600 }), pen = sheet.getContext("2d");
        pen.fillStyle = "#f4f5f7"; pen.fillRect(0, 0, 960, 600); pen.fillStyle = "#1f2430"; pen.fillRect(0, 0, 960, 56); pen.fillStyle = "#ffffff"; pen.fillRect(60, 110, 840, 400);
        pen.fillStyle = "#c2343f"; pen.font = "600 30px sans-serif"; pen.fillText("The server did not answer in time", 100, 190);
        pen.fillStyle = "#59606d"; pen.font = "22px sans-serif"; pen.fillText("login.test.ts, line 42", 100, 240); pen.fillStyle = "#2f6fed"; pen.fillRect(100, 300, 220, 56); sheet.toBlob(done, "image/png"); })).arrayBuffer());
      window.insideOf = () => ({ names: [...["components", "pages", "styles"].map((name) => ({ name, folder: true })), ...["cart.ts", "login.test.ts", "login.ts", "速度.ts"].map((name) => ({ name, folder: false }))], more: 0 });
      replies.attached = async ({ paths }) => paths.map((path) => about(path, path.endsWith(".png") ? "picture" : path.includes(".") ? "file" : "folder", path.endsWith(".png") ? 184000 : 2300));
      drop("/w/shop/Screenshot 2026-12-31 at 20.52.59.png", "/w/shop/src", "/w/shop/notes.md")`);
    await picture("say-files");
    await run(`$$("#say-files .file-open")[0].click()`);
    await picture("look-picture");
    await run(`$$("#look .btn.go")[0].click(); $$("#say-files .file-open")[1].click()`);
    await picture("look-folder");
    await run(`$$("#look .btn.go")[0].click(); on["tauri://drag-enter"]({ payload: { paths: ["/w/shop/a.png"], position: { x: 1, y: 1 } } })`);
    await picture("say-drop");
    await resize(560, 720);
    await picture("narrow-say-files");
    await resize(1280);
    await run(`on["tauri://drag-leave"]({ payload: null }); for (const off of $$("#say-files .file-off")) off.click()`);
    await run(`push({ ...${JSON.stringify(now)}, ...asks("t", "Bash", "npm test") })`);
    await picture("say-asking");
    await run(`replies.say = () => new Promise((sent) => { window.answered = sent; }); push(${JSON.stringify(now)}); $$("#say-send")[0].click()`);
    await picture("say-on-its-way");
    await run(`answered()`);
    await type("Add a test for the slow server");
    await run(`replies.say = () => Promise.reject("unsent"); $$("#say-send")[0].click()`);
    await picture("say-unsent");
    await resize(560, 720);
    await picture("narrow-say-unsent");
    await resize(1280);
    // A conversation with all that an agent writes: a heading, a table, lists, code, a link, and more steps than are shown.
    const report = ["## What I found", "", "The cart is saved in **one place**, and the test fails because of the slow server:", "", "| File | What it does | Tests |", "|---|---|--:|",
      "| `src/cart.ts` | saves the cart with `saveCart(items)` | 12 |", "| `src/login.ts` | waits for the server, **without a limit** | 3 |", "| `src/速度.ts` | 量度伺服器的回應時間 | 0 |", "",
      "### What I would do", "", "1. Give the wait a limit of *five seconds*.", "2. Add a test for the slow server:", "   - one that answers late", "   - one that never answers", "3. Run it:", "",
      "```sh", "npm test -- --run login", "```", "", "> The notes are in [the handbook](https://example.com/handbook)."].join("\n");
    const step = (text, at) => ({ who: "tool", text, at });
    const turns = [{ who: "you", text: "Why does the login test fail? Say which file and which line.", at: 1 }, step("Grep  saveCart", 2), step("Read  /w/shop/src/cart.ts", 3), step("Read  /w/shop/src/login.ts", 4),
      step("Bash  npm test -- --run login", 5), step("Read  /w/shop/src/速度.ts", 6), step("Grep  timeout", 7), { who: "agent", text: report, at: 8 }, { who: "you", text: "Do it.", at: 9 }, step("Edit  /w/shop/src/login.ts", 10),
      { who: "agent", text: "Done: the wait ends after five seconds, and `npm test` passes.", at: 11 }];
    await run(`replies.talk = async ({ seen }) => (seen ? null : [[1, 1], ${JSON.stringify(turns)}]); push({ id: "new checkout" }); await wait(50); $$(".row .name")[0].click()`);
    await picture("say-outside");
    await run(`$$("#talk")[0].scrollTop = 0`);
    await picture("talk");
    await run(`$$("#side-wide")[0].click(); await wait(50); $$("#talk")[0].scrollTop = 0`);
    await picture("talk-wide");
    await run(`$$("#side-wide")[0].click()`);
    await resize(560, 720);
    await run(`$$("#talk")[0].scrollTop = 0`);
    await picture("narrow-talk");
    await resize(1280);
    // The subagents beside the terminal.
    await run(`${team} const about = { model: "sonnet", lastAt: Date.now() - 4000 };
      window.crew = [sub("s1", "running", { ...about, type: "Explore", description: "Find where the cart is saved", doing: { text: "Grep saveCart", at: 1 } }), sub("s2", "running", { description: "Write a test for the slow server", lastAt: Date.now() - 21000, doing: { text: "Bash npm test -- --run login", at: 1 } }),
        sub("s3", "quiet", { ...about, type: "code-reviewer", description: "Read the change once more, with a name that is much longer than the line has room for", lastAt: Date.now() - 9e5 }), sub("s4", "finished", { description: "Look at the colours", lastAt: Date.now() - 4e6 })];
      replies.talk = async ({ sub }) => [[1, sub ? 1 : 2], [{ who: "you", text: "Find where the cart is saved, and say which file and which line.", at: 1 }, { who: "tool", text: "Grep  saveCart", at: 2 }, { who: "tool", text: "Read  /w/shop/src/cart.ts", at: 3 }, { who: "agent", text: "The cart is saved in one place:\\n\\n\`\`\`\\nsrc/cart.ts:42  saveCart(items)\\n\`\`\`\\nNothing else writes it.", at: 4 }]];
      window.show4 = () => push({ ...withSubs("fix the login page", 1, crew), status: "busy", meter: { used: 84000, window: 200000 } }, { id: "write the notes" }); show4(); await wait(50); $$(".row .name")[0].click(); $$("#say-text")[0].blur()`);
    await picture("subs-closed");
    const smallest = async (name) => { await resize(560, 420); await picture(name); await resize(1280); };
    const again = (show) => run(`if ($$("#side-subs-line")[0].getAttribute("aria-expanded") === "true") $$("#side-subs-line")[0].click(); ${show}; $$("#side-subs-line")[0].click()`);
    await run(`window.showSome = (list, total) => push({ ...withSubs("fix the login page", 1, list, total), status: "busy" });
      window.many = [...crew, ...Array.from({ length: 16 }, (_, i) => sub("m" + i, "finished", { description: "Check page " + (i + 1) }))]`);
    await again(`showSome([crew[3]])`);
    await picture("subs-one-finished");
    await again(`showSome([crew[0]])`);
    await picture("subs-one");
    await smallest("smallest-subs-one");
    await run(`showSome(many, 31)`);
    await picture("subs-one-then-many");
    await again(`show4()`);
    await smallest("smallest-subs-open");
    await run(`$$(".row .subs-toggle")[0].click()`);
    await picture("subs-open");
    await run(`$$("#side-subs-line")[0].focus()`);
    await strike("Tab", 9);
    await picture("subs-focus");
    await run(`$$("#side-subs-list .pick")[0].click(); await wait(100)`);
    await picture("subs-talk");
    await resize(560, 720);
    await picture("narrow-subs-talk");
    await run(`$$("#side-back")[0].click()`);
    await picture("narrow-subs-open");
    await resize(1280);
    await again(`showSome(many, 31)`);
    await smallest("smallest-subs-many");
    await run(`$$("#side-subs-list")[0].scrollTop = 1e4`);
    await picture("subs-many");
    await run(`$$("[data-new]")[0].click(); await wait(50); $$("#folder")[0].value = "/w/shop"; $$("#first")[0].value = "Read the notes in docs, then say what is missing."; $$("#first")[0].focus()`);
    await picture("first-message");
    // A plain terminal, and the strip.
    await run(`$$("#tools input").at(-1).click()`);
    await picture("new-terminal");
    await run(`$$("#new-cancel")[0].click(); openedByApp(2, "shell"); show(1, "~/w/shop % git status\\nOn branch main\\nnothing to commit, working tree clean\\n~/w/shop % ");
      window.few = (...more) => push({ id: "fix the login page", terminal: 1, status: "busy" }, plain(2, { startedAt: Date.now() - 9e5 }), ...more, { id: "write the notes" }); few(); await wait(50); $$("#side-tabs [role=tab]")[1].click()`);
    await picture("plain");
    // A file is dragged over it: it has no message box, so it takes the file itself.
    await run(`on["tauri://drag-enter"]({ payload: { paths: ["/w/shop/a.png"], position: { x: 1, y: 1 } } })`);
    await picture("plain-drop");
    await run(`on["tauri://drag-leave"]({ payload: {} })`);
    // An agent in it asks something, beside one in a terminal of its own.
    await run(`openedByApp(20, "shell"); openedByApp(21, "shell"); openedByApp(22); push({ id: "fix the login page", terminal: 20, since: Date.now() - 95000, ...asks("t1", "Bash", "npm test -- --run login") },
      { id: "new checkout", terminal: 21, since: Date.now() - 60000, status: "waiting", ask: { id: "t2", kind: "question", tool: "", text: "", shown: "", simple: true, questions: [{ text: "Where should the cart be saved?", multi: false, choices: [{ label: "In the browser", description: "Quick, and only on this computer" }, { label: "On the server", description: "Also on the phone" }] }] } },
      { id: "read the logs", tool: "codex", terminal: 22, since: Date.now() - 30000, ...asks("t3", "Bash", "rg timeout logs/") }, plain(2, { startedAt: Date.now() - 9e5 })); await wait(50)`);
    await picture("plain-asks");
    await run(`for (const id of [20, 21, 22]) { on["terminal-ended"]({ payload: id }); } few(); await wait(50); for (let i = 0; i < 3; i++) $$("#side-tabs [data-state=ended] + button")[0].click(); $$("#side-tabs [role=tab]")[1].click()`);
    await run(`openedByApp(3); openedByApp(4); few({ id: "new checkout", terminal: 3, status: "waiting" }, { id: "read the logs", tool: "codex", terminal: 4 }); await wait(50); on["terminal-ended"]({ payload: 4 }); show(3, "To continue this session, run codex resume 0199\\n"); few({ id: "new checkout", terminal: 3, status: "waiting" })`);
    await picture("tabs-some");
    await run(`$$("#side-tabs [data-state=ended]")[0].click()`);
    await picture("tabs-ended");
    await run(`$$("#side-tabs [role=tab]")[1].focus()`);
    await strike("ArrowRight", 39);
    await picture("tabs-focus");
    await run(`$$("#side-tabs [role=tab]")[0].click(); await wait(50); $$("#side-wide")[0].click()`);
    await picture("whole-window");
    await run(`for (let id = 5; id <= 16; id++) openedByApp(id);
      window.lots = (waits) => few(...Array.from({ length: 12 }, (_, i) => ({ id: "agent " + (i + 1) + (i % 3 ? "" : " with a name that has no room"), terminal: i + 5, status: i === waits ? "waiting" : i % 2 ? "busy" : "idle" }))); lots(11)`);
    await picture("whole-window-many");
    await run(`$$("#side-wide")[0].click()`);
    await picture("tabs-many");
    await run(`$$("#side-tabs [role=tab]").at(-6).click(); lots(0)`);
    await picture("tabs-many-middle");
    await resize(560, 720);
    await picture("narrow-tabs-many");
    await smallest("smallest-tabs-many");
    await run(`$$("#side-tabs [role=tab]")[1].click()`);
    await smallest("smallest-plain");
    // The shortcuts, as they are written on each system.
    for (const mac of [true, false]) {
      await as(mac);
      await run(`settings.lang = "${lang}"; push(); on["settings-asked"]({ payload: "general" })`);
      await picture(`shortcuts-${mac ? "mac" : "windows"}`);
      await resize(560, 420);
      await run(`$$("#settings-body")[0].scrollTop = 1e4`);
      await picture(`smallest-shortcuts-${mac ? "mac" : "windows"}`);
      await resize(1280);
    }
    await send("Emulation.setUserAgentOverride", { userAgent: "" });
  });

  // What depends on how many tools this computer has.
  if (shots) for (const [lang, look] of [["en", "light"], ["zh", "dark"], ["zh", "light"]]) await scene(`pictures of several accounts: ${lang}, ${look}`, async () => {
    const picture = async (moment) => {
      await run(`await wait(250)`);
      writeFileSync(join(shots, `${moment}-${lang}-${look}.png`), Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    };
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: look }] });
    await run(`paths = { ...paths, kimi: "/h/bin/kimi", opencode: "/h/bin/opencode", copilot: "/h/bin/copilot", cursor: "/h/bin/cursor-agent", muse: "/h/bin/muse" }; settings.lang = "${lang}"; ${limits}
      Object.assign(madeAccounts[1], { email: "shop@example.com", label: "Shop", shares: true, limits: [{ ...limit(300, 12), resetsAt: at(1, 9) }] });
      madeAccounts.splice(2, 0, { ...madeAccounts[1], id: "claude@lab", name: "lab", label: "", same: "work" }, { ...madeAccounts[1], id: "claude@cswap-2", name: "cswap-2", label: "", watched: true, email: "jo@example.com" });
      madeAccounts.push({ ...madeAccounts[0], id: "kimi", tool: "kimi", limits: [], plan: "", signedIn: null }, { ...madeAccounts[0], id: "kimi@work", tool: "kimi", name: "work", limits: [], plan: "", signedIn: null, chosen: false });
      Object.assign(madeAccounts[0], { near: { percent: 92, until: at(0, 23, 59) }, next: "work" });
      openedByApp(1); push({ id: "A", terminal: 1 }); $$(".row .name")[0].click()`);
    await picture("accounts-near");
    await run(`$$("#side-close")[0].click(); on["settings-asked"]({ payload: "accounts" })`);
    for (const width of [1280, 560]) {
      await resize(width);
      await picture(`accounts-${width}`);
      await run(`$$("#settings-body")[0].scrollTop = 1e6`);
      await picture(`accounts-more-${width}`);
      await run(`$$("#settings-body")[0].scrollTop = 0; $$("#account-add")[0].click()`);
      await picture(`another-${width}`);
      await run(`$$("#another")[0].close(); $$(".account")[2].querySelectorAll("button")[1].click()`);
      await picture(`manage-${width}`);
      await run(`$$("#manage")[0].close()`);
    }
  });

  if (shots) for (const lang of ["en", "zh"]) for (const look of ["light", "dark"]) await scene(`pictures of the tools: ${lang}, ${look}`, async () => {
    const [r, g, b] = look === "dark" ? [43, 43, 46] : [236, 236, 238];
    await send("Emulation.setDefaultBackgroundColorOverride", { color: { r, g, b, a: 1 } });
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: look }] });
    await run(`localStorage.setItem("folders", JSON.stringify(["shop", "notes", "the-website", "bookkeeping", "photos", "old-shop"].map((name) => "/h/projects/" + name))); localStorage.setItem("tool", "claude"); window.old = true`);
    await send("Page.reload");
    await until(async () => assert.ok(await run(`return !window.old && Boolean(window.on?.["quit-asked"])`)));
    await run(`settings.lang = "${lang}"; madeAccounts = [{ id: "claude", tool: "claude", name: "", email: "me@example.com", plan: "Max", limits: [], chosen: true, signedIn: true, at: 1 }];
      window.have = (ids) => { paths = Object.fromEntries(ids.map((id) => [id, "/h/.local/bin/" + id])); push({ id: "fix the login page" }, { id: "write the notes" }); }`);
    const all = table.map(([id]) => id);
    const at = async (name, before = async () => {}) => {
      for (const [width, height] of [[1280, 820], [1000, 600], [560, 420]]) {
        await resize(width, height);
        await before();
        await run(`await wait(250)`);
        writeFileSync(join(shots, `${name}-${width}-${lang}-${look}.png`), Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
      }
    };
    await run(`have([]); on["settings-asked"]({ payload: "agents" })`);
    for (const [name, ids] of [["none", []], ["two", all.slice(0, 2)], ["all", all]]) {
      await run(`have(${JSON.stringify(ids)})`);
      await at(`tools-${name}`, () => run(`$$("#settings-body")[0].scrollTop = 0`));
      await at(`tools-${name}-end`, () => run(`$$("#settings-body")[0].scrollTop = 1e4`));
    }
    await run(`$$("#settings-done")[0].click()`);
    for (const [name, ids] of [["few", all.slice(0, 2)], ["many", all.slice(0, 9)]]) for (const on of [true, false]) {
      await run(`settings.phoneNew = ${on}; have(${JSON.stringify(ids)}); $$("[data-new]")[0].click()`);
      await at(`new-${name}-${on ? "phone" : "plain"}`);
      await run(`$$("#outside")[0].click()`);
      if (on) await at(`new-${name}-outside`);
      await run(`$$("#outside")[0].click(); $$("#new-cancel")[0].click()`);
    }
    await run(`localStorage.removeItem("folders")`);
  });

  // What the app finds and does by itself.
  if (shots) for (const lang of ["en", "zh"]) for (const look of ["light", "dark"]) await scene(`pictures of the idle ones: ${lang}, ${look}`, async () => {
    const [r, g, b] = look === "dark" ? [43, 43, 46] : [236, 236, 238];
    await send("Emulation.setDefaultBackgroundColorOverride", { color: { r, g, b, a: 1 } });
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: look }] });
    const at = async (name, before = "", sizes = [[1280, 820], [560, 420]]) => {
      for (const [width, height] of sizes) {
        await resize(width, height);
        await run(`${before}; await wait(250)`);
        writeFileSync(join(shots, `${name}-${width}-${lang}-${look}.png`), Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
      }
    };
    const top = `$$("#settings-body")[0].scrollTop = 0`, end = `$$("#settings-body")[0].scrollTop = 1e4`;
    await run(`${resting} ${accounts} settings.lang = "${lang}"; const now = Date.now();
      window.counted = { working: 1, waiting: 0, idle: 3 };
      window.busy = { id: "new checkout", tool: "codex", status: "busy", since: now - 40000, startedAt: now - 9e6, doing: { text: "Edit src/cart.ts", at: now - 3000 } };
      window.one = ["fix the login page", 134, 640, { cwd: "/h/projects/shop" }];
      window.some = [one, ["write the notes", 47, 1310, { runs: ["next-server"], cwd: "/h/projects/notes" }], ["read the logs", 12, 200, { runs: ["tail", "git", "node", "sleep", "a-program-with-a-long-name"], tool: "codex", cwd: "/h/projects/shop" }]];
      const long = "look for every place where the price is rounded, and say in one table which of them round up and which round down".repeat(2);
      window.many = [["the oldest one", 1500, 2150, { tool: "antigravity" }], [long, 600, 640, { cwd: "/h/" + "a-folder-with-a-long-name/".repeat(5) }], ["a-name-without-any-space-that-is-much-longer-than-the-line-has-room-for-in-a-small-window", 200, 900, { account: "work" }], ...some, ...Array.from({ length: 9 }, (_, i) => ["agent " + (i + 1), 29 - i, 310 + i])];
      const entry = (minutes, name, tool, folder, why, kind = "unsent") => ({ at: now - minutes * 60_000, kind, name, tool, folder, why });
      window.entries = [entry(5, "fix the login page", "claude", "/h/projects/shop", "asking"), entry(90, "", "codex", "/h/projects/notes", "notIdle"), entry(1500, long, "claude", "/h/" + "a-folder-with-a-long-name/".repeat(5), "unsent"),
        entry(3000, "read the logs", "codex", "/h/projects/shop", "", "started"), ...["taken", "noLine", "gone", "notIdle"].flatMap((why, i) => [1, 2, 3, 4].map((n) => entry(5000 * n + 900 * i, "agent " + n, "claude", "/h/projects/shop", why)))];
      window.did = (list) => { replies.activity = async () => list; on.noted({ payload: null }); };
      rest(); board(busy)`);
    await at("idle-word-none");
    await run(`openedByApp(1); rest(...some); board(busy)`);
    await at("idle-word");
    await run(`$$("#idle")[0].focus()`);
    await strike("Shift", 16);
    await at("idle-word-focus", "", [[560, 420]]);
    await resize(1280);
    await run(`$$(".row .name")[0].click()`);
    await at("idle-word-beside", "", [[1280, 820], [900, 600]]);
    // With a word in the search, in the windows where there is little room for it.
    await run(`openedByApp(99); window.crowd = (count) => { rest(...Array.from({ length: count }, (_, i) => ["agent " + (i + 1), 95 - i, 510])); board({ ...busy, terminal: 99 }, { id: "write the notes" }); $$("#search")[0].value = "${lang === "zh" ? "登入頁" : "login"}"; };
      crowd(0); await till(() => $$(".row").length === 2); $$(".row .name").find((n) => n.textContent === "new checkout").click()`);
    for (const [name, count] of [["none", 0], ["one", 1], ["24", 24]]) await at(`idle-word-beside-${name}`, `crowd(${count})`, [[1280, 820], [1240, 820], [900, 600], [861, 600]]);
    await resize(1280);
    await run(`$$("#search")[0].value = ""; $$("#side-close")[0].click(); rest(); on["settings-asked"]({ payload: "automation" })`);
    await at("automation-none", top);
    await run(`rest(one); did(entries.slice(0, 1))`);
    await at("automation-one", top);
    await run(`rest(...many); did(entries)`);
    await at("automation-many", top);
    await at("automation-many-end", end);
    await at("automation-log", `$$("#did")[0].scrollIntoView()`);
    await run(`rest(...["shop", "old/shop", "projects/2026/spring/shop"].map((folder, i) => ["shop " + i, 95 - i, 510, { name: "", cwd: "/h/" + folder }]))`);
    await at("automation-same", top);
    const asks = async (i, name) => { await closeOf(i); await question(lang === "zh" ? `關閉「${name}」？` : `Close “${name}”?`); };
    await asks(2, "shop · ~/projects/2026/spring/shop");
    await at("idle-close-same");
    await decide(false);
    await run(`rest(...some); did(entries.slice(0, 4))`);
    await at("automation-some", top);
    const names = ["fix the login page", "write the notes", "read the logs"];
    await shows(idleNames, names);
    for (const [i, name] of ["idle-close", "idle-close-command", "idle-close-five"].entries()) {
      await asks(i, names[i]);
      await at(name);
      await decide(false);
    }
    // One that runs something does not end by itself.
    await run(`replies.stop = () => Promise.reject("stillRunning")`);
    await asks(1, names[1]);
    await decide(true);
    await question(lang === "zh" ? "它沒有回應" : "It does not respond");
    await at("idle-close-force");
    await decide(false);
    await run(`replies.stop = () => Promise.reject("notInstalled")`);
    await asks(0, names[0]);
    await decide(true);
    await until(async () => assert.ok(await run(`return $$("#notice")[0].checkVisibility()`), "the message is in the picture"));
    await at("idle-close-failed", top);
    await run(`$$("#settings-done")[0].click(); $$(".row .name")[0].click(); on["settings-asked"]({ payload: "automation" })`);
    await at("automation-beside", top, [[1280, 820], [900, 600]]);
  });

  if (shots) for (const lang of ["en", "zh"]) for (const look of ["light", "dark"]) await scene(`pictures of the schedules: ${lang}, ${look}`, async () => {
    const [r, g, b] = look === "dark" ? [43, 43, 46] : [236, 236, 238];
    await send("Emulation.setDefaultBackgroundColorOverride", { color: { r, g, b, a: 1 } });
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: look }] });
    await run(`localStorage.setItem("folders", JSON.stringify(["shop", "notes"].map((name) => "/h/projects/" + name))); localStorage.setItem("tool", "claude"); window.old = true`);
    await send("Page.reload");
    await until(async () => assert.ok(await run(`return !window.old && Boolean(window.on?.["quit-asked"])`)));
    const at = async (name, before = "", sizes = [[1280, 820], [560, 420]]) => {
      for (const [width, height] of sizes) {
        await resize(width, height);
        await run(`${before}; await wait(250)`);
        writeFileSync(join(shots, `${name}-${width}-${lang}-${look}.png`), Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
      }
    };
    const zh = lang === "zh";
    const top = `$$("#schedules")[0].scrollIntoView()`;
    await run(`${accounts} ${planned} paths.antigravity = "/h/bin/agy"; settings.lang = "${lang}"; push({ id: "fix the login page", cwd: "/h/projects/shop" }); ${automation}`);
    await at("schedules-none", top);
    await run(`window.last = (how, why = "", more = {}) => ({ tried: true, last: { at: day(0, 3), how, why }, ...more });
      window.one = plan({ name: ${JSON.stringify(zh ? "每晚執行測試" : "Run the tests")}, folder: "/h/projects/shop", first: "Run all the tests and say what fails." });
      window.many = [{ ...one, on: true, next: day(1, 3), when: { kind: "daily", at: 180 }, ...last("started") }, plan({ name: ${JSON.stringify(zh ? "整理筆記" : "Tidy the notes")}, folder: "/h/projects/notes", tool: "antigravity", phone: true, on: true, next: day(1, 8), when: { kind: "weekly", days: 0b0111110, at: 480 }, ...last("missed", "asleep") }),
        plan({ name: ${JSON.stringify(zh ? "一個名稱很長的排程，它的名稱長得在小視窗裏一行放不下，所以要換行" : "a schedule with a name so long that it has no room on one")}, folder: "/h/" + "a-folder-with-a-long-name/".repeat(5) + "shop", account: "work", phone: true, when: { kind: "every", hours: 6, from: 180 }, on: true, next: day(0, 15), ...last("failed", "noFolder") }),
        plan({ name: ${JSON.stringify(zh ? "檢查記錄" : "Read the logs")}, tool: "codex", folder: "/h/projects/shop", when: { kind: "weekly", days: 0b0101010, at: 1080 } }), plan({ name: ${JSON.stringify(zh ? "更新套件" : "Update packages")}, folder: "/h/projects/shop", open: true, on: true, next: day(1), ...last("skipped", "open") }),
        plan({ name: ${JSON.stringify(zh ? "檢查連結" : "Check the links")}, folder: "/h/projects/shop", when: { kind: "every", hours: 1, from: 0 }, open: true, on: true, next: day(0, 16), ...last("failed", "asking") }), plan({ name: ${JSON.stringify(zh ? "備份" : "Back up")}, folder: "/h/projects/notes", when: { kind: "weekly", days: 0b1000001, at: 180 }, on: true, next: day(6, 3), ...last("missed", "late") })];
      plans(one)`);
    await at("schedules-new", top);
    await run(`plans(...many)`);
    await shows(async () => (await planNames()).length, 7);
    await at("schedules-many", top, [[1280, 820], [900, 600], [560, 420]]);
    await at("schedules-many-end", `$$("#schedules > .small")[1].scrollIntoView({ block: "end" })`, [[560, 420]]);
    await at("schedules-open", `$$("#schedules .pref")[5].scrollIntoView({ block: "center" })`);
    // One that the app has not started yet.
    await run(`replies.schedule_run = () => new Promise(() => {}); $$("#schedules .pref")[5].querySelectorAll("button")[1].click()`);
    await at("schedules-busy", `$$("#schedules .pref")[5].scrollIntoView({ block: "center" })`, [[560, 420]]);
    await run(`$$("#schedules [role=switch]")[1].focus()`);
    await strike("Shift", 16); // with the ring of the focus, as with the keyboard
    await at("schedules-focus", "", [[560, 420]]);
    // The dialog: a new one, each way to say when, and one that is on and changed.
    await resize(1280);
    await run(`$$("#schedule-add")[0].click()`);
    await shows(() => run(`return $$("#plan")[0].open`), true);
    await at("plan-new");
    await fill({ name: zh ? "每晚執行測試" : "Run the tests", first: zh ? "執行所有測試，然後說明有甚麼不通過。" : "Run all the tests and say what fails." });
    await chooses("weekly");
    await run(`$$("#plan-days input")[1].focus()`);
    await strike("Shift", 16);
    const last = `$$("#plan-what")[0].scrollTop = 1e4`;
    await at("plan-weekly", last);
    await chooses("every");
    await at("plan-every", last);
    await run(`$$("#plan-phone")[0].click()`);
    await at("plan-phone", last);
    for (const code of ["badName", "badTool", "badFolder", "badFirst", "badWhen", "failed"]) {
      await run(`replies.schedule_put = async () => { throw "${code}"; }`);
      await saves();
      await until(async () => assert.ok(await run(`return $$("#plan .error").some((n) => n.checkVisibility())`)));
      await at(`plan-${code}`);
    }
    await chooses("weekly");
    await run(`$$("#plan-days input").filter((n) => n.checked).forEach((n) => n.click()); replies.schedule_put = async () => { throw "badWhen"; }`);
    await saves();
    await until(async () => assert.ok(await run(`return $$("#plan-days-error")[0].checkVisibility()`)));
    await at("plan-no-day");
    await run(`$$("#plan-cancel")[0].click()`);
    await at("plan-leave");
    await decide(true);
    await editorGone();
    await run(`$$("#schedules .pref button")[6].click(); await till(() => $$("#plan")[0].open)`);
    await fill({ folder: "~/projects/shop" });
    await at("plan-off");
    await run(`$$("#plan-cancel")[0].click()`);
    await decide(true);
    await editorGone();
    // What is said when it does not run, and before one is deleted.
    await run(`replies.schedule_run = async () => { throw "open"; }; $$("#schedules .pref")[4].querySelectorAll("button")[1].click()`);
    await until(async () => assert.ok(await run(`return $$("#notice")[0].checkVisibility()`)));
    await at("schedules-failed", top);
    await run(`$$("#schedules .pref")[4].querySelectorAll("button")[3].click()`);
    await until(async () => assert.ok(await run(`return $$("#confirm")[0].open`)));
    await at("schedules-delete");
    await decide(false);
    // Beside an agent.
    await run(`openedByApp(9); push({ id: "fix the login page", cwd: "/h/projects/shop", terminal: 9 }); $$("#settings-done")[0].click(); $$(".row .name")[0].click(); ${automation}`);
    await at("schedules-beside", top, [[1280, 820], [900, 600]]);
    await run(`$$("#side-close")[0].click(); const entry = (minutes, kind, why, name = one.name) => ({ at: Date.now() - minutes * 60_000, kind, name, tool: "claude", folder: "/h/projects/shop", why });
      replies.activity = async () => [entry(5, "started", "schedule"), entry(65, "started", "queue"), entry(70, "queued", "schedule"), entry(500, "missed", "asleep"), entry(1500, "skipped", "open"), entry(1700, "skipped", "updating"), entry(3000, "skipped", "noFolder")];
      on.noted({ payload: null }); ${automation}`);
    await at("schedules-log", `$$("#did")[0].scrollIntoView()`);
    await run(`on["settings-asked"]({ payload: "calls" })`);
    await at("calls-schedules", `$$("#settings-body")[0].scrollTop = 1e4`);
    // One that waits in the line, beside one that the user has started themselves.
    await run(`${full} $$("#settings-done")[0].click(); news({ held: "most", queue: [waiting(["/h/projects/shop", { schedule: one.name, first: one.first }]), waiting(["/h/projects/notes", { schedule: many[2].name, first: "go on", account: "work", phone: true }]), waiting(["/h/projects/shop", { first: "go on" }])] })`);
    await at("line-schedule", "", [[1280, 820], [560, 420]]);
    await run(`localStorage.clear()`);
  });

  if (shots) for (const lang of ["en", "zh"]) for (const look of ["light", "dark"]) await scene(`pictures of the line: ${lang}, ${look}`, async () => {
    const [r, g, b] = look === "dark" ? [43, 43, 46] : [236, 236, 238];
    await send("Emulation.setDefaultBackgroundColorOverride", { color: { r, g, b, a: 1 } });
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: look }] });
    await run(`localStorage.setItem("folders", JSON.stringify(["shop", "notes", "the-website", "bookkeeping"].map((name) => "/h/projects/" + name))); localStorage.setItem("tool", "claude"); window.old = true`);
    await send("Page.reload");
    await until(async () => assert.ok(await run(`return !window.old && Boolean(window.on?.["quit-asked"])`)));
    const at = async (name, before = "", sizes = [[1280, 820], [560, 420]]) => {
      for (const [width, height] of sizes) {
        await resize(width, height);
        await run(`${before}; await wait(250)`);
        writeFileSync(join(shots, `${name}-${width}-${lang}-${look}.png`), Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
      }
    };
    await run(`${accounts} ${full} settings.lang = "${lang}"; settings.usage = true;
      window.busy = () => push({ id: "fix the login page", status: "busy", cwd: "/h/projects/shop", since: Date.now() - 95000, startedAt: Date.now() - 4e6, doing: { text: "Edit src/login.ts", at: Date.now() - 3000 } }, { id: "read the logs", tool: "codex", status: "busy", cwd: "/h/projects/shop", since: Date.now() - 8000, startedAt: Date.now() - 5e5, doing: { text: "rg timeout logs/", at: Date.now() - 1000 } }, { id: "write the notes", status: "busy", cwd: "/h/projects/notes", since: Date.now() - 20000, startedAt: Date.now() - 7e6, doing: { text: "Read notes/january.md", at: Date.now() - 2000 } });
      window.counted = { working: 3, waiting: 0, idle: 0 };
      busy()`);
    // The question in the dialog, with each of the three reasons, and with the words for the phone.
    for (const [why, more, phone, name = why] of [["most", "", false], ["memory", "load: { cpu: 20, mem: 92 }", false], ["memory", "load: { cpu: 20, mem: 60, pressure: 2 }", false, "pressure"], ["cpu", "load: { cpu: 88, mem: 50 }", false], ["most", "", true, "most-phone"]]) {
      await run(`holds("${why}", { ${more} }); settings.phoneNew = ${phone}; busy()`);
      await opens("~/projects/shop");
      await until(async () => assert.ok(await run(`return $$("#held-why")[0].checkVisibility()`)));
      await strike("Shift", 16); // as with the keyboard: with the ring of the focus
      await at(`held-${name}`, "",[[1280, 820], [1000, 600], [560, 420]]);
      await strike("Escape", 27);
    }
    await run(`settings.phoneNew = false; waits(["/h/projects/shop"]); busy()`);
    await at("line-one", "", [[1280, 820], [900, 600], [560, 420]]);
    // Some for the same folder, one with a long message in a long one, and the question about that.
    const words = lang === "zh" ? ["修好登入頁面，再把所有測試由頭到尾執行一次，然後告訴我有什麼改變了，以及為什麼要這樣改。如果測試不通過，先找出原因，不要改動測試本身；完成後把改動分成幾個小的提交，每個提交都用一句話說明它做了什麼，最後列出仍未完成的事…", "讀一讀記錄"] : ["Mend the login page, then run all the tests from the beginning to the end and tell me what has changed and why it had…", "Read the logs"];
    await run(`window.words = ${JSON.stringify(words)}; window.same = () => { waits(["/h/projects/shop", { first: words[1] }], ["/h/projects/shop"], ["/h/projects/shop"], ["/h/" + "a-folder-with-a-long-name/".repeat(5) + "shop", { first: words[0], account: "work", phone: true }]); busy(); }; same()`);
    await at("line-words", "", [[1280, 820], [560, 420]]);
    await at("line-words-end", `$$("#queue")[0].scrollIntoView({ block: "end" })`, [[560, 420]]);
    await run(`$$(".row .name")[0].click()`);
    await at("line-words-beside", "", [[1280, 820], [900, 600]]);
    await run(`$$("#side-close")[0].click(); $$("#queue button")[7].click()`);
    await until(async () => assert.ok(await run(`return $$("#confirm")[0].open`)));
    await at("line-words-remove");
    await decide(false);
    await run(`waits(["/h/projects/shop", { why: "memory", since: Date.now() - 3 * 3600_000 }], ["/h/projects/notes", { tool: "codex", why: "memory", since: Date.now() - 47 * 60_000 }], ["/h/" + "a-folder-with-a-long-name/".repeat(5) + "shop", { account: "work", why: "memory", phone: true }], ["/h/projects/the-website", { tool: "antigravity", why: "memory", phone: true, since: Date.now() - 9000 }]); busy()`);
    await at("line-many", "", [[1280, 820], [900, 600], [560, 420]]);
    await at("line-many-end", `$$("#queue")[0].scrollIntoView({ block: "end" })`, [[560, 420]]);
    await run(`news({ held: null })`);
    await at("line-soon", "", [[1280, 820]]);
    // With all that can be in the bar.
    await run(`counted = { working: 3, waiting: 1, idle: 2, open: 1, stalled: 1 }; busy(); waits(...Array.from({ length: 12 }, (_, i) => ["/h/projects/shop-" + i]))`);
    await at("in-line-bar", "", [[1280, 420], [900, 420], [560, 420]]);
    // Beside an agent.
    await run(`counted = { working: 3, waiting: 0, idle: 0 }; waits(["/h/projects/shop"], ["/h/projects/notes", { account: "work", phone: true }]); busy(); $$(".row .name")[0].click()`);
    await at("line-beside", "", [[1280, 820], [900, 600]]);
    await run(`$$("#side-close")[0].click(); waits(["/h/projects/shop", { first: words[0] }]); await till(() => $$("#queue button").length === 2); $$("#queue button")[1].click()`);
    await until(async () => assert.ok(await run(`return $$("#confirm")[0].open`)));
    await at("line-remove");
    await decide(false);
    await run(`replies.queue_start = async () => { throw "noFolder"; }; $$("#queue button")[0].click(); await till(() => $$("#notice")[0].checkVisibility())`);
    await at("line-failed");
    // Settings.
    await run(`replies.queue_start = null; news({ load: null }); ${automation}`); // nobody reads it while the switch is off
    await at("limit-off", `$$("#limit")[0].scrollIntoView()`);
    await run(`settings.mostWorking = 3; settings.holdBusy = true; news({ load: { cpu: 23, mem: 61 } }); busy()`);
    await at("limit-on", `$$("#limit")[0].scrollIntoView()`);
    await at("limit-on-end", `$$("#limit > .small")[0].scrollIntoView({ block: "end" })`, [[560, 420]]);
    for (const [pressure, word] of [[1, "normal"], [2, "high"], [4, "critical"]]) {
      await run(`news({ load: { cpu: 23, mem: 61, pressure: ${pressure} } }); busy()`);
      await at(`limit-mac-${word}`, `$$("#limit > .small")[0].scrollIntoView({ block: "end" })`);
    }
    await run(`on["settings-asked"]({ payload: "calls" })`);
    await at("calls-line", `$$("#settings-body")[0].scrollTop = 1e4`);
    const rows = Array.from({ length: 12 }, (_, i) => (i % 4 === 3 ? "" : `${i + 1}  ${["error: could not read the settings of this folder", "  at /h/projects/shop/node_modules/some-package-with-a-long-name/dist/index.js:1024:17", "Please run /login and then start again"][i % 3]} ${"and more of the same line ".repeat(i % 3)}`)).join("\n");
    await run(`const entry = (minutes, kind, folder, why, more) => ({ at: Date.now() - minutes * 60_000, kind, name: "", tool: "claude", folder, why, ...more });
      replies.activity = async () => [entry(1, "started", "/h/projects/shop", "queue"), entry(8, "ended", "/h/projects/notes", ${JSON.stringify(rows)}, { tool: "codex" }), entry(30, "skipped", "/h/projects/old-shop", "noFolder"), entry(55, "ended", "/h/projects/the-website", ""), entry(90, "ended", "/h/projects/shop", "command not found: claude")];
      on.noted({ payload: null }); ${automation}; await till(() => $$("#did .did").length === 5)`);
    await at("log-line", `$$("#did")[0].scrollIntoView()`);
    await at("log-line-end", `$$("#settings-body")[0].scrollTop = 1e4`, [[560, 420]]);
    // Whoever ends the app hears of them.
    await run(`$$("#settings-done")[0].click(); on["quit-asked"]({ payload: { open: 2, waiting: 3 } })`);
    await at("quit-line");
    await decide(false);
    await run(`waits(["/h/projects/shop"], ["/h/projects/notes"]); on["close-asked"]({ payload: "ask" })`);
    await at("close-line");
    await run(`localStorage.clear()`);
  });

  if (shots) for (const lang of ["en", "zh"]) for (const look of ["light", "dark"]) await scene(`pictures of the accounts: ${lang}, ${look}`, async () => {
    const [r, g, b] = look === "dark" ? [43, 43, 46] : [236, 236, 238];
    await send("Emulation.setDefaultBackgroundColorOverride", { color: { r, g, b, a: 1 } });
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: look }] });
    await run(`localStorage.setItem("folders", JSON.stringify(["shop", "notes", "the-website", "bookkeeping"].map((name) => "/h/projects/" + name))); localStorage.setItem("tool", "claude"); window.old = true`);
    await send("Page.reload");
    await until(async () => assert.ok(await run(`return !window.old && Boolean(window.on?.["quit-asked"])`)));
    const at = async (name, before = "", sizes = [[1280, 820], [560, 420]]) => {
      for (const [width, height] of sizes) {
        await resize(width, height);
        await run(`${before}; await wait(250)`);
        writeFileSync(join(shots, `${name}-${width}-${lang}-${look}.png`), Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
      }
    };
    await run(`${limits} settings.lang = "${lang}"; Object.assign(madeAccounts[0], { email: "me@example.com", limits: [limit(300, 42), limit(10080, 61)] });
      window.agents = [{ id: "fix the login page", terminal: 1, status: "busy", cwd: "/h/projects/shop", since: Date.now() - 95000, startedAt: Date.now() - 4e6, doing: { text: "Edit src/login.ts", at: Date.now() - 3000 } }, { id: "new checkout", account: "work", key: "claude@work:n", terminal: 2, cwd: "/h/projects/shop", since: Date.now() - 40000, startedAt: Date.now() - 9e6, meter: { used: 84000, window: 200000 }, doing: { text: "The checkout is ready.", at: Date.now() - 40000 } }, { id: "read the logs", tool: "codex", key: "codex:r", cwd: "/h/projects/shop", since: Date.now() - 8000, startedAt: Date.now() - 5e5, doing: { text: "rg timeout logs/", at: Date.now() - 1000 } }];
      window.counted = { working: 1, waiting: 0, idle: 2 }; window.fill = () => push(...agents); window.three = [...madeAccounts]; madeAccounts = [three[0]]; fill(); ${inAccounts}`);
    await at("one-account");
    // Three of two tools, and rules, one for a long folder.
    await run(`madeAccounts = three; Object.assign(three[1], { email: "me@work.example", plan: "team", limits: [limit(300, 75), { ...limit(10080, 20), resetsAt: at(4, 9) }] }); fill()`);
    await at("three-accounts");
    await run(`madeRules = [rule("/h/projects/shop", "work"), rule("/h/" + "a-folder-with-a-long-name/".repeat(5) + "shop", "")]; fill()`);
    await at("rules", `$$("#account-rules")[0].scrollIntoView()`);
    await at("rules-end", `$$("#settings-body")[0].scrollTop = 1e4`, [[560, 420]]);
    await run(`${calm}; $$("#account-rules .pref button")[1].click()`);
    await at("rule-remove");
    await decide(false);
    await run(`$$("#rule-add")[0].click()`);
    await at("rule-dialog");
    await run(`replies.rule_for = async () => madeRules[0]; const f = $$("#rule-folder")[0]; f.value = "~/projects/shop"; f.dispatchEvent(new Event("input", { bubbles: true })); await till(() => $$("#rule-now")[0].textContent)`);
    await at("rule-now");
    await run(`replies.rule_for = async () => madeRules[1]; const f = $$("#rule-folder")[0]; f.value = "~/" + "a-folder-with-a-long-name/".repeat(5) + "shop"; f.dispatchEvent(new Event("input", { bubbles: true })); await till(() => $$("#rule-now")[0].textContent.includes("long"))`);
    await at("rule-now-long");
    await run(`replies.rule_put = async () => { throw "noFolder"; }; $$("#rule-folder")[0].value = "~/projects/shpo"; $$("#rule-save")[0].click(); await till(() => $$("#rule-error")[0].checkVisibility())`);
    await at("rule-wrong");
    await run(`$$("#rule-cancel")[0].click(); Object.assign(three[0], { signedIn: false, limits: [], email: "" }); isFull(1, at(0, 23, 59), null); fill()`);
    await at("signed-out-and-full", `$$("#settings-body")[0].scrollTop = 0`);
    await run(`Object.assign(three[0], { signedIn: undefined, plan: "", tooOld: true, email: "" }); fill()`);
    await at("too-old");
    await run(`Object.assign(three[0], { tooOld: undefined, unanswered: true }); window.kept = madeRules; madeRules = []; window.unread = true; fill()`);
    await at("unread");
    await run(`$$("#settings-done")[0].click(); $$("[data-new]")[0].click()`);
    await at("new-unread");
    await run(`$$("#new-cancel")[0].click(); await till(() => !$$("dialog[open]").length); unread = false; madeRules = kept; Object.assign(three[0], { signedIn: true, plan: "max", unanswered: undefined, email: "me@example.com" }); isFree(1); three[1].limits = [limit(300, 75)]; fill(); on["settings-asked"]({ payload: "calls" })`);
    await at("calls");
    // The dialogs, in a folder with a rule.
    await run(`replies.rule_for = async ({ folder }) => (folder.includes("shop") ? { ...madeRules[0], folder: folder.replace("~", "/h") } : null); $$("#settings-done")[0].click(); $$("[data-new]")[0].click(); const f = $$("#folder")[0]; f.value = "~/projects/shop"; f.dispatchEvent(new Event("input", { bubbles: true })); await till(() => $$("#account-why")[0].textContent)`);
    await at("new-ruled");
    await run(`$$("#new-cancel")[0].click(); ${automation}; await till(() => $$("#schedule-add")[0]?.checkVisibility()); $$("#schedule-add")[0].click(); const f = $$("#plan-folder")[0]; f.value = "~/projects/" + "a-long-name/".repeat(6) + "shop"; f.dispatchEvent(new Event("input", { bubbles: true })); await till(() => $$("#plan-account-why")[0].textContent)`);
    await at("schedule-ruled");
    await run(`$$("#plan-name")[0].value = ""; $$("#plan-cancel")[0].click(); await wait(100); if ($$("#confirm")[0].open) $$("#confirm-yes")[0].click(); await till(() => !$$("dialog[open]").length); $$("#settings-done")[0].click()`);
    // The names on the board and in the panel, and the card there.
    await run(`openedByApp(1); openedByApp(2); show(0, "● The form now keeps what was typed when the server is slow.\\n  12 tests pass.\\n\\n────────────────────\\n❯ "); fill()`);
    await at("board");
    const [wide, middle, small] = [[1280, 820], [900, 600], [560, 420]];
    await run(`$$(".row .name")[0].click()`);
    await at("panel", "", [wide, middle, [861, 600], small]);
    await run(`isFull(0, at(0, 23, 59), "work"); fill()`);
    await at("card", "", [wide, middle, small]);
    // While it says that a message was not sent, and that of an agent in an outside window.
    await run(`replies.say = () => Promise.reject("unsent"); const box = $$("#say-text")[0]; box.value = "x"; box.dispatchEvent(new Event("input", { bubbles: true })); $$("#say-send")[0].click()`);
    await at("card-waits", "", [wide, [861, 600], small]);
    await run(`const box = $$("#say-text")[0]; box.dispatchEvent(new Event("input", { bubbles: true })); delete replies.say; const { terminal, ...outside } = agents[0]; agents[0] = outside; window.inside = { terminal }; fill(); $$("#side-close")[0].click(); $$(".row .name")[0].click()`);
    await at("card-outside", "", [wide, [861, 600], small]);
    await run(`Object.assign(agents[0], inside); fill(); $$("#side-close")[0].click(); $$(".row .name")[0].click()`);
    // The low windows, where the terminal has few rows: with the line of the subagents, and while the agent asks.
    const low = [[1280, 420], [900, 420], [861, 420], small];
    await run(`isFull(0, at(1, 9), "a-long-name-of-24-letters"); agents[0].subagentTotal = 1; agents[0].subagents = [{ id: "s", type: "Explore", description: "Find where it is saved", state: "running", lastAt: Date.now() }]; fill()`);
    await at("card-long", "", [wide, middle]);
    await at("card-long-low", "", low);
    await run(`window.quiet = { ...agents[0] }; Object.assign(agents[0], asks("t", "Bash", "npm run migrate")); show(0, "\\x1b[2J\\x1b[H Do you want to proceed?\\n ❯ 1. Yes\\n   2. Yes, and do not ask again\\n   3. No, and tell Claude what to do\\n\\n Esc to cancel"); isFull(0, at(0, 23, 59), "work"); fill()`);
    await at("card-asks-low", "", low);
    await run(`agents[0] = quiet; isFull(0, at(0, 23, 59), null); fill()`);
    await at("card-alone", "", [wide]);
    await at("card-alone-low", "", low);
    await run(`isFree(0); isFull(2, at(0, 23, 59), "home"); fill(); $$(".row .name")[2].click()`);
    await at("card-codex", "", [wide, middle, small]);
    await run(`isFull(2, null, null); fill()`);
    await at("card-codex-alone", "", [wide, small]);
    await run(`$$("#side-close")[0].click(); isFull(0, at(0, 23, 59), "work"); isFree(2); three[2].limits = [limit(300, 30)]; three.push({ ...three[1], id: "claude@home", name: "home", limits: [limit(300, 96)] }, { ...three[2], id: "codex@home", name: "home", limits: [limit(300, 12)] }); fill()`);
    await at("bar", "", [[1280, 420], [900, 420], small]);
    await run(`localStorage.clear()`);
  });
} catch (error) {
  failed = error;
}
clearTimeout(limit);
socket.close();
chrome.kill();
await new Promise((done) => (chrome.exitCode === null && chrome.signalCode === null ? chrome.once("exit", done) : done()));
server.close();
server.closeAllConnections();
rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
if (failed) throw failed;
if (!turns) {
  assert.ok(played, `no scene has "${words}" in its name`);
  console.log("page test passed");
}
process.exit(0);
