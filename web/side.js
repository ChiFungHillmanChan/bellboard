// The right half: one session, as its own terminal or as a conversation to read, or one of its subagents.
import { $, button, el, put, putCut } from "./dom.js";
import { isInApp, lampOf, shortPath } from "./format.js";
import { draw, parse } from "./markdown.js";
import { subName } from "./subs.js";
import { sync } from "./sync.js";
import { forget, SHELL, showTerminal, terminals } from "./term.js";

const { invoke } = window.__TAURI__.core;
/** What is shown: a session's key, a terminal's number, or both. `starting`: what is about to run in a new
 *  terminal, { tool, account, folder, name }, or null. `sub`: the subagent whose conversation is beside that, with the
 *  key of the agent that it belongs to. */
export const current = { key: null, terminal: null, starting: null, sub: null };
let words = () => ""; // the words of the page in the user's language, once it has been drawn
/** So many steps of an agent stay in sight where it took several without a word. The ones before them are behind a
 *  button, by the first of them: `unfolded` has those that the user has opened. */
const STEPS = 3;
const unfolded = new Set();
const listed = new Set(); // sessions whose list of subagents is open here

/** Beside a subagent the terminal needs so much of the panel, in pixels. With less the board gives its room, until the
 *  subagent is closed. */
const BOTH = 960;
let gaveRoom = false; // whether it has done that
let place = null; // where the user reads in the conversation of the agent, or null for its end
/** Whether a subagent is in front of its agent, as there is no room for both (styles.css). */
export const isCovered = () => current.sub !== null && !$("side-main").offsetWidth;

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
  leaveSub();
  agent.follow();
  put($("side-error"), "");
  $("side").hidden = false;
  $("split").classList.add("open");
  showTerminal(terminal, takesKeys);
  readTalk();
  forgetOld();
}

export function close() {
  current.key = current.terminal = current.starting = null;
  leaveSub();
  $("split").classList.remove("open");
  $("side").hidden = true;
  widen(false);
  showTerminal(null);
  forgetOld();
}

/** Whether the panel has the whole window, without the board. In a narrow window it always has. */
export const isWide = () => document.body.hasAttribute("data-wide");
export function widen(wide) {
  gaveRoom = false;
  document.body.toggleAttribute("data-wide", wide);
  $("side-wide").dataset.label = wide ? "showBoard" : "wide";
}

export const isListed = () => listed.has(current.key);
export function toggleList() {
  if (!listed.delete(current.key)) listed.add(current.key);
}

/** Shows the conversation of a subagent beside its agent until `closeSub`, or until something else is opened. One that was
 *  shown before knows whose it is. */
export function openSub(one) {
  if (current.sub?.id === one.id) return;
  const first = !current.sub;
  if (first) place = agent.place();
  current.sub = { key: current.key, ...one };
  $("side-sub").hidden = false;
  if (first && !isWide() && $("side").clientWidth < BOTH && innerWidth > $("side").clientWidth) {
    widen(true);
    gaveRoom = true;
  }
  sub.follow();
  if (first && place === null) agent.goTo(null); // in a narrower place it is longer
  readTalk();
}

function leaveSub() {
  current.sub = null;
  $("side-sub").hidden = true;
  if (gaveRoom) widen(false);
}

export function closeSub() {
  if (!isCovered()) place = agent.place(); // the user can have read on beside it
  leaveSub();
  readTalk();
}
/** Once the page stands as it did before: to where the user was reading. */
export const backInPlace = () => agent.goTo(place);

/** The app keeps the last words of so many terminals that have ended (`LAST_WORDS` in main.rs). */
const KEPT = 8;
/** Forgets those that ended before these. The one that is shown stays until the user leaves it. */
export function forgetOld() {
  const ended = [...terminals].filter(([, entry]) => entry.ended).sort(([, a], [, b]) => b.ended - a.ended);
  for (const [id] of ended.slice(KEPT)) if (id !== current.terminal) forget(id);
}

/** Asks for the conversations again that are in sight. */
export function readTalk() {
  agent.read();
  sub.read();
}

