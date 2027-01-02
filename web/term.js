// The terminals inside this window. Each one shows a real program that runs in a real terminal
// on the Rust side; here are only its picture and its keys. The page gets the output of the one that
// is on the screen, and of no other: a terminal that nobody sees costs the page nothing.
import { awake } from "./awake.js";
import { $, el } from "./dom.js";
import { menuOf, promptHas, screenHas } from "./format.js";
import { shortcut } from "./keys.js";
import { settingsOpen } from "./settings.js";

const { invoke, Channel } = window.__TAURI__.core;
const mac = navigator.userAgent.includes("Macintosh");
/** The tool of a terminal that runs the user's own shell. */
export const SHELL = "shell";
/** number -> { term, box }, what runs in it or did last (tool, account, folder, name), `plain` (it runs the
 *  user's shell, whatever they start in that), `ended` (false, or the how manyth to end), `closing` (the user
 *  has closed it, and does not want its last words) and how it is attached: `output` (the channel, or
 *  null), `live` (its picture is up to date), `drawn` (a promise for that, which `settle` keeps), `looks`
 *  (who reads it now), `answers` (what its tool asks the terminal is answered here), `left` (a promise:
 *  the page has left it, and nothing more comes) and `moving` (null, or: once it is drawn, it is brought to this
 *  `line`; Infinity is its end, and null where the user has scrolled to since). For the next picture: `up` (how
 *  far from the end the user was reading, from the moment when that picture comes until it is drawn or they type;
 *  or null), `told` (the last that its tool heard of being in front) and `old` (it has ended, and
 *  its last words are not in the picture). `graphics`: what draws it with the graphics processor, null without, or
 *  false where that was lost, until it comes on the screen anew. */
export const terminals = new Map();
/** What a terminal sends when it comes to the front, and when it is not there any more. */
const FRONT = "\x1b[I", AWAY = "\x1b[O";
/** After how much the page says what it has drawn of a terminal. The app reads the terminal no faster than that, so
 *  a program that writes more than the page can draw has to wait. */
const DRAWN_EVERY = 128 * 1024;
/** What a piece of the output counts beside its bytes, here and in the app: see `AHEAD_MOST` in `main.rs`. */
const PIECE = 256;
/** The page was too slow for these terminals before it knew their numbers: see `openHere`. */
const early = new Set();
const gone = new Set(); // and these had ended by then
let shown = null;
let endings = 0;

let own = null; // the last key that went down, if it is a shortcut of this window
/** Whether a program in a terminal must not hear of this key, nor of the character or the end that belongs to
 *  it. What the shortcut does is in app.js. */
function isOurs(event) {
  if (event.type === "keydown") own = shortcut(event, mac) && event.code;
  return own !== null && own === event.code;
}

// Always dark: every agent's colours are made for that.
const theme = { background: "#1c1c1e", foreground: "#f2f2f7", cursor: "#f2f2f7", selectionBackground: "#48607f" };
const font = 'ui-monospace, "SF Mono", Menlo, "Cascadia Mono", Consolas, monospace';

function create(about) {
  const box = el("div", "term");
  $("terms").append(box);
  const term = new window.Terminal({ theme, fontFamily: font, fontSize: 12.5, scrollback: 8000, cursorBlink: false, allowProposedApi: true });
  term.open(box);
  term.attachCustomKeyEventHandler((event) => {
    // Once nothing runs there any more, the Tab key leads out of it.
    if (isOurs(event) || (entry.ended && event.key === "Tab")) return false;
    // Windows has one key for "copy" and "stop": it copies when something is selected.
    if (mac || !event.ctrlKey || event.altKey || event.type !== "keydown") return true;
    const key = event.key.toLowerCase();
    return !(key === "v" || (key === "c" && term.hasSelection()));
  });
  const entry = { term, box, graphics: null, plain: about.tool === SHELL, ended: false, closing: false, output: null, live: false, drawn: Promise.resolve(), settle() {}, looks: 0, answers: false, left: Promise.resolve(), moving: null, up: null, told: null, old: false, ...about };
  // One that was made out of sight cannot be measured before it is drawn for the first time.
  const first = term.onRender(() => { if (size(entry)) { first.dispose(); fit(); } });
  return entry;
}

