// The right half: one session, as its own terminal or as a conversation to read, or one of its subagents.
import { $, el, put, putCut } from "./dom.js";
import { isInApp, lampOf, shortPath } from "./format.js";
import { subName } from "./subs.js";
import { sync } from "./sync.js";
import { forget, SHELL, showTerminal, terminals } from "./term.js";

const { invoke } = window.__TAURI__.core;
/** What is shown: a session's key, a terminal's number, or both. `starting`: what is about to run in a new
 *  terminal, { tool, account, folder, name }, or null. `sub`: the subagent whose conversation covers that for
 *  now, with the key and the name of the agent that it belongs to. */
export const current = { key: null, terminal: null, starting: null, sub: null };
/** Whose conversation this page wants now, and what it has: a session, or one of its subagents. `known`: the
 *  app has answered. */
const about = () => (current.sub ? `${current.sub.key}/${current.sub.id}` : current.key);
const nothing = () => ({ about: about(), stamp: null, turns: [], known: false });
let talk = nothing();
let behind = talk; // that of the session, while that of a subagent is shown. `top`: where the user was in it
let empty = ""; // what stands in place of a conversation without a word
let asking = false;
const listed = new Set(); // sessions whose list of subagents is open here

export const isOpen = () => current.key !== null || current.terminal !== null || current.starting !== null;
/** Whether what is shown is a terminal with the user's own shell, or will be. An agent that they start in it is
 *  one more program of theirs. */
export const isPlain = () => Boolean(terminals.get(current.terminal)?.plain) || current.starting?.tool === SHELL;

/** Whether a session that runs somewhere else, or ended before, can go on in a terminal here. */
export const canMove = (session) => Boolean(session?.sessionId) && !isInApp(session) && ["claude", "codex", "antigravity"].includes(session.tool) && lampOf(session) !== "stalled";

let before = null; // what was shown when `prepare` was called
/** Makes room for a terminal that is about to start, once the page is drawn: its size has to be known first.
 *  `session`: what goes on in it, if it is nothing new. */
export function prepare(starting, session = null) {
  before = { ...current };
  open(session, null);
  current.starting = starting;
}

/** Nothing has come of that. Shows again what was there before. */
export function goBack() {
  const { key, sub } = before;
  const terminal = terminals.has(before.terminal) ? before.terminal : null; // `forgetOld` may have taken it
  if (key === null && terminal === null) return close();
  open(key && { key }, terminal);
  if (sub) openSub(sub);
}

export function open(session, terminal = session?.terminal ?? null, takesKeys = true) {
  current.key = session?.key ?? null;
  current.terminal = terminal;
  current.starting = null;
  current.sub = null;
  if (talk.about !== about()) turnTo(nothing());
  put($("side-error"), "");
  $("side").hidden = false;
  $("split").classList.add("open");
  showTerminal(terminal, takesKeys);
  readTalk();
  forgetOld();
}

export function close() {
  current.key = current.terminal = current.starting = current.sub = null;
  $("split").classList.remove("open");
  $("side").hidden = true;
  widen(false);
  showTerminal(null);
  forgetOld();
}

/** Whether the panel has the whole window, without the board. In a narrow window it always has. */
export const isWide = () => document.body.hasAttribute("data-wide");
export function widen(wide) {
  document.body.toggleAttribute("data-wide", wide);
  $("side-wide").dataset.label = wide ? "showBoard" : "wide";
}

export const isListed = () => listed.has(current.key);
export function toggleList() {
  if (!listed.delete(current.key)) listed.add(current.key);
}

/** Shows the conversation of a subagent until `closeSub`, or until something else is opened. One that was shown
 *  before knows whose it is. */
export function openSub(sub) {
  if (current.sub?.id === sub.id) return;
  if (!current.sub) behind = { ...talk, top: atEnd() ? null : $("talk").scrollTop };
  current.sub = { key: current.key, agent: $("side-name").textContent, ...sub };
  turnTo(nothing());
  showTerminal(null);
  readTalk();
}