/** What the user wrote: ``` blocks in a fixed-width font, the rest as it was written. */
function fill(node, text) {
  const parts = text.split(/^```.*$/m);
  node.replaceChildren(...parts.map((part, i) => el(i % 2 ? "pre" : "p", "", part.replace(/^\n+|\n+$/g, ""))).filter((n) => n.textContent));
}

/** Puts a text where the user can paste it from. A window that does not let the page do that has the old way. */
async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const field = el("textarea");
    field.value = text;
    field.style.cssText = "position: fixed; opacity: 0; user-select: text; -webkit-user-select: text;";
    document.body.append(field);
    field.select();
    document.execCommand("copy");
    field.remove();
  }
}

/** What an agent said, as it meant it to look: headings, lists, tables and code. Each block of code can be copied. */
function fillSaid(node, text) {
  node.replaceChildren(...draw(parse(text)));
  for (const code of node.querySelectorAll(".code")) {
    const again = button("copy", async () => {
      await copy(code.firstElementChild.textContent);
      put(again, words(again.dataset.t = "talk.copied"));
      setTimeout(() => put(again, words(again.dataset.t = "talk.copy")), 1500);
    });
    put(again, words(again.dataset.t = "talk.copy"));
    code.append(again);
  }
}

/** One step of an agent: the name of what it used, and on what. The app writes two spaces between them. */
function fillStep(node, text) {
  const at = text.indexOf("  ");
  node.replaceChildren(...(at < 0 ? [el("span", "", text)] : [el("b", "", text.slice(0, at)), "  ", el("span", "", text.slice(at + 2))]));
}

/** A place where a conversation is read. `whose`: { key, sub } of the one that belongs there now, or null. `wanted`: whether
 *  it can be seen. */
function reader(box, whose, wanted) {
  const about = () => { const one = whose(); return one && (one.sub ? `${one.key}/${one.sub}` : one.key); };
  /** What it has. `known`: the app has answered. */
  const nothing = () => ({ about: about(), stamp: null, turns: [], known: false });
  let talk = nothing(), asking = false;
  let empty = ""; // what stands in place of a conversation without a word
  /** Whether the user reads the last words of the conversation, and so wants to see the next ones. */
  const atEnd = () => box.scrollHeight - box.scrollTop - box.clientHeight < 60;

  /** The answer is empty when nothing was added. */
  async function read() {
    const one = whose();
    if (asking || !one || !wanted()) return;
    asking = true;
    const asked = about();
    const next = await invoke("talk", { key: one.key, seen: talk.about === asked ? talk.stamp : null, sub: one.sub ?? null }).catch(() => null);
    asking = false;
    if (asked !== about()) return read();
    if (next) talk = { about: asked, stamp: next[0], turns: next[1], known: true };
    else if (talk.known) return;
    talk.known = true;
    drawTalk();
  }

  /** `stays`: the user has opened or closed steps, and goes on reading where the button is. */
  function drawTalk(stays = false) {
    const follows = !stays && (atEnd() || !box.childElementCount);
    // A turn keeps its place in the list, so reading further up is not disturbed.
    const seen = new Map();
    const turns = talk.turns.map((turn) => {
      const id = `${turn.at}:${turn.who}:${turn.text.length}`;
      seen.set(id, (seen.get(id) ?? 0) + 1);
      return { ...turn, id: `${id}:${seen.get(id)}` };
    });
    // Where the agent took many steps without a word, the last ones say what it is at.
    const items = [];
    for (let i = 0; i < turns.length; ) {
      let end = i;
      while (end < turns.length && turns[end].who === "tool") end++;
      if (end === i) {
        items.push(turns[i++]);
        continue;
      }
      const more = end - i - STEPS;
      const fold = more > 0 ? `fold:${talk.about}:${turns[i].id}` : null;
      const open = unfolded.has(fold);
      if (fold) items.push({ id: fold, fold: more, open });
      for (; i < end; i++) items.push({ ...turns[i], folded: Boolean(fold) && !open && i < end - STEPS });
    }
    if (!box.childElementCount) box.textContent = ""; // the "nothing yet" line
    sync(box, items, (item) => item.id, (item) => {
      if (item.fold) return button("fold", () => { if (!unfolded.delete(item.id)) unfolded.add(item.id); drawTalk(true); });
      const node = el("div", `turn ${item.who === "tool" ? "ran" : item.who}`);
      if (item.who === "tool") fillStep(node, item.text);
      else if (item.who === "agent") fillSaid(node, item.text);
      else fill(node, item.text);
      return node;
    }, (node, item) => {
      if (item.fold) {
        node.dataset.count = item.fold;
        node.setAttribute("aria-expanded", String(item.open));
        put(node, words(item.open ? "talk.fewer" : "talk.steps", item.fold));
      } else if (item.who === "tool") node.hidden = item.folded;
    });
    if (!items.length) put(box, empty);
    if (follows) box.scrollTop = box.scrollHeight;
  }

  return {
    read,
    /** Another one belongs here now, perhaps. */
    follow() {
      if (talk.about === about()) return;
      talk = nothing();
      box.replaceChildren();
    },
    place: () => (atEnd() ? null : box.scrollTop),
    goTo(top) { box.scrollTop = top ?? box.scrollHeight; },
    /** `over`: what to say at once where there is no conversation. Otherwise it says so when that is known. */
    render(over) {
      // In another language now, perhaps. The buttons on code have their words from the page itself.
      for (const fold of box.querySelectorAll(".fold")) put(fold, words(fold.getAttribute("aria-expanded") === "true" ? "talk.fewer" : "talk.steps", Number(fold.dataset.count)));
      empty = over ?? words("noTalk");
      if (!talk.turns.length) put(box, over || talk.known ? empty : "");
    },
  };
}
const agent = reader($("talk"), () => current.key === null ? null : { key: current.key }, () => current.terminal === null && !isCovered());
const sub = reader($("sub-talk"), () => current.sub && { key: current.sub.key, sub: current.sub.id }, () => true);

export function render(state, sessions, t, toolOf) {
  words = t;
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
  $("talk").hidden = current.terminal !== null || Boolean(current.starting && current.key === null);
  if (!$("talk").hidden) agent.render(over ? t("ended") : undefined);
  if (current.sub) sub.render();
}

/** Whose conversation is beside that of the agent. */
function drawSubHead(session, t) {
  const { sub } = current;
  if (!sub) return;
  const now = session?.key === sub.key ? session.subagents.find((a) => a.id === sub.id) : undefined;
  putCut($("side-sub-name"), subName(now ?? sub));
  $("side-sub").dataset.sub = now?.state ?? "";
  put($("side-sub-state"), now ? t(`subState.${now.state}`) : ""); // without news nobody knows it
}

/** The agents whose user waits until their account is free: for each key the id of the account, until when it was full then,
 *  and whether another one was `offered`. Only this page knows that. */
const waits = new Map();

/** The accounts that are nearly full and whose user does not want another one yet: until when each was so then. Unlike the
 *  above it is for all agents of the account: who has five of them is asked once. */
const later = new Map();

/** The account of this agent if the user can want another one now: it is full, and they have not said that they wait for
 *  it, or it is nearly so and another one has room. */
export function fullOf(session, accounts) {
  const own = accounts.find((a) => a.tool === session.tool && a.name === (session.account ?? ""));
  if (own?.full) return own.id === waits.get(session.key)?.id ? undefined : own;
  return own?.near && typeof own.next === "string" && !later.has(own.id) ? own : undefined;
}
export function wait(session, { id, until, next, full, near }) {
  if (full) waits.set(session.key, { id, until, offered: next !== null });
  else later.set(id, near?.until ?? null);
}

/** What the app says of the accounts now, also while nobody looks: an account that was free since, or that is full for
 *  longer than the user has agreed to, is news. The same time is not always told to the second. So is another account with
 *  room where there was none: the user has only read that, and had nothing to choose. */
export function hearFull(accounts) {
  for (const [key, { id, until, offered }] of waits) {
    const now = accounts.find((a) => a.id === id);
    if (!now?.full || now.until > (until ?? Infinity) + 60 || (!offered && now.next !== null)) waits.delete(key);
  }
  for (const [id, until] of later) {
    const now = accounts.find((a) => a.id === id);
    if (!now?.full && (!now?.near || now.near.until > (until ?? Infinity) + 60)) later.delete(id);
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