let quick = null; // whether the graphics processor of this computer can draw a terminal; null until one is needed
function canBeQuick() {
  // Where the processor would have to do it after all, xterm's own way costs less.
  const gl = document.createElement("canvas").getContext("webgl2", { failIfMajorPerformanceCaveat: true });
  gl?.getExtension("WEBGL_lose_context")?.loseContext();
  return Boolean(gl);
}

/** Lets the graphics processor draw this terminal. By itself xterm makes an element of each coloured word. In a large
 *  window a tool that draws its whole screen anew keeps the page busy with those, and what the user types waits. */
function quicken(entry) {
  if (entry.graphics !== null || !entry.box.clientWidth || !(quick ??= canBeQuick())) return;
  const addon = new window.WebglAddon.WebglAddon();
  try {
    entry.term.loadAddon(addon);
  } catch {
    quick = false;
    return addon.dispose();
  }
  entry.graphics = addon;
  // A program can ask for a cursor that blinks. This one would be drawn anew for that as long as it can be seen.
  const renderer = addon._renderer;
  renderer._cursorBlinkStateManager.clear();
  renderer._updateCursorBlink = () => {};
  // The system can take it back, as after a sleep. Its letters are not as wide as xterm's own.
  addon.onContextLoss(() => { plainly(entry); entry.graphics = false; fit(); });
}

/** xterm draws it by itself again. A browser has only some of these to give, and each holds the memory of a picture. */
function plainly(entry) {
  const canvases = entry.graphics ? [...entry.box.querySelectorAll("canvas")] : [];
  if (entry.graphics) entry.graphics.dispose();
  entry.graphics = null;
  // Given back now, and not when the browser comes to clean up.
  for (const canvas of canvases) canvas.getContext("webgl2")?.getExtension("WEBGL_lose_context")?.loseContext();
}

function add(id, entry) {
  terminals.set(id, entry);
  // A terminal also answers its tool, for example where the cursor is. What was asked before this
  // picture was made is not answered again: the tool would take it for keys. What the user types counts.
  let byUser = false, asked = false; // `asked`: whether it is in front
  // Whoever types goes to the end, also when the next picture knows already where they were reading. One that comes
  // after that asks anew: they can have scrolled up again.
  entry.term._core?.coreService?.onUserInput(() => { byUser = true; entry.up = null; });
  entry.term.parser.registerCsiHandler({ prefix: "?", final: "h" }, (modes) => { asked = modes.includes(1004); return false; });
  const type = (text) => {
    const report = text === FRONT || text === AWAY;
    // While the page leaves, the tool has heard already that it is not in front. That the text field loses
    // the focus a moment later is no news.
    const answer = entry.answers && (entry.live || !report || asked);
    if (!entry.ended && (answer || byUser)) {
      if (report) entry.told = text = entry.live ? text : AWAY;
      invoke("terminal_type", { id, text });
    }
    byUser = asked = false;
  };
  entry.term.onData(type);
  entry.term.onBinary(type);
}

/** The size that fits, from the measured size of one character. */
function size({ term, box }) {
  const cell = term._core?._renderService?.dimensions?.css?.cell;
  if (!cell?.width || !cell?.height || !box.clientWidth || !box.clientHeight) return null;
  return { cols: Math.max(20, Math.floor((box.clientWidth - 22) / cell.width)), rows: Math.max(5, Math.floor((box.clientHeight - 16) / cell.height)) };
}

export function fit() {
  const entry = terminals.get(shown);
  // A picture on its way was made for the old size.
  const next = (entry?.live || (entry?.ended && !entry.old)) && size(entry);
  if (!next || (next.cols === entry.term.cols && next.rows === entry.term.rows)) return;
  if (entry.moving ? entry.moving.line !== null : isAtEnd(entry)) bring(entry, entry.moving?.line);
  entry.term.resize(next.cols, next.rows);
  if (!entry.ended) invoke("terminal_size", { id: shown, ...next });
}

function isAtEnd({ term }) {
  const { baseY, viewportY } = term.buffer.active;
  return baseY === viewportY;
}

/** How far from its end the user reads a terminal. One that is still to be brought to its end, or to a line, counts
 *  as being there. */
function above({ term, moving }) {
  const { baseY, viewportY } = term.buffer.active, line = moving?.line ?? viewportY;
  return line === Infinity ? 0 : baseY - line;
}