export function closeSub() {
  current.sub = null;
  turnTo(behind.about === about() ? behind : nothing());
  showTerminal(current.terminal, false);
  readTalk();
}
/** Once the page stands as it did before: to where the user was reading. */
export function backInPlace() {
  $("talk").scrollTop = behind.top ?? $("talk").scrollHeight;
}

/** The app keeps the last words of so many terminals that have ended (`LAST_WORDS` in main.rs). */
const KEPT = 8;
/** Forgets those that ended before these. The one that is shown stays until the user leaves it. */
export function forgetOld() {
  const ended = [...terminals].filter(([, entry]) => entry.ended).sort(([, a], [, b]) => b.ended - a.ended);
  for (const [id] of ended.slice(KEPT)) if (id !== current.terminal) forget(id);
}

/** Asks for the conversation again; the answer is empty when nothing was added. */
export async function readTalk() {
  const { sub } = current;
  const key = sub ? sub.key : current.terminal === null ? current.key : null;
  if (asking || !key) return;
  asking = true;
  const asked = about();
  const next = await invoke("talk", { key, seen: talk.about === asked ? talk.stamp : null, sub: sub?.id ?? null }).catch(() => null);
  asking = false;
  if (asked !== about()) return readTalk();
  if (next) talk = { about: asked, stamp: next[0], turns: next[1], known: true };
  else if (talk.known) return;
  talk.known = true;
  drawTalk();
}

function turnTo(next) {
  talk = next;
  $("talk").replaceChildren();
  if (talk.turns.length) drawTalk();
}