/** Keeps a terminal at its end, or at this line, once it is drawn. One that comes on the screen learns its new
 *  height only then, and its scroll bar not even then. Until it does, it stands some lines above its end, as if
 *  the user had scrolled, and does not follow its tool any more. A user who scrolls up before that stays where
 *  they are: what xterm moves by itself, it moves while it brings its scroll bar up to date. A key, or a turn
 *  down, can end above the end too: the old scroll bar goes no further. Nobody has left the end with that. */
function bring(entry, line = Infinity) {
  const { term } = entry, viewport = term._core?._viewport;
  entry.moving?.stop();
  let timer;
  const drawn = term.onRender(() => {
    drawn.dispose();
    timer = setTimeout(() => {
      moving.stop();
      if (!entry.box.isConnected) return;
      viewport?._sync?.();
      if (moving.line === Infinity) term.scrollToBottom();
      else if (moving.line !== null) term.scrollToLine(moving.line);
    });
  });
  const scrolled = viewport?.onRequestScrollLines?.((lines) => { if (viewport._isSyncing === false && (lines < 0 || isAtEnd(entry))) moving.line = lines < 0 ? null : Infinity; });
  const moving = entry.moving = {
    line,
    stop() {
      clearTimeout(timer);
      drawn.dispose();
      scrolled?.dispose();
      entry.moving = null;
    },
  };
}

// In a narrow window Settings covers the terminal, and then it has no size.
new ResizeObserver(() => { attend(); fit(); }).observe($("terms"));

/** The terminal that can be seen now. */
const seen = () => (awake() && $("terms").clientWidth ? shown : null);

/** Attaches the page to the terminal that can be seen now, and to no other. Called whenever that may
 *  have changed. One that has ended is attached once more, for its last words. */
export function attend() {
  const now = seen();
  // In this order: the pictures of the letters are for all of them, and go with the last one that has them.
  if (terminals.has(now)) quicken(terminals.get(now));
  for (const [id, entry] of terminals) if (id !== now) plainly(entry);
  for (const [id, entry] of terminals) {
    const wanted = id === now || entry.looks > 0;
    if (!entry.output && (entry.ended ? entry.old && id === now : wanted)) attach(id, entry);
    else if (!wanted && entry.output) detach(id, entry);
  }
}

/** A channel for what the terminal with this number writes, piece by piece. `heard`: how many pieces have come,
 *  `drawn`: how much of them is drawn, each with its bytes and `PIECE` more, and `told`: how much of that the app
 *  knows of. It has an `id` of its own, by which the app finds it. */
function channel(terminal, take) {
  const output = new Channel();
  Object.assign(output, { terminal, take, heard: 0, drawn: 0, told: 0 });
  output.onmessage = (bytes) => { output.heard++; hear(output, new Uint8Array(bytes)); };
  return output;
}

/** Nothing is ever thrown from here: the channel would keep all that comes later, and never give it to the page.
 *  xterm throws when more waits to be drawn than it can hold. The page is too slow then. */
function hear(output, bytes) {
  try {
    output.take(bytes);
  } catch {
    output.take = () => {}; // what comes next does not belong behind what was drawn last
    if (terminals.get(output.terminal)?.output === output) behind(output.terminal);
  }
}

function draw(entry, output, bytes, done) {
  entry.term.write(bytes, () => {
    output.drawn += bytes.length + PIECE;
    if (entry.output === output && output.drawn - output.told >= DRAWN_EVERY) {
      output.told = output.drawn;
      invoke("terminal_drawn", { id: output.terminal, drawn: output.drawn });
    }
    done?.();
  });
}

function attach(id, entry) {
  entry.drawn = new Promise((done) => { entry.settle = done; });
  const { settle } = entry;
  const output = entry.output = channel(id, (all) => {
    // Only now: until this moment the user can scroll the old picture. If the last one was never drawn to its end,
    // they were reading in the one before.
    entry.up ??= above(entry);
    // First comes all that there is. The old picture stays until then, so nothing flickers.
    output.take = (bytes) => draw(entry, output, bytes);
    entry.term.write("\x1bc"); // `reset()`, but after what still waits to be drawn
    draw(entry, output, all, () => {
      entry.answers = true;
      if (entry.output !== output) return; // whoever waits for the picture waits for the next one, or not any more
      entry.old = false;
      drawn(id, entry);
      settle();
    });
  });
  // Pieces for the last picture must not come into this one.
  entry.left.then(() => {
    if (entry.output !== output) return; // and by now the page has left again
    invoke("terminal_attach", { id, output }).catch(() => {
      ended(id);
      entry.old = false; // nobody has kept them
      fit();
      settle();
    });
  });
}

function drawn(id, entry) {
  const { up } = entry;
  entry.live = true;
  entry.up = null;
  fit();
  if (up) {
    entry.term.scrollLines(-up);
    bring(entry, entry.term.buffer.active.baseY - up); // in another size, that was not the right line yet
  } else bring(entry);
  tell(id, entry, id === seen() && document.hasFocus() && document.activeElement === entry.term.textarea);
}

function detach(id, entry) {
  const { output } = entry;
  if (entry.live) {
    tell(id, entry, false); // the text field loses the focus only later, or not at all
    // A tool that begins to listen while the page is away hears from the app that it is not in front.
    if (!entry.term.modes.sendFocusMode) entry.told = null;
  }
  entry.output = null;
  entry.live = false;
  entry.settle(); // nothing more comes to wait for
  if (entry.old) output.take = () => {}; // it is asked for its last words again
  entry.left = entry.left.then(() => leave(id, entry, output));
}

/** The page was too slow for this terminal: the app does not wait for it any more, or xterm takes nothing more. It
 *  gets a new picture, with what the terminal wrote last. What still comes through the old channel is in that too.
 *  The user has not left, so its tool does not hear that it is not in front. One that listens hears once more with
 *  the new picture whether it is: if it began to listen in between, the app has told it that it is not. */
export function behind(id) {
  const entry = terminals.get(id);
  if (!entry) return early.add(id);
  if (entry.ended) entry.old = true; // its last words may be missing
  const { output, settle } = entry;
  if (!output) return; // nobody sees it
  output.take = () => {};
  output.heard = Infinity; // nobody waits for the rest
  entry.output = entry.told = null;
  entry.live = false;
  entry.left = entry.left.then(() => leave(id, entry, output));
  attend();
  if (entry.output) entry.drawn.then(settle); // whoever reads it waits for the new picture
  else settle();
}

/** The app answers what a tool asks from the moment when it hears that the page leaves. What it had sent
 *  to the page before that is still drawn and answered here. */
async function leave(id, entry, output) {
  const sent = await invoke("terminal_detach", { id }).catch(() => 0);
  const moment = () => new Promise((done) => setTimeout(done, 20));
  // A long piece takes a longer way than this answer. One that is lost must not hold up the next picture.
  for (let i = 0; i < 100 && output.heard < sent; i++) await moment();
  // While too much waits to be drawn, xterm does not even take the question whether it is drawn.
  for (let i = 0; i < 500; i++) {
    try {
      await new Promise((done) => entry.term.write("", done));
      break;
    } catch { await moment(); }
  }
  entry.answers = false;
  output.take = () => {}; // whatever still comes is in the next picture too
}

/** Tells a tool that wants to know whether its terminal is in front. The terminal does it by itself,
 *  but only while the page is attached. A tool that thinks it is in front may not call the user. */
function tell(id, entry, front) {
  const report = front ? FRONT : AWAY;
  if (entry.ended || !entry.term.modes.sendFocusMode || entry.told === report) return;
  entry.told = report;
  invoke("terminal_type", { id, text: report });
}

/** Whether what this terminal shows is what its program has drawn, now. */
export const isLive = (id) => Boolean(terminals.get(id)?.live);

/** Puts a text on the line of what runs in a terminal, as a paste does it: where the program has asked to be told of
 *  a paste, it is told. No Enter goes with it. Answers whether there was somebody to take it. */
export function paste(id, text) {
  const entry = terminals.get(id);
  if (!entry || entry.ended || !text) return false;
  entry.term.paste(text);
  return true;
}

/** Brings the picture of a terminal up to date, so that it can be read, and keeps it so until `read` is
 *  done. One that is not on the screen is attached only for that. Answers what `read` answers. */
export async function look(id, read = () => {}) {
  const entry = terminals.get(id);
  if (!entry) return read();
  entry.looks++;
  attend();
  try {
    await entry.drawn;
    return await read();
  } finally {
    entry.looks--;
    attend();
  }
}

/** A terminal that the page did not ask for: the app has opened it, or it was there before the page. Only the board says
 *  with which account. */