/** ``` blocks in a fixed-width font, the rest as it was written. */
function fill(node, text) {
  const parts = text.split(/^```.*$/m);
  node.replaceChildren(...parts.map((part, i) => el(i % 2 ? "pre" : "p", "", part.replace(/^\n+|\n+$/g, ""))).filter((n) => n.textContent));
}

/** Whether the user reads the last words of the conversation, and so wants to see the next ones. */
const atEnd = () => $("talk").scrollHeight - $("talk").scrollTop - $("talk").clientHeight < 60;

function drawTalk() {
  const box = $("talk");
  const follows = atEnd() || !box.childElementCount;
  // A turn keeps its place in the list, so reading further up is not disturbed.
  const seen = new Map();
  const items = talk.turns.map((turn) => {
    const id = `${turn.at}:${turn.who}:${turn.text.length}`;
    seen.set(id, (seen.get(id) ?? 0) + 1);
    return { ...turn, id: `${id}:${seen.get(id)}` };
  });
  if (!box.childElementCount) box.textContent = ""; // the "nothing yet" line
  sync(box, items, (turn) => turn.id, (turn) => {
    const node = el("div", `turn ${turn.who === "tool" ? "ran" : turn.who}`);
    if (turn.who === "tool") put(node, turn.text);
    else fill(node, turn.text);
    return node;
  }, () => {});
  if (!items.length) put(box, empty);
  if (follows) box.scrollTop = box.scrollHeight;
}

export function render(state, sessions, t, toolOf) {
  if (!isOpen()) return;
  let session = sessions.find((s) => s.key === current.key);
  const terminal = terminals.get(current.terminal) ?? current.starting;
  // What runs in the terminal that is shown decides: a new agent gets its place on the board a
  // moment later, and after /clear the old session can go on somewhere else.
  if (current.terminal !== null) {
    const own = sessions.find((s) => s.terminal === current.terminal);
    if (own) session = own;
    else if (terminal?.ended || session?.terminal) session = undefined;
    if (own || !session) current.key = session?.key ?? null;
  }
  // One that goes on with another account still has its old terminal for a moment.
  if (session?.terminal && current.terminal === null && !current.starting) return open(session);
  const lamp = session?.past ? "past" : session ? lampOf(session) : "gone";
  const over = !session && !current.starting && (!terminal || terminal.ended);
  document.querySelector(".side-title").dataset.state = lamp;
  const folder = session?.cwd ?? terminal?.folder;
  // Between the end of a session outside and its start here, the name stays.
  if (session || terminal || current.key === null || over) put($("side-name"), session?.name || terminal?.name || lastPart(folder ?? "") || t(over ? "ended" : "starting"));
  putCut($("side-tool"), session || terminal ? toolOf(session ?? terminal) : "");
  $("side-tool").hidden = !$("side-tool").textContent;
  put($("side-state"), over ? t("ended") : session ? t(`state.${session.status === "shell" ? "shell" : lamp}`) : t("starting"));
  const place = shortPath(folder ?? "", state.home);
  put($("side-folder"), place);
  if ($("side-name").title !== place) $("side-name").title = place;
  drawMeter($("side-meter"), session?.meter, t);
  $("side-show").hidden = !session?.pid || current.terminal !== null || Boolean(session.job);
  $("side-here").hidden = current.terminal !== null || current.starting !== null || !canMove(session);
  put($("side-here"), t(session?.past ? "goOn" : session?.job ? "openHere" : "continueHere"));
  $("side-here").classList.toggle("go", Boolean(session?.past));
  $("side-stop").hidden = over || Boolean(session?.past) || isInApp(session) || (current.starting && !session);
  put($("side-stop"), t(lamp === "stalled" ? "remove" : (session ?? terminal)?.tool === SHELL ? "shut" : "stop"));
  put($("side-wide").lastElementChild, isWide() ? t("showBoard") : "");
  drawSubHead(session, t);
  $("talk").hidden = !current.sub && (current.terminal !== null || (current.starting && current.key === null));
  const ended = over && !current.sub;
  empty = t(ended ? "ended" : "noTalk");
  if (!$("talk").hidden && !talk.turns.length) put($("talk"), ended || talk.known ? empty : "");
}

/** Whose conversation covers that of the agent, and the way back. */
function drawSubHead(session, t) {
  const { sub } = current;
  $("side-sub").hidden = !sub;
  if (!sub) return;
  const own = session?.key === sub.key;
  if (own) sub.agent = $("side-name").textContent; // once it has ended, there can be another word
  const now = own ? session.subagents.find((a) => a.id === sub.id) : undefined;
  putCut($("side-back"), t("backTo", sub.agent));
  putCut($("side-sub-name"), subName(now ?? sub));
  $("side-sub").dataset.sub = now?.state ?? "";
  put($("side-sub-state"), now ? t(`subState.${now.state}`) : ""); // without news nobody knows it
}

/** The agents whose user waits until their account is free: for each key the id of the account, until when it was full then,
 *  and whether another one was `offered`. Only this page knows that. */
const waits = new Map();

/** The account of this agent if it is full, and the user has not said that they wait for it. */
export function fullOf(session, accounts) {
  const full = accounts.find((a) => a.full && a.tool === session.tool && a.name === (session.account ?? ""));
  return full?.id === waits.get(session.key)?.id ? undefined : full;
}
export const wait = (session, { id, until, next }) => waits.set(session.key, { id, until, offered: next !== null });

/** What the app says of the accounts now, also while nobody looks: an account that was free since, or that is full for
 *  longer than the user has agreed to, is news. The same time is not always told to the second. So is another account with
 *  room where there was none: the user has only read that, and had nothing to choose. */
export function hearFull(accounts) {
  for (const [key, { id, until, offered }] of waits) {
    const now = accounts.find((a) => a.id === id);
    if (!now?.full || now.until > (until ?? Infinity) + 60 || (!offered && now.next !== null)) waits.delete(key);
  }
}

const lastPart = (path) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

export function drawMeter(node, meter, t) {
  node.hidden = !meter;
  if (!meter) return;
  const share = meter.window ? meter.used / meter.window : null;
  const [track, text] = node.children;
  track.hidden = share === null;
  track.firstElementChild.style.width = `${Math.min(100, (share ?? 0) * 100)}%`;
  node.dataset.level = share > 0.9 ? "full" : share > 0.7 ? "high" : "fine";
  const k = (n) => (n >= 1e6 ? `${+(n / 1e6).toFixed(1)}M` : `${Math.round(n / 1000)}k`);
  put(text, share === null ? k(meter.used) : `${Math.round(share * 100)}%`);
  node.title = t("meter", k(meter.used), meter.window ? k(meter.window) : "");
}