export function adopt({ id, cols, rows, ...about }) {
  if (terminals.has(id)) return;
  const entry = create({ account: null, ...about });
  entry.box.hidden = true;
  entry.term.resize(cols, rows);
  add(id, entry);
}

/** Keeps what the board says about each terminal: once it has ended, the board does not have it any more. */
export function remember(sessions) {
  for (const { terminal, tool, account, cwd, name } of sessions) {
    const entry = terminals.get(terminal);
    if (entry) Object.assign(entry, { tool, account, folder: cwd, name });
  }
}

/** `what` is { new: { tool, folder } }, { shell: { folder } } or { continue: { key } }, and `about` what runs in
 *  it: { tool, account, folder, name }. Answers the terminal's number.
 *  It stays out of sight until `showTerminal`: the user may be typing in another one.
 *  `line`: whether a new agent waits in the line while the computer is full. Null when the user was not asked: then
 *  the app may refuse with "held". One that waits now is refused with "queued". */
export async function openHere(what, about, line = null) {
  const area = $("terms");
  const { hidden } = area;
  area.hidden = false; // only for a moment, to measure
  const entry = create(about);
  quicken(entry); // or its first size is not the one that it has on the screen
  const { cols, rows } = size(entry) ?? { cols: 100, rows: 30 };
  entry.term.resize(cols, rows);
  entry.box.hidden = true;
  area.hidden = hidden;
  // It is attached from its first word, so there is nothing to bring up to date. The first ones wait until
  // the terminal has its number: its tool may ask something in them.
  const first = [];
  const output = entry.output = channel(null, (bytes) => first.push(bytes));
  entry.live = entry.answers = true;
  try {
    const id = output.terminal = await invoke("open_here", { what, cols, rows, output, line });
    add(id, entry);
    output.take = (bytes) => draw(entry, output, bytes);
    first.forEach((bytes) => hear(output, bytes));
    if (early.delete(id)) behind(id);
    if (gone.delete(id)) ended(id);
    setTimeout(attend); // the caller shows it now, or the user looks at something else
    return id;
  } catch (error) {
    plainly(entry);
    entry.term.dispose();
    entry.box.remove();
    throw error;
  }
}

/** `takesKeys`: also from what has them now. If false, it gets them only when nothing else has, and if null, not at all. */
export function showTerminal(id, takesKeys = true) {
  shown = id;
  $("terms").hidden = id === null;
  for (const [n, { box }] of terminals) box.hidden = n !== id;
  attend();
  if (id !== null) requestAnimationFrame(() => {
    fit();
    // What is being typed in a search or in the message box must not go to an agent, nor a key that is
    // meant for Settings. A field that has just been hidden, or can no longer be written in because the agent
    // asks something, has the focus for one more moment.
    const has = document.activeElement;
    const typing = has?.matches("input, select, #say-text") && has.offsetWidth > 0 && !has.disabled;
    if (shown === id && !settingsOpen() && !typing && takesKeys !== null && (takesKeys || has === document.body)) {
      if (!terminals.get(id)?.box.contains(has)) taken();
      terminals.get(id)?.term.focus();
    }
  });
}
let taken = () => {};
/** `run` is called just before a terminal takes the keys from something else. */
export const whenTaken = (run) => { taken = run; };

export function ended(id) {
  const entry = terminals.get(id);
  if (!entry) return gone.add(id);
  if (entry.ended) return;
  entry.ended = ++endings;
  entry.old = !entry.live;
  entry.settle(); // whoever waits to read it has nothing to answer there any more
}

export function forget(id) {
  const entry = terminals.get(id);
  if (!entry) return;
  if (entry.output) detach(id, entry);
  terminals.delete(id);
  plainly(entry);
  entry.term.dispose();
  entry.box.remove();
}

/** Only what can be seen when it is scrolled down: an older question may be further up. What is not
 *  live is what it was at the last `look`. */
function screen(id) {
  const buffer = terminals.get(id)?.term.buffer.active;
  const rows = [];
  for (let i = buffer?.baseY; i < buffer?.length; i++) rows.push(buffer.getLine(i)?.translateToString(true) ?? "");
  return rows;
}

/** Whether this text is on the terminal's screen, so that a key answers what the user reads. */
export const onScreen = (id, text) => screenHas(screen(id).join("\n"), text);

export const menuOn = (id) => menuOf(screen(id));
export const typedAlone = (id, text) => promptHas(screen(id), text);
