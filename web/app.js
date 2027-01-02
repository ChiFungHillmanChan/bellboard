import { drawAccounts, drawRule } from "./accounts.js";
import "./agents.js";
import { drawQueue, few, goesBy, idleWords, resting, rests } from "./auto.js";
import { awake, setBeat } from "./awake.js";
import { began, cameHere, drawCompose, firstUnsent } from "./compose.js";
import { $, askWith, button, confirmed, createMeter, el, levelOf, put, putCut, putMeter, settleLast } from "./dom.js";
import { accountKey, beginning, daysAgo, duration, isInApp, lampOf, matches, memory, placeOf, recapOf, shortPath, untilOf, withoutFolder } from "./format.js";
import { accountIn, createRuleOf, drawCards, drawFolders, drawOptions, slides } from "./form.js";
import { pickLang, t as translate, TEXT } from "./i18n.js";
import { keysOf, shortcut } from "./keys.js";
import { drawEditor, openEditor } from "./schedules.js";
import { closeSettings, drawSettings, openSettings, sectionOpen, settingsOpen } from "./settings.js";
import { drawUse, openUse } from "./use.js";
import * as side from "./side.js";
import { createSub, drawSubs, focusSub, subItems, subKey, updateSub } from "./subs.js";
import { sync } from "./sync.js";
import { drawTabs, focusTab, inOrder } from "./tabs.js";
import { adopt, attend, behind, ended, forget, isLive, look, menuOn, onScreen, openHere, remember, SHELL, showTerminal, terminals, typedAlone, whenTaken } from "./term.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const mac = navigator.userAgent.includes("Macintosh");
document.documentElement.classList.toggle("mac", mac);

let state = null;
let beat = null;
let lang = pickLang("auto", navigator.language);
let failure = null;
const opened = new Set(); // sessions whose subagent list is open

const t = (key, ...args) => translate(lang, key, ...args);
const withKeys = (text, what) => `${text} (${keysOf(what, mac)[0]})`;
const span = (ms) => {
  const d = duration(ms);
  return t(`dur.${d.unit}`, d.a, d.b);
};

const pause = (ms) => new Promise((done) => setTimeout(done, ms));

const toolName = (id) => (id === SHELL ? t("terminal") : state?.tools.find((tool) => tool.id === id)?.name ?? id);
const sessions = () => state?.groups.flatMap((g) => g.sessions) ?? [];
/** The tool, and the account. The usual one is named only where there is another. `null`: it is not decided yet, as for a
 *  schedule without one, or there is none. */
const toolOf = (one) => programOf(one) + accountOf(one);
/** Beside a terminal a row has no room for a tag more, so what can only be read here says so in the name of its tool. */
const programOf = (one) => (isInApp(one) ? t("inApp") : toolName(one.tool));
const accountOf = ({ tool, account = "" }, usual = "accounts.usual") => (account || (account === "" && accountsOf(tool).length > 1) ? ` · ${calledAs(tool, account) || t(usual)}` : "");
/** Where there is little room beside the name of an account. */
const shortTool = (id) => toolName(id).replace("Claude Code", "Claude");
/** The same in a tag of two parts, for a row: beside a terminal there is little room. With an account both have a shorter
 *  word there, and the tool gives way before the account. */
function putTool({ tag, tool, account }, one) {
  const its = accountOf(one, "accounts.usualShort");
  put(tool, its && !isInApp(one) ? shortTool(one.tool) : programOf(one));
  put(account, its);
  if (tag.title !== toolOf(one)) tag.title = toolOf(one);
}
function createTool() {
  const [tool, account] = [el("span"), el("span")];
  return { tag: el("span", "tag two", tool, account), tool, account };
}
const nameOf = (s) => s.name || lastPart(s.cwd) || toolName(s.tool);
/** What tells an agent from the others on the board with the same name: its folder, its tool, both, or nothing. */
function apart(s) {
  const others = sessions().filter((other) => other.key !== s.key && nameOf(other) === nameOf(s));
  return {
    folder: others.some(({ cwd }) => cwd !== s.cwd) ? shortPath(s.cwd, state.home) : "",
    tool: others.some((other) => other.cwd === s.cwd && toolOf(other) !== toolOf(s)) ? toolOf(s) : "",
  };
}
/** Its name, with that. */
const fullName = (s) => [nameOf(s), ...Object.values(apart(s))].filter(Boolean).join(" · ");
/** The page's own words for a code, from the first of these places that has some. */
const wordsFor = (code, ...places) => places.map((place) => `${place}.${code}`).filter((key) => t(key) !== key).map((key) => t(key))[0];
/** The same; anything else is the tool's own message. */
const reason = (error) => wordsFor(error, "error") ?? String(error || t("error.failed"));

// ---- the filter. What is picked is remembered; the search is not.
const filter = { chosen: new Set(), accounts: new Set(), places: new Set(), tool: "", text: "" };
let filterOpen = false; // whether all that can be picked is in sight
try {
  const saved = JSON.parse(localStorage.getItem("filter")) ?? {};
  filter.chosen = new Set((saved.chosen ?? []).filter((k) => k in TEXT.en.count));
  filter.accounts = new Set((saved.accounts ?? []).filter((key) => typeof key === "string"));
  filter.places = new Set((saved.places ?? []).filter((k) => k in TEXT.en.filter.in));
  filter.tool = saved.tool ?? "";
} catch {}
function filterChanged() {
  localStorage.setItem("filter", JSON.stringify({ chosen: [...filter.chosen], accounts: [...filter.accounts], places: [...filter.places], tool: filter.tool }));
  render();
}
function clearFilter() {
  for (const picked of [filter.chosen, filter.accounts, filter.places]) picked.clear();
  filter.tool = filter.text = $("search").value = "";
  filterChanged();
}
$("search").addEventListener("input", () => { filter.text = $("search").value; render(); });
$("tool-filter").addEventListener("change", () => { filter.tool = $("tool-filter").value; filterChanged(); });
$("clear").addEventListener("click", clearFilter);
$("filter-clear").addEventListener("click", () => { clearFilter(); $("filter-open").focus(); }); // it goes, as nothing is picked now
$("filter-open").addEventListener("click", () => { filterOpen = !filterOpen; render(); });
for (const node of [$("filter-open"), $("filters")]) node.addEventListener("keydown", ({ key }) => {
  if (key !== "Escape" || !filterOpen) return;
  filterOpen = false;
  $("filter-open").focus();
  render();
});

/** What can be picked beside the tool and the search: the states, which are those at the top, and the accounts and the
 *  places that there are now. What is picked stays in sight when nobody has it any more, so that it can be taken back.
 *  `states`: [its code, how many]. */
function renderFilter(all, states) {
  const picked = filter.chosen.size + filter.accounts.size + filter.places.size;
  const open = filterOpen && !showsPast;
  $("filter-open").hidden = showsPast;
  $("filter-open").setAttribute("aria-expanded", String(open));
  $("filter-open").classList.toggle("on", picked > 0);
  put($("filter-open"), t("filter.open", picked));
  $("filters").hidden = !open;
  if (!open) return;
  $("filter-clear").hidden = !picked;
  /** Each of these once, in this order, with how many agents have it. */
  const sums = (of, list, ...more) => {
    const keys = list.map(of);
    return [...new Set([...keys, ...more])].sort().map((key) => [key, keys.filter((one) => one === key).length]);
  };
  const places = new Map(sums(placeOf, all, ...filter.places));
  const accounts = sums(accountKey, all.filter((s) => accountsOf(s.tool).length > 1), ...filter.accounts);
  const nameOfAccount = (key) => { const at = key.indexOf(":"), one = { tool: key.slice(0, at), account: key.slice(at + 1) }; return shortTool(one.tool) + (accountOf(one) || ` · ${t("accounts.usual")}`); };
  const groups = [
    { id: "state", picks: filter.chosen, options: states, word: (k) => t(`count.${k}`) },
    { id: "account", picks: filter.accounts, options: accounts, word: nameOfAccount },
    { id: "place", picks: filter.places, options: Object.keys(TEXT.en.filter.in).filter((k) => places.has(k)).map((k) => [k, places.get(k)]), word: (k) => t(`filter.in.${k}`) },
  ].filter(({ options, picks }) => options.length > 1 || picks.size);
  sync($("filters").firstElementChild, groups, ({ id }) => id, ({ id }) => {
    const node = el("div", "picks", el("b"), el("div"));
    node.setAttribute("role", "group");
    node.dataset.picks = id;
    return node;
  }, (node, { id, picks, options, word }) => {
    put(node.firstElementChild, t(`filter.${id}`));
    node.setAttribute("aria-label", t(`filter.${id}`));
    sync(node.lastElementChild, options, ([key]) => key, ([key]) => {
      const chip = button("chip", () => { if (!picks.delete(key)) picks.add(key); filterChanged(); });
      chip.append(...(id === "state" ? [el("span", "lamp")] : []), el("span"), el("b"));
      return chip;
    }, (chip, [key, count]) => {
      if (id === "state") chip.dataset.state = key;
      chip.setAttribute("aria-pressed", String(picks.has(key)));
      const [name, number] = [...chip.children].slice(-2);
      put(name, word(key));
      put(number, String(count));
    });
  });
}

// ---- what can be done with a session
let trouble = null; // { key, text }: shown in the open view, or at the top; "settings" above Settings, and only there. `boxed`: it is said below `terminal` too. `byMenu`: it is about the icon's menu. `seen`: it has stood in the open view
let past = null; // conversations from before, once they have been asked for
const find = (key) => sessions().find((s) => s.key === key) ?? past?.find((s) => s.key === key);
/** What can be done with a tool: "full", "phone", "remote" or "accounts" (`ToolInfo` in core/src/types.rs). */
const can = (id, what) => Boolean(state?.tools.find((tool) => tool.id === id)?.[what]);
/** Something did not work with this one. Whoever looks at another one by now is told which it was. */
function fail(s, error) {
  trouble = { key: s.key, text: s.key === side.current.key ? reason(error) : t("named", nameOf(s), reason(error)) };
  render();
}

async function stop(s) {
  const stalled = lampOf(s) === "stalled";
  const outside = s.pid && !s.job && !s.terminal && mac;
  const shell = s.tool === SHELL;
  const words = stalled ? "remove" : shell ? "shut" : "stop";
  const answer = await confirmed({ title: t(`confirm.${words}H`, nameOf(s)), text: t(`confirm.${words}`, can(s.tool, "full")), yes: t(words), check: outside ? t("confirm.window") : null });
  if (!answer) return;
  trouble = null;
  // The app never refuses to close a shell, and it may have ended before the answer comes.
  if (shell && terminals.has(s.terminal)) terminals.get(s.terminal).closing = true;
  await end({ key: s.key, remove: stalled, window: answer.checked }, (error) => fail(s, error));
}

/** Ends an agent, one that does not end by itself only after another yes. Answers whether it was ended. */
async function end(what, failed) {
  // What it has started ends with it. The app knows only of those that are idle for long what they run.
  const runs = Boolean(auto.idle.find(({ key }) => key === what.key)?.runs.length);
  const run = (force) => invoke("stop", { ...what, force }).then(() => true);
  const not = (error) => { failed(error); return false; };
  try {
    return await run(false);
  } catch (error) {
    // There is no room for the second question while another one is open.
    if (error !== "stillRunning" || $("confirm").open) return not(error);
    if (!(await confirmed({ title: t("confirm.forceH"), text: t("confirm.force", runs), yes: t("confirm.forceYes") }))) return false;
    return run(true).catch((error) => not(error === "changed" ? "worksAgain" : error)); // it was asked to end already
  }
}

/** Closes an agent that Settings lists as idle, after a yes, and its terminal with it. A plain terminal is the user's
 *  own and stays. */
async function closeIdle(key) {
  const [one, s] = [auto.idle.find((one) => one.key === key), find(key)];
  if (!one || !s) return;
  // Past has the conversations of the tools that are read in full, and no others.
  if (!(await confirmed({ title: t("confirm.shutH", fullName(s)), text: t("idle.closing", can(s.tool, "full"), ...few(one.runs, 3)), yes: t("shut") }))) return;
  trouble = null;
  await shutIdle(one, s, fullName(s));
}

/** The same for all that Settings lists, after one yes that names what they hold and run. */
async function closeAllIdle() {
  const all = resting({ auto, find }).map((one) => [one, find(one.key), fullName(find(one.key))]);
  const sum = memory(all.reduce((sum, [{ mb }]) => sum + mb, 0)), runs = [...new Set(all.flatMap(([{ runs }]) => runs))];
  if (!all.length || !(await confirmed({ title: t("idle.allH", all.length), text: t("idle.closingAll", sum, all.every(([, s]) => can(s.tool, "full")), ...few(runs, 3)), yes: t("idle.all") }))) return;
  trouble = null;
  // One after the other: one that does not end by itself has a question of its own.
  for (const one of all) await shutIdle(...one);
}

/** Closes an idle agent that the user has said yes to. */
async function shutIdle(one, s, name) {
  const { key } = one;
  // Said above Settings while the user is there, also when the panel shows this agent.
  const failed = (error) => { trouble = { key: settingsOpen() ? "settings" : key, text: t("named", name, reason(error)) }; render(); };
  if (!rests(one, find)) return failed("changed"); // it has begun to work since the question came
  const place = terminals.get(s.terminal);
  if (place && !place.plain) place.closing = true;
  // The board here can be some seconds old. The app looks once more, before the second yes too.
  if (!(await end({ key, remove: false, window: false, since: one.since }, failed)) && place) place.closing = false;
}

const moving = new Set(); // sessions on their way into this window
/** The terminals that have come of that, { id, account } by the key of the session, until the board says what runs in
 *  them. That is a moment later, and longer on a slow computer. */
const brought = new Map();
const broughtTo = (key) => { const one = brought.get(key); return one && terminals.has(one.id) && !terminals.get(one.id).ended ? one : null; };

/** Goes on with a session in a terminal of this window. `account`: with this other account. `first`: with this message,
 *  which the app types once the agent waits. */
async function bringHere({ key }, account = null, first = null) {
  let s = find(key);
  if (!s || moving.has(key)) return;
  // Whoever clicks once more wants to see that one, and no second one.
  const isHere = () => (account === null ? broughtTo(key) || s.terminal : broughtTo(key)?.account === account);
  if (isHere()) return openSide(s);
  const other = account !== null && { title: t("confirm.accountH", nameOf(s), accountName({ tool: s.tool, name: account })), text: t(s.past ? "confirm.accountPast" : "confirm.account"), yes: t("goOn"), calm: true };
  // A background session has no window of its own, and one from before has ended already.
  const words = first === null ? [t("confirm.hereH", nameOf(s)), t("confirm.here"), t("continueHere")] : [t("confirm.sendH", nameOf(s)), t("confirm.send"), t("confirm.sendYes")];
  const here = !s.job && !s.past && { title: words[0], text: words[1], yes: words[2] };
  if ((other || here) && !(await confirmed(other || here))) return;
  const now = find(key);
  if (!now) return fail(s, "gone");
  s = now;
  if (isHere()) return openSide(s);
  // It has begun to ask something since. The line under the box says that, and the message is still in the box.
  if (first !== null && lampOf(s) === "waiting") return;
  moving.add(key);
  trouble = null;
  const about = { tool: s.tool, account: account ?? s.account, folder: s.cwd, name: s.name };
  side.prepare(about, s);
  render();
  // It can take seconds. Someone who looks at something else by then stays there.
  const waiting = () => side.current.starting === about;
  try {
    const id = await openHere({ continue: { key, account, shown: s.account ?? "", ...(first !== null && { first }) } }, about);
    brought.set(key, { id, account: about.account });
    cameHere(key, id, first);
    // Who has sent a message goes on in its box. On the line in the terminal the app is about to type.
    if (waiting()) side.open(s, id, first === null ? true : null);
  } catch (error) {
    // What is here was too old. The right account comes with the words that ask for another click.
    if (error === "otherAccount") await readPast();
    if (waiting()) side.current.starting = null;
    fail(s, error);
  }
  moving.delete(key);
  render();
}

function showWindow(s) {
  trouble = null;
  invoke("show", { key: s.key }).catch((error) => fail(s, error));
}

function openSide(s) {
  closeSettings();
  side.open(s, broughtTo(s.key)?.id);
  render();
}
/** For the buttons of the panel. The second half of a double click is for none of them: with the first one the panel has
 *  come under the pointer, or another button has come to where that one was. */
const once = (act) => (event) => { if (event.detail < 2) act(event); };
// Nor does it take the keys from the terminal that has come with the first one.
document.querySelector(".side-head").addEventListener("mousedown", (event) => { if (event.detail > 1) event.preventDefault(); });
$("side-close").addEventListener("click", once(() => { side.close(); render(); }));
/** Gives the panel the whole window, or the board its room again. `toTerminal`: the user goes on there. */
function turnWide(toTerminal) {
  closeSettings();
  side.widen(!side.isWide());
  if (toTerminal && !side.isCovered()) showTerminal(side.current.terminal);
  render();
}
$("side-wide").addEventListener("click", once((event) => turnWide(event.detail > 0)));
$("side-show").addEventListener("click", once(() => { const s = find(side.current.key); if (s) showWindow(s); }));
$("side-here").addEventListener("click", once(() => { const s = find(side.current.key); if (s) bringHere(s); }));
$("side-phone").addEventListener("click", once(async () => {
  const s = find(side.current.key);
  if (!s || !(await confirmed({ title: t("confirm.phoneH", nameOf(s)), text: t(`confirm.phone.${s.tool}`), yes: t("confirm.phoneYes"), calm: true }))) return;
  trouble = null;
  const step = (name) => invoke("to_phone", { key: s.key, step: name });
  const command = state.tools.find((tool) => tool.id === s.tool)?.remote;
  const alone = () => typedAlone(s.terminal, command);
  try {
    await step("type");
    // Whether it asks something only the user can see, so only they press Enter.
    if (!can(s.tool, "full")) {
      if (side.current.terminal === s.terminal) showTerminal(s.terminal);
      return;
    }
    // Enter only when the command stands alone: something half typed must not be sent with it. One look
    // for all of it, as the user may have gone to another terminal by now.
    const sure = await look(s.terminal, async () => {
      for (let i = 0; i < 20 && !alone(); i++) await pause(100);
      return alone();
    });
    if (sure) return await step("enter");
    await step("undo");
    fail(s, "notAlone");
  } catch (error) {
    fail(s, error);
  }
}));
$("side-stop").addEventListener("click", once(() => {
  const s = find(side.current.key);
  if (s) stop(s);
  else if (side.current.terminal !== null) invoke("terminal_close", { id: side.current.terminal });
}));

// The card of an agent whose account is full. Until the user says something, nothing happens.
/** Codex has no way to go on with a conversation with another account, and nor has Claude Code in the background. */
const canChange = (s) => s?.tool === "claude" && Boolean(s.sessionId) && !s.job;
const onCard = (act) => (event) => {
  const s = find(side.current.key);
  const full = s && side.fullOf(s, state.accounts);
  if (!full || event.detail > 1 || !isMeant(settleFull, event)) return;
  act(s, full, event);
  if (strayUntil) strayUntil = performance.now() + 600; // the user has done that, and knows it once they have looked
};
/** The card goes. The same whether the user waits, or has only read that no other account has room. */
$("side-full-wait").addEventListener("click", onCard((s, full, { detail }) => {
  side.wait(s, full);
  render();
  if (detail && side.current.terminal !== null) showTerminal(side.current.terminal, false);
}));
// A click there takes the keys from nothing: the user can be in the middle of a message.
$("side-full").addEventListener("mousedown", (event) => event.preventDefault());
$("side-full-go").addEventListener("click", onCard((s, { next }) => (canChange(s) ? bringHere(s, next) : openNew({ tool: s.tool, folder: s.cwd, account: next }))));

// ---- the strip of the terminals in this window
let strip = []; // their numbers, as they stand there
const STARTING = "starting"; // the one that has no number yet

function renderTabs() {
  const runs = new Map(sessions().filter((s) => s.terminal).map((s) => [s.terminal, s]));
  strip = inOrder([...runs.keys()], [...terminals.keys()], strip);
  const one = (id, about, s) => ({ id, name: nameOf(s ?? { ...about, cwd: about.folder ?? "" }), tool: toolOf(s ?? about), folder: shortPath(s?.cwd ?? about.folder ?? "", state?.home ?? "") });
  const tabs = strip.map((id, i) => {
    const [about, s] = [terminals.get(id), runs.get(id)];
    const [keys] = i < 9 ? keysOf(`nth:${i + 1}`, mac) : [""];
    if (about.ended) return { ...one(id, about), keys, state: "ended", says: t("ended") };
    return { ...one(id, about, s), keys, state: s ? lampOf(s) : "gone", says: s ? t(`state.${s.status === "shell" ? "shell" : lampOf(s)}`) : "" };
  });
  const { starting, terminal } = side.current;
  if (starting) tabs.push({ ...one(STARTING, starting), state: "gone", says: t("starting") });
  drawTabs($("side-tabs"), tabs, starting ? STARTING : terminal, { onPick: openTab, onClose: closeTab, t });
  $("terms").setAttribute("aria-label", $("side-name").textContent);
}

const runsIn = (id) => sessions().find((s) => s.terminal === id);

/** Shows this terminal, whatever runs in it, or did. */
function openTab(id) {
  if (!terminals.has(id)) return;
  closeSettings();
  side.open(runsIn(id), id);
  render();
}

/** Takes a terminal that has ended off the strip. If it is on the screen, the one beside it comes. */
function closeTab(id, byKeys = false) {
  const at = strip.indexOf(id);
  const next = strip[at + 1] ?? strip[at - 1];
  const { terminal } = side.current;
  invoke("terminal_close", { id });
  if (terminal === id && next === undefined) side.close();
  // The button that has the keys may be "Stop" of the next one now.
  else if (terminal === id) side.open(runsIn(next), next, !byKeys);
  else if (!side.isCovered()) showTerminal(terminal, false); // the button that was clicked is gone, and had the keys
  forget(id);
  renderAwake();
  // Who closes one after the other with the keyboard must not end up in a terminal.
  if (byKeys) focusTab($("side-tabs"), next);
}

// ---- the subagents beside the terminal
function renderSubs(s) {
  drawSubs($("side-subs"), s, {
    open: side.isListed(),
    chosen: side.current.sub?.id,
    onToggle: () => { side.toggleList(); render(); },
    // The row of the one that is open closes it, as the button beside its name does.
    onPick: (sub) => {
      if (side.current.sub?.id === sub.id) return closeSub();
      side.openSub(sub);
      render();
      if (side.isCovered()) $("side-back").focus();
      else focusSub($("side-subs"), sub);
    },
    t, span, putDoing, folder: s?.cwd,
  });
}
function closeSub() {
  const { sub } = side.current;
  side.closeSub();
  render();
  side.backInPlace();
  focusSub($("side-subs"), sub);
}
$("side-back").addEventListener("click", closeSub);

// ---- questions
const sent = new Map(); // questions answered from here, and when
/** An answer that did not arrive brings the question back. */
const isSent = (s) => sent.has(askId(s)) && (beat?.at ?? 0) < sent.get(askId(s)) + 3000;
/** One question of one agent: from its record, or from what it reports in its terminal. */
const askId = (s) => s.ask?.id ?? (s.says ? `${s.terminal}:${s.says.number}` : undefined);
// The cards have just moved, so a second click could land on another question.
const settle = { shown: "", until: 0 };
const settleLine = { shown: "", until: 0 }; // the same for the agents that wait in the line, which are under the cards
const settlePlans = { shown: "", until: 0 }; // and for the list of schedules in Settings
const settleRules = { shown: "", until: 0 }; // and for that of the accounts by folder
const settleFull = { shown: "", until: 0 }; // and for the card of a full account, in the panel
const hold = (place) => { place.until = performance.now() + 600; };
/** `now`: all that decides where something stands. */
const moved = (place, now) => { if (place.shown !== now) { place.shown = now; hold(place); } };
/** With the mouse only what was under the pointer long enough to be read. A key goes to the button that has the focus. */
const isMeant = (place, { detail }) => !detail || performance.now() > place.until;
/** Where each button in there is on the screen. The part of a section is there once somebody has been in the section. */
const buttonsAt = (id) => [...$(id)?.querySelectorAll("button") ?? []].map((node) => { const { x, y } = node.getBoundingClientRect(); return `${x} ${y}`; }).join();

/** Sends one answer, and only while the terminal's screen shows what the user has just read: `seen`
 *  says whether it does. The terminal may be one that is not on the page's screen. */
async function reply(s, seen, command, args) {
  const id = askId(s);
  trouble = null;
  sent.set(id, Date.now()); // before the look: a second click must find nothing to answer
  render();
  await look(s.terminal);
  if (!seen()) {
    sent.delete(id);
    openSide(s);
    return fail(s, "notSeen");
  }
  await invoke(command, { key: s.key, ...args }).catch((error) => { sent.delete(id); fail(s, error); });
}

const answer = (s, choice) => reply(s, () => onScreen(s.terminal, s.ask.shown), "answer", { ask: s.ask.id, choice });

/** The menu on the screen of an agent that waits. Codex takes the number at once. Other menus may
 *  not, so those are answered in the terminal. */
const mayHaveMenu = (s) => s.tool === "codex" && s.terminal && s.says && !s.ask;
const menuFor = (s) => (mayHaveMenu(s) && read.has(askId(s)) ? menuOn(s.terminal) : null);

/** Presses a number in the menu that is on the terminal's screen, if it is still the same one. */
const pick = (s, menu, choice) => reply(s, () => JSON.stringify(menuOn(s.terminal)) === JSON.stringify(menu), "pick", { number: s.says.number, choice });

// The questions whose terminal has been read since they came, and those that somebody went to read.
const read = new Set();
const reading = new Set();
/** Reads the menu for the card of an agent whose terminal is not on the screen. */
async function readMenu(s) {
  const id = askId(s);
  if (isLive(s.terminal)) return read.add(id);
  if (reading.has(id)) return;
  reading.add(id);
  // It can be drawn a moment after the report. One that is not there by then cannot be read at all.
  for (const later of [0, 300, 1500]) {
    await pause(later);
    if (!reading.has(id)) return; // answered already
    await look(s.terminal);
    read.add(id);
    renderAwake();
    if (menuOn(s.terminal)) return;
  }
}

/** Whether a click on a card may type the answer. A plain terminal is the user's own: the card shows what is
 *  asked there, and they answer it in the terminal. */
const typesFor = (s) => Boolean(s.terminal) && !terminals.get(s.terminal)?.plain;

function createAsk(s) {
  const parts = { wait: el("span", "age"), name: el("b"), tool: el("span", "tag"), what: el("span", "small"), body: el("div", "ask-body"), actions: el("div", "ask-actions") };
  const node = el("article", "ask", el("div", "line", el("span", "lamp"), parts.name, parts.tool, parts.what, parts.wait), parts.body, parts.actions);
  node.parts = parts;
  return node;
}

function updateAsk(node, s) {
  const p = node.parts;
  node.dataset.state = "waiting";
  put(p.name, nameOf(s));
  put(p.tool, toolOf(s));
  const { ask, says } = s;
  const here = Boolean(s.terminal);
  put(p.what, ask?.kind === "permission" ? t("ask.permission", ask.tool) : ask ? "" : says?.need ? t(`ask.need.${says.need}`) : t(here ? "ask.otherHere" : "ask.other"));
  put(p.wait, s.since ? t("waitingFor", span(Date.now() - s.since)) : "");
  const menu = menuFor(s);
  const types = typesFor(s);
  const direct = types && ask?.simple;
  // Built again only when it asks something else, so a button is never replaced under the mouse.
  const now = JSON.stringify([ask ?? [says, menu, s.doing?.text], here, types, lang, s.pid]);
  if (node.dataset.now === now) return;
  node.dataset.now = now;
  const words = (cls, text) => { const n = el("div", cls); put(n, text); return n; };
  const act = (cls, text, run) => { const b = button(cls, () => { const live = find(s.key); if (live && performance.now() > settle.until) run(live); }); put(b, text); return b; };
  p.body.replaceChildren();
  p.actions.replaceChildren();
  if (ask?.kind === "permission") p.body.append(words("request", ask.text));
  else if (menu) {
    p.body.append(words("request", menu.text));
    const list = el("div", "choices");
    menu.choices.forEach((label, i) => {
      const node = types ? act("choice", "", (live) => live.says?.number === says.number && pick(live, menu, i + 1)) : el("div", "choice");
      node.replaceChildren(words("", label));
      list.append(node);
    });
    p.body.append(list);
  } else if (says?.text) p.body.append(words("question", says.text));
  if (!ask && !menu && s.doing) p.body.append(words("request", withoutFolder(s.doing.text, s.cwd)));
  for (const q of ask?.questions ?? []) {
    p.body.append(words("question", q.multi ? `${q.text} (${t("ask.multi")})` : q.text));
    const list = el("div", "choices");
    q.choices.forEach((c, i) => {
      const node = direct ? act("choice", "", (live) => live.ask?.id === ask.id && answer(live, i + 1)) : el("div", "choice");
      node.replaceChildren(words("", c.label), words("small", c.description === c.label ? "" : c.description));
      list.append(node);
    });
    p.body.append(list);
  }
  if (direct && ask.kind === "permission") {
    p.actions.append(act("btn go", t("ask.allow"), (live) => live.ask?.id === ask.id && answer(live, 1)), act("btn", t("ask.deny"), (live) => live.ask?.id === ask.id && answer(live, 0)));
  }
  if (here) p.actions.append(act("btn", t("ask.goHere"), openSide));
  else if (s.job) p.actions.append(act("btn go", t("openHere"), bringHere));
  else if (s.pid) p.actions.append(act("btn go", t("ask.goThere"), showWindow));
}

// ---- one session
const lastPart = (path) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

function createRow(session) {
  const act = (run) => () => { const s = find(session.key); if (s) run(s); };
  const name = button("name", act(openSide));
  const tool = createTool();
  const kind = el("span", "tag kind");
  const status = el("span", "state");
  const meter = el("span", "meter", el("i", "", el("b")), el("span"));
  const age = el("span", "age");
  const end = button("end", act(stop));
  const doing = el("div", "doing");
  const ago = el("span", "ago");
  const toggle = button("subs-toggle", () => {
    if (!opened.delete(session.key)) opened.add(session.key);
    render();
  });
  const subs = el("div", "subs");
  const row = el("div", "row", el("span", "lamp"), el("div", "", el("div", "line", name, tool.tag, kind, status, age, end), el("div", "line", doing, meter, ago), toggle, subs));
  // The name is the button for the keyboard; the mouse can use the whole row.
  row.addEventListener("click", (event) => { if (!event.target.closest("button, .subs") && !String(getSelection())) act(openSide)(); });
  row.parts = { name, tool, kind, status, meter, age, end, doing, ago, toggle, subs };
  return row;
}

function putDoing(node, doing, folder) {
  const text = doing?.text ?? t("noDoing");
  put(node, withoutFolder(text, folder));
  if (node.title !== text) node.title = text; // the whole line, with full paths
}

function updateRow(row, s) {
  const p = row.parts;
  const now = Date.now();
  const lamp = lampOf(s);
  const { showStep, showTimes, showMeter } = state.settings; // what the user wants to see of each (Settings, Board)
  row.dataset.state = lamp;
  row.classList.toggle("chosen", side.current.key === s.key);
  p.end.hidden = isInApp(s);
  put(p.end, t(lamp === "stalled" ? "remove" : s.tool === SHELL ? "shut" : "stop"));
  side.drawMeter(p.meter, showMeter ? s.meter : null, t);
  put(p.name, nameOf(s));
  p.name.title = s.cwd;
  putTool(p.tool, s);
  p.kind.hidden = s.kind !== "background";
  put(p.kind, t("background"));
  const said = t(`state.${s.status === "shell" ? "shell" : lamp}`);
  put(p.status, s.since && ["waiting", "working", "idle"].includes(lamp) ? `${said} · ${span(now - s.since)}` : said);
  // Since when one has stalled says whether it can go, so that is no time to leave out.
  put(p.age, s.startedAt && (showTimes || lamp === "stalled") ? t(lamp === "stalled" ? "startedAgo" : "openFor", span(now - s.startedAt)) : "");
  // Only what an agent has said: a line that says that there is nothing to say is one line too many.
  p.doing.hidden = !showStep || !s.doing || s.tool === SHELL; // nor is a shell expected to say anything
  putDoing(p.doing, s.doing, s.cwd);
  put(p.ago, showTimes && !p.doing.hidden && s.doing.at ? t("ago", span(now - s.doing.at)) : "");

  const open = opened.has(s.key) && s.subagentTotal > 0;
  p.toggle.hidden = s.subagentTotal === 0;
  put(p.toggle, t("subagents", s.subagentTotal, s.subagentRunning));
  p.toggle.setAttribute("aria-expanded", String(open));
  p.subs.hidden = !open;
  sync(p.subs, open ? subItems(s) : [], subKey, createSub, (node, a) => updateSub(node, a, null, { t, span, putDoing, folder: s.cwd }));
}

// ---- the page
function createGroup() {
  const name = el("h3");
  const root = el("small");
  const rows = el("div", "rows");
  const node = el("section", "project", el("div", "head", name, root), rows);
  node.parts = { name, root, rows };
  return node;
}
/** A folder of the board, with a button that opens the dialog for a new agent, or a terminal, in it. */
function createFolder({ root }) {
  const node = createGroup();
  const add = node.parts.add = button("btn add-here", () => openNew({ folder: root }));
  put(add, "+");
  node.parts.name.after(add);
  return node;
}

// ---- what happened while nobody was looking
const away = { left: null, from: null, back: null };
addEventListener("blur", () => { away.left ??= Date.now(); });
addEventListener("focus", () => {
  // A short look at something else is not being away.
  if (away.left && Date.now() - away.left > 60_000) Object.assign(away, { from: away.left, back: Date.now() });
  away.left = null;
  render();
});
$("recap-close").addEventListener("click", () => { away.from = null; render(); });

function renderRecap() {
  const list = away.from ? recapOf((state?.events ?? []).filter((e) => e.at <= away.back), away.from) : [];
  $("recap").hidden = !list.length;
  if (!list.length) return;
  put($("recap-h"), t("recap.h", span(away.back - away.from), list.length));
  sync($("recap-list"), list.slice(0, 8), (e) => e.key, (e) => {
    const line = button("recap-line", () => { const s = find(e.key); if (s) openSide(s); });
    line.append(el("span", "lamp"), el("b"), el("span", "small"), el("span", "doing"), el("span", "age"));
    return line;
  }, (line, e) => {
    const [, name, what, text, ago] = line.children;
    line.dataset.state = e.kind === "finished" ? "idle" : "unknown";
    line.disabled = !find(e.key);
    put(name, nameOf(e));
    put(what, t(`recap.${e.kind}`));
    putDoing(text, e, e.cwd);
    put(ago, t("ago", span(Date.now() - e.at)));
  });
}

// ---- conversations from before
let showsPast = false;
const fileOf = (s) => `${s.tool}:${s.sessionId}`; // with any account: it is one file
/** Which of them are open now. */
const openAgain = () => { const live = new Set(sessions().map(fileOf)); return (past ?? []).map(fileOf).filter((file) => live.has(file)).join(); };
let wereOpen = ""; // the same when the list was asked for last
async function readPast() {
  const list = await invoke("past").catch(() => null);
  past = (list ?? []).map((p) => ({ ...p, past: true, status: "past", pid: null, kind: "interactive", subagents: [], subagentTotal: 0, subagentRunning: 0, doing: null }));
  wereOpen = openAgain();
  renderAwake();
}
$("past-toggle").addEventListener("click", () => {
  showsPast = !showsPast;
  if (showsPast) readPast();
  render();
});

function renderPast() {
  $("past-toggle").setAttribute("aria-pressed", String(showsPast));
  $("past").hidden = !showsPast;
  $("board").hidden = $("asks").hidden = showsPast;
  if (!showsPast) return;
  const live = new Map(sessions().map((s) => [fileOf(s), s]));
  const now = (p) => live.get(fileOf(p));
  const found = (past ?? []).filter((p) => matches(p, { chosen: new Set(), tool: filter.tool, text: filter.text }, toolOf(p)));
  const days = new Map();
  for (const p of found) {
    const ago = daysAgo(Date.now(), p.at);
    const day = ago < 2 ? t(`day.${ago}`) : new Date(p.at).toLocaleDateString(t("htmlLang"), { month: "long", day: "numeric", year: "numeric" });
    if (!days.has(day)) days.set(day, []);
    days.get(day).push(p);
  }
  const groups = days.size ? [...days] : [[t(past ? "pastNone" : "starting"), []]];
  sync($("past"), groups, ([day]) => day, createGroup, (node, [day, list]) => {
    put(node.parts.name, day);
    node.parts.rows.hidden = !list.length;
    sync(node.parts.rows, list, (p) => p.key, (p) => {
      // A row lives longer than the drawing that made it, so the click looks itself at what is open by then.
      const parts = { name: button("name", () => openSide(sessions().find((s) => fileOf(s) === fileOf(p)) ?? p)), tool: createTool(), open: el("span", "state"), age: el("span", "age"), folder: el("div", "doing") };
      const row = el("div", "row", el("span", "lamp"), el("div", "", el("div", "line", parts.name, parts.tool.tag, parts.open, parts.age), el("div", "line", parts.folder)));
      row.addEventListener("click", (event) => { if (!event.target.closest("button") && !String(getSelection())) parts.name.click(); });
      row.parts = parts;
      return row;
    }, (row, p) => {
      const open = now(p);
      row.dataset.state = open ? lampOf(open) : "past";
      row.classList.toggle("chosen", side.current.key === (open?.key ?? p.key));
      put(row.parts.name, nameOf(p));
      putTool(row.parts.tool, p);
      put(row.parts.open, open ? t("isOpen") : "");
      put(row.parts.folder, shortPath(p.cwd, state?.home ?? ""));
      put(row.parts.age, new Date(p.at).toLocaleTimeString(t("htmlLang"), { hour: "2-digit", minute: "2-digit" }));
    });
  });
}

// ---- what the app finds and does by itself, and the new agents that wait in the line (auto.js)
const NONE = { idle: [], queue: [], load: null, held: null, working: 0 };
let auto = NONE;
let heard = 0; // how often the app has told of it
/** How full the computer is changes with each look at it. The page draws that where it can be seen with the next second,
 *  as it does with every age, and nothing else for it. */
function hear(news) {
  const seen = () => JSON.stringify([auto.idle, auto.queue, auto.held]);
  const before = seen();
  heard++;
  auto = { ...NONE, ...news };
  if (seen() !== before) renderAwake();
}
/** Asks for it. What the app has told in the meantime is newer than the answer. */
async function askAuto() {
  const [before, now] = [heard, { ...NONE, ...(await invoke("get_auto")) }];
  if (heard === before) hear(now);
  return now;
}

/** One of the line has its account already. The app names there only one that is not the usual one. */
const toolInLine = (one) => toolOf({ ...one, account: one.account ?? "" });
/** What one of the line is called: it has no name yet, and nothing tells it from the others but this. */
const nameInLine = (one) => [one.schedule && t("queue.schedule", one.schedule), toolInLine(one), shortPath(one.folder, state?.home ?? "")].filter(Boolean).join(", ");
const inLine = (id) => auto.queue.find((one) => one.id === id);
/** Why one of them could not start. Its schedule can have been changed while it was being opened. */
const whyNot = (code) => (code === "failed" ? t("queue.failed") : code === "off" ? t("queue.off") : reason(code));

/** Starts one of the line now. Beside the button stands what it waits for, so there is no question. */
async function startNow(id) {
  const one = inLine(id);
  if (!one) return;
  trouble = null;
  render();
  await invoke("queue_start", { id }).catch((code) => {
    if (code === "gone") return; // it is being opened already
    trouble = { key: "line", text: t("named", nameInLine(one), whyNot(code)) };
    render();
  });
}

/** Takes one out of the line. That is a question only when the user has typed something for it: the rest is quickly
 *  chosen again, and a schedule keeps its message. */
async function takeOut(id) {
  const one = inLine(id);
  if (!one) return;
  if (one.first && !one.schedule && !(await confirmed({ title: t("queue.removeH", nameInLine(one)), text: t("queue.remove", one.first), yes: t("remove") }))) return;
  trouble = inLine(id) ? null : { key: "line", text: t("named", nameInLine(one), reason("leftLine")) }; // it had its turn while that was asked
  render();
  if (!trouble) invoke("queue_remove", { id });
}

function renderQueue() {
  const { queue } = auto;
  $("queue").hidden = showsPast || !queue.length;
  const act = (run) => (id, event) => { if (isMeant(settleLine, event)) run(id); };
  drawQueue($("queue"), { auto, most: state?.settings.mostWorking, home: state?.home ?? "", t, span, toolOf: toolInLine, nameInLine, whyNot, onStart: act(startNow), onRemove: act(takeOut) }, bar.querySelector("[data-new]"));
  $("in-line").hidden = !queue.length;
  put($("in-line"), queue.length ? t("queue.count", queue.length) : "");
  $("in-line").title = t("queue.open");
}

/** Brings the line into sight, wherever the user is: one that waits is not on the board, and in no terminal. `last`: the
 *  one that has just come. */
function showLine(last = false) {
  closeSettings();
  showsPast = false;
  side.widen(false);
  if (!$("home").offsetWidth) side.close(); // in a narrow window the panel covers the board
  render();
  const [newest, has] = [$("queue").querySelector(".rows").lastElementChild, document.activeElement];
  ((last && newest) || $("queue")).scrollIntoView({ block: "nearest" });
  [settle, settleLine].forEach(hold); // that has moved them too
  // What had the keys may be out of sight now.
  if (has === document.body || !has?.getClientRects().length) bar.querySelector("[data-new]").focus();
}
$("in-line").addEventListener("click", () => showLine());

let log = [];
let asks = 0;
/** Asked for only when the app has said that it did something. */
async function readLog() {
  const ask = ++asks;
  const list = await invoke("activity").catch(() => null);
  if (ask !== asks) return; // the answer to a later one has more in it
  log = list ?? [];
  renderAwake();
}

// ---- the schedules of the user: the list is in auto.js, and the dialog for one of them in schedules.js
let schedules = null; // nobody has asked for them yet
let readings = 0;
/** Asked for only while the user looks at them, when they come there or the app has done something. */
async function readSchedules() {
  const mine = ++readings;
  const list = await invoke("schedules").catch(() => null);
  if (mine !== readings || !list) return; // the answer to a later one is newer
  schedules = list;
  renderAwake();
}
const readShown = () => (sectionOpen("automation") ? readSchedules() : undefined);
/** What the user has done with one of them did not work: said above the list while they are there. */
function scheduleFailed({ name }, code) {
  trouble = { key: settingsOpen() ? "settings" : "schedule", text: t("named", name, scheduleReason(code)) };
  render();
}
const scheduleReason = (code) => wordsFor(code, "plan.error") ?? reason(code);
const scheduleOf = (id) => schedules?.find((one) => one.id === id);

async function keepSchedule(schedule) {
  const { id } = await invoke("schedule_put", { schedule });
  await readSchedules();
  if (!schedule.id) $("schedules").querySelector(`[data-key="${id}"]`)?.scrollIntoView({ block: "nearest" });
}
async function switchSchedule(id, on) {
  const { next, open, ...schedule } = scheduleOf(id);
  trouble = null;
  await keepSchedule({ ...schedule, on }).catch((code) => scheduleFailed(schedule, code));
  render();
}
async function removeSchedule(id) {
  const one = scheduleOf(id);
  if (!(await confirmed({ title: t("plan.deleteH", one.name), text: t("plan.deleteText", beginning(one.first), one.open, one.open && one.last?.how === "queued"), yes: t("plan.delete") }))) return;
  trouble = null;
  await invoke("schedule_remove", { id }).catch((code) => scheduleFailed(one, code));
  await readSchedules();
}

/** Where the user is behind the dialogs. */
const place = () => [side.current.terminal ?? side.current.key, settingsOpen(), showsPast].join();
let wanted = null; // the run that the user has asked for just now: { id, at, has, until }
const starting = new Set(); // those that they have asked for, and the app has not answered yet
/** Starts one now, because the user says so. They see its terminal then, as after Open in the dialog for a new agent,
 *  unless they have gone on to something else. One that has to wait says so in the list. */
async function runSchedule(id) {
  if (starting.has(id) || (wanted?.id === id && performance.now() < wanted.until)) return; // a second click
  const one = scheduleOf(id);
  const mine = wanted = { id, at: place(), has: document.activeElement, until: Infinity };
  trouble = null;
  starting.add(id);
  render();
  const code = await invoke("schedule_run", { id }).then(() => null, String);
  starting.delete(id);
  // That its terminal is there can be told a moment after the answer. What comes later is not what they wait for.
  mine.until = code === null ? performance.now() + 2000 : 0;
  if (code !== null) scheduleFailed(one, code);
  await readSchedules();
  if (scheduleOf(id)?.last?.how === "queued") mine.until = 0;
}
/** The app has opened a terminal. One that a schedule opens by the clock takes neither the screen nor the keys. */
function showRun({ id, schedule }) {
  if (schedule === undefined) return;
  readShown();
  if (wanted?.id !== schedule || performance.now() > wanted.until) return;
  const { at, has } = wanted;
  wanted = null;
  if (place() !== at || document.activeElement !== has || document.querySelector("dialog[open]")) return;
  closeSettings();
  side.open(null, id);
  render();
}

function renderIdle() {
  const words = idleWords({ auto, find, t });
  $("idle").hidden = !words;
  put($("idle"), words);
  $("idle").title = t("idle.open");
}

function render() {
  const guarded = [[settle, "asks"], [settleLine, "queue"], [settlePlans, "schedules"], [settleRules, "account-rules"], [settleFull, "side-full"]].map(([place, id]) => [place, id, buttonsAt(id)]);
  document.documentElement.lang = t("htmlLang");
  for (const node of document.querySelectorAll("[data-t]")) put(node, t(node.dataset.t));

  const counts = state?.counts ?? { working: 0, waiting: 0, idle: 0, open: 0, stalled: 0 };
  const shown = Object.keys(TEXT.en.count).filter((k) => (k !== "stalled" && k !== "open") || counts[k] > 0 || filter.chosen.has(k));
  sync($("counts"), state ? shown : [], (k) => k, (k) => {
    const chip = button("chip", () => {
      // Over the settings it is a way back to the board, and to these agents on it. The same from the conversations of
      // before, when a terminal has the whole window, and in a narrow window, where the panel covers the board.
      if (settingsOpen() || showsPast || side.isWide() || !$("home").offsetWidth) filter.chosen.add(k);
      else if (!filter.chosen.delete(k)) filter.chosen.add(k);
      closeSettings();
      showsPast = false;
      side.widen(false);
      if (!$("home").offsetWidth) side.close();
      filterChanged();
    });
    chip.append(el("span", "lamp"), el("b"), el("span"));
    return chip;
  }, (node, k) => {
    node.dataset.state = k;
    node.setAttribute("aria-pressed", String(filter.chosen.has(k)));
    put(node.children[1], String(counts[k]));
    put(node.children[2], t(`count.${k}`));
    // In a narrow window the word has no room.
    node.title = `${counts[k]} ${t(`count.${k}`)}`;
    node.setAttribute("aria-label", node.title);
  });

  const source = state?.source;
  if ((trouble?.boxed && (trouble.key === side.current.key || trouble.terminal === side.current.terminal)) || (trouble?.key === "settings" && !settingsOpen())) trouble = null;
  // What has stood in the panel was about the conversation there. Beside another one it would seem to be about that.
  if (trouble && trouble.key === side.current.key) trouble.seen = true;
  else if (trouble?.seen) trouble = null;
  const notice = failure ?? (trouble && trouble.key !== side.current.key ? trouble.text : null) ?? (source === "none" ? [t("sourceNone"), state.lastError].filter(Boolean).join(" ") : source === "cli" ? t("sourceCli") : "");
  $("notice").hidden = !notice;
  put($("notice"), notice);

  renderRecap();
  renderPast();
  const all = sessions();
  const groups = (state?.groups ?? []).map((g) => ({ ...g, sessions: g.sessions.filter((s) => matches(s, filter, toolOf(s))) })).filter((g) => g.sessions.length);
  $("empty").hidden = showsPast || all.length > 0;
  $("no-match").hidden = showsPast || !all.length || groups.length > 0;
  const used = [...new Set([...all.map((s) => s.tool), ...(showsPast ? past ?? [] : []).map((p) => p.tool), filter.tool])].filter(Boolean);
  sync($("tool-filter"), ["", ...used], (id) => id, (id) => { const o = el("option"); o.value = id; return o; }, (o, id) => put(o, id ? toolName(id) : t("allTools")));
  $("tool-filter").value = filter.tool;
  $("tool-filter").hidden = used.length < 2;
  renderFilter(all, shown.map((k) => [k, counts[k]]));
  $("search").placeholder = t("search");
  $("search").setAttribute("aria-label", t("search"));
  for (const node of document.querySelectorAll("[data-label]")) {
    const { label, keys, more } = node.dataset;
    node.setAttribute("aria-label", t(label));
    // `more`: shortcuts for what has no button of its own.
    const lines = (more?.split(" ") ?? []).map((what) => withKeys(t(`tabs.${what}`), what));
    node.title = [keys ? withKeys(t(label), keys) : t(label), ...lines].join("\n");
  }
  renderIdle();
  // Who has waited longest comes first, and a new one never pushes the others down.
  const waiting = all.filter((s) => lampOf(s) === "waiting" && !isSent(s)).sort((a, b) => (a.since ?? 0) - (b.since ?? 0));
  waiting.filter(mayHaveMenu).forEach(readMenu);
  // All that stands above the cards and moves them when it comes or goes, and the cards themselves. The panel beside them,
  // which can open by itself: it makes them narrower, and so higher, and that has happened before this is drawn.
  // And who is in the line under them. When one of those starts by itself at the end of a scrolled page, the cards slide
  // down. In Chrome `buttonsAt` sees that already, so no scene fails without these ids. But where a page springs back at
  // its end, as in WebKit, it can become shorter only after this, and nothing here would notice.
  const cards = JSON.stringify([settingsOpen(), side.isOpen(), side.isWide(), notice, $("tool-filter").hidden, $("filters").hidden, $("idle").hidden, $("recap").hidden, waiting.map((s) => [s.key, s.ask ?? [s.says, menuFor(s), s.doing?.text], s.terminal]), auto.queue.map(({ id }) => id)]);
  moved(settle, cards);
  moved(settleLine, JSON.stringify([cards, !all.length, !groups.length, auto.queue.map(({ why }) => why), auto.held]));
  // What has happened before this is drawn: the user has come to the list, or the panel has made it narrower. All else is
  // seen at the end.
  moved(settlePlans, JSON.stringify([sectionOpen("automation"), side.isOpen(), side.isWide()]));
  moved(settleRules, JSON.stringify([sectionOpen("accounts"), side.isOpen(), side.isWide(), state?.rules]));
  for (const known of [sent, read, reading]) for (const id of known.keys()) if (!all.some((s) => askId(s) === id)) known.delete(id);
  sync($("asks"), waiting, (s) => s.key, createAsk, updateAsk);
  renderQueue();
  renderUsage();
  renderEmpty();
  sync($("board"), groups, (g) => g.root, createFolder, (node, g) => {
    put(node.parts.name, g.project);
    node.parts.add.title = t("tabs.addIn", g.project);
    node.parts.add.setAttribute("aria-label", node.parts.add.title);
    put(node.parts.root, shortPath(g.root, state.home));
    node.parts.root.title = g.root;
    sync(node.parts.rows, g.sessions, (s) => s.key, createRow, updateRow);
  });
  for (const key of opened) if (!all.some((s) => s.key === key)) opened.delete(key);
  if (state) side.render(state, past ? [...all, ...past] : all, t, toolOf);
  const open = all.find((s) => s.key === side.current.key);
  const viewed = open ?? past?.find((p) => p.key === side.current.key);
  renderTabs();
  renderSubs(open);
  renderSideAccount(viewed);
  $("side-phone").hidden = !open?.terminal || side.isPlain() || !can(open.tool, "remote") || !(lampOf(open) === "idle" || (!can(open.tool, "full") && lampOf(open) === "open"));
  put($("side-error"), trouble && trouble.key === side.current.key ? trouble.text : "");
  drawCompose(viewed, viewed ? nameOf(viewed) : $("side-name").textContent, t, reason, (warns) => {
    const [has, card] = [document.activeElement, cardOf];
    moved(settleFull, renderFull(warns ? null : open));
    if (card !== null && card === side.current.key && has?.closest("#side-full") && !has.offsetWidth) leaveButton();
  }, (s, text) => bringHere(s, null, text));
  $("say-text").title = withKeys($("say-text").getAttribute("aria-label"), "say");
  renderNew();
  if (state) drawEditor({ state, tools: state.tools, t, accountsOf: toOpen, accountWords, chosenName, foldersBefore, inFull, scheduleReason, scheduleFailed, keepSchedule });
  if (state) drawRule(forAccounts());
  if (state) drawAccounts(forAccounts());
  renderSettings();
  renderUse();
  fitNew();
  // Whatever else has moved them, such as rows of the board that are gone. While this runs nobody can have scrolled.
  for (const [place, id, before] of guarded) if (buttonsAt(id) !== before) hold(place);
}

/** Whether the app has looked for the tools and found none. Until it has looked, nobody knows. */
const noTools = () => { const known = state.tools.filter((tool) => tool.id !== SHELL); return known.length > 0 && !known.some((tool) => tool.installed); };
/** So many tools have a button of their own on the empty board. The dialog has all of them. */
const AT_HAND = 3;

/** The empty board is the way in: one click to each tool that was found on this computer, with the dialog open for that
 *  one, and to a plain terminal. Where none was found it says so, and leads to the list of those that Bellboard knows. */
function renderEmpty() {
  put($("empty-text"), t(state ? "boardEmpty" : "starting"));
  $("empty-hint").hidden = !state;
  if (!state) return $("empty-tools").replaceChildren();
  put($("empty-hint"), t(noTools() ? "noTools" : "boardEmptyHint"));
  const found = state.tools.filter((tool) => tool.installed).map((tool) => tool.id);
  const agents = found.filter((id) => id !== SHELL).slice(0, AT_HAND);
  const list = [...agents, ...found.filter((id) => id === SHELL), ...(noTools() ? ["known"] : [])];
  sync($("empty-tools"), list, (id) => id, (id) => button("btn", () => (id === "known" ? showSettings("agents") : openNew({ tool: id }))), (node, id) => {
    put(node, id === "known" ? t("knownTools") : t("start", toolName(id)));
    node.classList.toggle("go", id === list[0] && id !== "known");
  });
}

/** Whether the page can draw this account. One that it cannot costs only itself: it is left out, and all else is drawn. */
const isAccount = (a) => [a?.id, a?.tool, a?.name].every((text) => typeof text === "string") && Boolean(a.limits?.every?.(Boolean));

let told = null; // the language that the menu bar and the notifications use
function onState(next) {
  const unread = state?.accountsUnread;
  // They cannot change while nobody can read them, so by now somebody can.
  if (failure === reason("settingsUnread") && JSON.stringify(state?.settings) !== JSON.stringify(next.settings)) failure = null;
  state = next;
  state.rules ??= [];
  state.accounts = (state.accounts ?? []).filter(isAccount);
  const known = unread && !state.accountsUnread;
  // The list says with which account each conversation from before goes on. That was not known if nobody could read the
  // accounts then, and it can be another one now for each that has gone on since.
  if (past && (known || wereOpen !== openAgain())) {
    wereOpen = openAgain();
    readPast();
  }
  if (known) {
    // What was refused for that reason can be done now, so nothing asks the user to wait any more.
    const old = reason("accountsUnread");
    if (failure === old) failure = null;
    if (trouble?.text.endsWith(old)) trouble = null; // a name can stand before it
  }
  side.hearFull(state.accounts);
  lang = pickLang(state.settings.lang, navigator.language);
  if (told !== lang) invoke("page_language", { zh: (told = lang) === "zh" });
  remember(sessions());
  for (const [key, { id }] of brought) if (runsIn(id) || !broughtTo(key)) brought.delete(key);
}

// ---- the accounts of the tools
const accountsOf = (tool) => (state?.accounts ?? []).filter((a) => a.tool === tool);
/** Those that an agent can be opened with here: see `watched` in core/src/types.rs. */
const toOpen = (tool) => accountsOf(tool).filter((a) => !a.watched);
/** What the user calls it, or else its name, which is empty for the usual one. */
const calledAs = (tool, name) => accountsOf(tool).find((a) => a.name === name)?.label || name;
const accountName = ({ tool, name }) => calledAs(tool, name) || t("accounts.usual");
/** The one that new agents of this tool use. */
const chosenName = (tool) => accountsOf(tool).find((a) => a.chosen)?.name ?? "";

/** So long after it was read a number is an old one, in milliseconds: while the window is open every account is asked more
 *  often than that. */
const READ_LATELY = 45 * 60_000;

/** In the bar: an account by its fullest limit, and the fullest first, as many as there is room for. Which of them, the
 *  user says in Settings: all, those that are near a limit, or none. A click shows every limit of each of them, so
 *  where no account is to be seen, a word stands there for that. */
function renderUsage() {
  const show = state?.settings.showUse;
  const all = state?.accounts ?? [];
  const known = all.filter((a) => a.limits.length).map((a) => ({ ...a, most: Math.max(...a.limits.map((l) => l.percent)) }));
  const used = known.filter((a) => show === "all" || (show !== "off" && levelOf(a.most) !== "fine")).sort((a, b) => b.most - a.most);
  // There is little room here, so the usual one has no name.
  const name = (a) => [shortTool(a.tool), calledAs(a.tool, a.name)].filter(Boolean).join(" · ");
  $("usage").hidden = !all.length;
  // A number that nobody has read for a while does not look like one of now.
  const old = (a) => Date.now() - a.at > READ_LATELY;
  $("usage").title = [t("use.open"), ...used.map((a) => `${name(a)} ${t("use.used", Math.round(a.most))}${old(a) ? `, ${t("accounts.at", span(Date.now() - a.at))}` : ""}`)].join("\n");
  sync($("usage"), used.length ? used : [{ door: true }], (a) => (a.door ? " door" : a.id), (a) => (a.door ? el("em", "door") : createMeter(el("em"))), (node, a) => {
    if (a.door) return put(node, t("use.door"));
    putMeter(node, a.most, t("use.used", Math.round(a.most)));
    put(node.firstElementChild, name(a));
    node.classList.toggle("old", old(a));
  });
}

const bar = document.querySelector(".bar");
let fitted = ""; // what stood in the bar when its words were chosen
/** The button in the bar says in full what it opens, where nothing else there has to give way for that. How wide the
 *  words are depends on the font, so they are tried. `inFrame`: the page is about to be drawn with this size. */
function fitNew(inFrame = false) {
  const now = JSON.stringify([innerWidth, lang, $("counts").textContent, $("in-line").textContent, $("usage").textContent, Boolean(newer)]);
  if (now === fitted) return;
  fitted = now;
  // Until the page is drawn the window can be small again. `sizes` tells only of another size than in the last frame,
  // and that is none: begun anew, it tells of the next frame in any case.
  if (!inFrame) {
    sizes.unobserve(bar);
    sizes.observe(bar);
  }
  const node = bar.querySelector("[data-new]");
  /** Where Settings begins, and how wide each account is that can be seen. */
  const others = (words) => {
    put(node, t(words));
    const { bottom } = $("usage").getBoundingClientRect();
    const seen = [...$("usage").children].map((one) => one.getBoundingClientRect()).filter((one) => one.top < bottom);
    return [$("open-settings").getBoundingClientRect().left, ...seen.map((one) => one.width)];
  };
  const [short, long] = [others("newAgent"), others("tabs.add")];
  if (short.length !== long.length || short.some((at, i) => Math.abs(at - long[i]) > 0.05)) put(node, t("newAgent"));
}
const sizes = new ResizeObserver(() => fitNew(true));
sizes.observe(bar);

let cardOf = null; // the agent whose card is in the panel

/** Draws the card of the agent in the panel if its account is full or nearly so, and answers all that decides what its
 *  buttons do. */
function renderFull(s) {
  const full = s && !side.isCovered() && !side.current.starting ? side.fullOf(s, state.accounts) : null;
  cardOf = full ? s.key : null;
  $("side-full").hidden = !full;
  $("say").classList.toggle("covered", Boolean(full));
  if (!full) return "";
  const { near, next } = full;
  const other = next !== null; // an empty name is that of the usual one
  const own = calledAs(s.tool, s.account ?? "");
  put($("side-full-text"), full.full ? t("accounts.full", own, untilOf(full.until * 1000, t)) : t("accounts.near", own, Math.round(near.percent), untilOf(near.until * 1000, t)));
  // Claude Code itself waits only for a reset that is less than a day away, and not in the background.
  const left = full.until * 1000 - Date.now();
  put($("side-full-note"), full.full && other && s.tool === "claude" && !s.job && left > 0 && left < 86_400_000 ? t("accounts.alone") : "");
  const words = $("side-full-text").parentElement;
  const all = words.textContent.trim();
  if (words.title !== all) words.title = all;
  const wait = t(!full.full ? "accounts.notNow" : other ? "accounts.wait" : "accounts.seen");
  put($("side-full-wait"), wait);
  $("side-full-wait").setAttribute("aria-label", t("accounts.about", wait, nameOf(s), accountName({ tool: s.tool, name: s.account ?? "" })));
  $("side-full-go").hidden = !other;
  putCut($("side-full-go"), other ? t(canChange(s) ? "accounts.goOn" : "accounts.startWith", calledAs(s.tool, next)) : "");
  return JSON.stringify([s.key, next, canChange(s), full.full]);
}

/** The button of the card that had the keys is gone. They go to what the user can do next, and not to the terminal: there
 *  the next one would be typed. */
function leaveButton() {
  const next = [$("side-full-wait"), $("say-text"), $("side-close")].find((node) => node.offsetWidth && !node.disabled);
  next?.focus();
  strayUntil = Infinity;
}

/** Claude Code can go on with a conversation with another account. The others have no way to. */
function renderSideAccount(s) {
  // The one that it has is there in any case, also where that is listed under another name or not opened from here.
  const own = s?.account ?? "";
  const list = accountsOf("claude").filter((a) => !a.watched || a.name === own);
  if (own && !list.some((a) => a.name === own)) list.push({ id: `claude@${own}`, tool: "claude", name: own });
  const select = $("side-account");
  select.hidden = list.length < 2 || !canChange(s) || side.current.starting !== null;
  if (select.hidden || document.activeElement === select) return;
  sync(select, list, (a) => a.id, (a) => { const o = el("option"); o.value = a.name; return o; }, (o, a) => put(o, t("accounts.with", accountName(a))));
  select.value = s.account ?? "";
}
$("side-account").addEventListener("change", () => {
  const name = $("side-account").value;
  $("side-account").blur();
  const s = find(side.current.key);
  if (s && name !== (s.account ?? "")) bringHere(s, name);
  render();
});

// ---- the settings
/** What the page keeps after a change that the user has made: `next` has what is different now. */
async function change(work, words = reason) {
  try {
    const next = await work();
    failure = null;
    onState({ ...state, ...next });
  } catch (error) {
    failure = words(error);
  }
  render();
}
const set = (patch) => change(async () => ({ settings: await invoke("set_settings", { patch }) }), (error) => wordsFor(error, "error") ?? t("saveFailed"));
const chooseAccount = (tool, name) => change(async () => {
  await invoke("choose_account", { tool, name });
  return { accounts: state.accounts.map((a) => (a.tool === tool ? { ...a, chosen: a.name === name } : a)) };
});
const accountReason = (code) => wordsFor(code, "launchError", "error") ?? t("error.failed");
function accountFailed(account, code) {
  trouble = { key: "settings", text: t("named", `${toolName(account.tool)} · ${accountName(account)}`, accountReason(code)) };
  render();
}
async function forgetAccount(account, folder) {
  const { tool, name } = account;
  if (!(await confirmed({ title: t("accounts.forgetH", `${toolName(tool)} · ${accountName(account)}`), text: t("accounts.forgetText", folder), yes: t("accounts.forgetYes") }))) return;
  await invoke("forget_account", { tool, name }).catch((code) => accountFailed(account, code));
}

let looking = false; // the tools are being asked, because the user wants to know it now
async function lookAgain() {
  if (looking) return;
  looking = true;
  render();
  await invoke("ask_accounts").catch(() => {});
  looking = false;
  renderAwake();
}

/** The app tells of the rules with the board, which comes right after the answer. */
const keepRule = (rule) => invoke("rule_put", rule);
const ruleReason = (code) => (code === "noFolder" ? t("launchError.noFolder") : reason(code));
function ruleFailed(folder, code) {
  trouble = { key: "settings", text: t("named", shortPath(folder, state.home), ruleReason(code)) };
  render();
}
async function removeRule({ tool, folder, name }) {
  if (!(await confirmed({ title: t("accounts.removeH", shortPath(folder, state.home)), text: t("accounts.removeText", `${toolName(tool)} · ${accountName({ tool, name })}`), yes: t("remove") }))) return;
  await invoke("rule_remove", { tool, folder }).catch((code) => ruleFailed(folder, code));
}

/** What the section of the accounts and its dialog are drawn from. */
const forAccounts = () => ({ state, t, span, toolName, accountName, foldersBefore, chooseAccount, invoke, accountReason, signIn, accountFailed, forgetAccount, looking, lookAgain, keepRule, removeRule, ruleReason, ruleFailed, isMeant: () => meant });

/** The app tells of the new list with the board, which comes right after the answer. */
const addOwn = (own) => invoke("own_add", { own });
const ownReason = (code) => wordsFor(code, "own.error", "error") ?? t("error.failed");
function ownFailed(name, code) {
  trouble = { key: "settings", text: `${name}: ${ownReason(code)}` };
  render();
}
async function removeOwn(id) {
  const name = toolName(id);
  if (await confirmed({ title: t("own.removeH", name), text: t("own.removeText", id), yes: t("remove") })) await invoke("own_remove", { program: id }).catch((code) => ownFailed(name, code));
}
let signing = null; // the last sign-in that was opened: { id, tool, account }, and `ended` once its terminal has
/** Back to the accounts, where it stands who has signed in, and whether that is an account which is there already. Only from
 *  the terminal of the sign-in: who is somewhere else by then stays there. One that has failed says why, and that stays too. */
function afterSignIn() {
  if (!signing?.ended) return;
  const { id, tool, account, ended } = signing;
  const now = accountsOf(tool).find((a) => a.name === (account ?? ""));
  if (side.current.terminal !== id) signing = null;
  if (!signing || now?.signedIn !== true || !(now.at > ended)) return;
  signing = null;
  showSettings("accounts");
}
/** The tool's own way to sign in, in a terminal here that is the user's own: nothing is typed there but by them. */
async function signIn(tool, account = chosenName(tool)) {
  const about = { tool: SHELL, account: null, folder: state.home, name: state.tools.find(({ id }) => id === tool)?.login };
  if (!about.name || side.current.starting) return;
  const section = settingsOpen();
  closeSettings();
  side.prepare(about);
  render();
  const waiting = () => side.current.starting === about;
  try {
    const id = await openHere({ signIn: { tool, account: can(tool, "accounts") ? account : null } }, about);
    signing = { id, tool, account };
    if (waiting()) side.open(null, id);
  } catch (code) {
    if (waiting()) side.goBack();
    if (section) openSettings();
    trouble = { key: "settings", text: `${toolName(tool)}: ${reason(code)}` };
  }
  render();
}

/** What the section of the tools is drawn from. */
const forOwn = () => ({ t, addOwn, ownReason, ownFailed, removeOwn, signIn, accountOf, chosenName });

function renderSettings() {
  const button = $("open-settings");
  button.classList.toggle("marked", Boolean(newer));
  // On a Mac the menu of the app says the shortcut. Windows has no such menu.
  button.title = [newer ? t("update.to", newer.version) : "", mac ? "" : withKeys(t("settings"), "settings")].filter(Boolean).join("\n");
  const tools = state?.tools.filter((tool) => tool.id !== SHELL);
  drawSettings({ ...forAccounts(), ...forOwn(), tools, lang, invoke, set, beat, version, newer, update, auto, log, find, nameOf, fullName, apart, toolOf, reason, closeIdle, closeAllIdle, schedules, starting, readSchedules, switchSchedule, runSchedule, removeSchedule, editSchedule: (id) => openEditor(scheduleOf(id)) });
}
function showSettings(id) {
  openSettings(id);
  render();
}
const renderUse = () => drawUse({ ...forAccounts(), showSettings });
function leaveSettings() {
  closeSettings();
  render();
}
$("open-settings").addEventListener("click", () => (settingsOpen() ? leaveSettings() : showSettings()));
$("settings-done").addEventListener("click", leaveSettings);
let meant = true; // whether the last click there was aimed at what it has reached
// What went wrong there is over once the user does something else there. Heard before the button itself is.
$("settings").addEventListener("click", (event) => {
  meant = [settlePlans, settleRules].every((place) => isMeant(place, event)); // what goes now moves the list too, and that is no reason to take no click
  if (trouble?.key !== "settings" || !event.target.closest("button, input")) return;
  trouble = null;
  render();
}, true);
$("usage").addEventListener("click", () => { openUse(); render(); });
$("idle").addEventListener("click", () => showSettings("automation"));

// ---- a newer version of this app
let version = "";
let newer = null; // { version, notes, percent }: percent only while it is on its way
async function update() {
  if (!newer || newer.percent !== null) return;
  failure = null;
  // Asked again when more agents were started while the new version was on its way.
  for (let end = false; ; end = true) {
    try {
      return await invoke("update_now", { end });
    } catch (error) {
      if (error !== "agentsRun") {
        failure = reason(error);
        return render();
      }
      // The app refuses for an agent that runs here as for one that waits in the line.
      const waiting = auto.queue.length;
      const open = !waiting || [...terminals.values()].some((one) => !one.ended);
      if (!(await confirmed({ title: t("confirm.updateH", newer.version, open), text: t("confirm.update", open, waiting), yes: t("confirm.updateYes") }))) return;
    }
  }
}

// ---- a new agent
let chosen = null;
let account = ""; // its name, or ANOTHER
let byHand = false; // the user has said which account, since the dialog opened: no rule for a folder counts then
const ANOTHER = "+"; // no account can have this name
let phone = false; // whether the user can go on with it on a phone, where its maker has a way for that
let held = null; // what the app said of the computer when it would hold this agent, while the user is asked about that
let openings = 0; // how often the dialog was opened: an answer that comes late may be about another agent
let recent = []; // folders used before, newest first
try {
  recent = JSON.parse(localStorage.getItem("folders")) ?? [];
} catch {}

/** Of an account in a menu: its name, and whose it is. */
const accountWords = (a) => (a.email ? `${accountName(a)} (${a.email})` : accountName(a));
/** Where agents have worked before, without the home folder: that is nobody's project. */
const foldersBefore = () => [...new Set([...recent, ...state.groups.map((g) => g.root)])].filter((f) => f && f !== state.home).slice(0, 6);
/** The folder that somebody has typed, in full. */
const inFull = (typed) => (typed.startsWith("~") ? state.home + typed.slice(1) : typed);

/** Only a terminal of this window can be typed to, and only once its tool says that it waits. */
const hasFirst = () => can(chosen, "full") && !$("outside").checked;
/** Whether it opens in the user's own terminal app. For a shell they need no help with that. */
const goesOutside = () => $("outside").checked && chosen !== SHELL;

function renderNew() {
  if (!$("new").open || !state) return;
  put($("new-h"), t(chosen === SHELL ? "newTerminal" : "newAgent"));
  drawCards($("tools"), "tool", state.tools.filter((tool) => tool.installed).map(({ id }) => [id, toolName(id)]), chosen, (id) => { chosen = id; byHand = false; put($("new-error"), ""); renderNew(); });
  const accounts = toOpen(chosen);
  const rule = byHand ? null : ruleOf(chosen, $("folder").value.trim(), state.rules);
  if (!byHand) account = rule?.name ?? chosenName(chosen);
  // The app has told of no rule then, and perhaps not of every account. The one that stands there is what the agent gets.
  const unread = !byHand && state.accountsUnread;
  putCut($("account-why"), rule ? t("accounts.fromRule", shortPath(rule.folder, state.home)) : unread ? t("accounts.unreadShort") : "");
  $("account-row").hidden = !can(chosen, "accounts") || !accounts.length;
  drawOptions($("account"), [...accounts.map((a) => [a.name, accountWords(a)]), [ANOTHER, t("accounts.add")]], account);
  $("account-name").hidden = account !== ANOTHER;
  put($("account-hint"), account === ANOTHER ? t("accounts.addHint", `~/${state.tools.find(({ id }) => id === chosen)?.home}-${$("account-name").value.trim() || "work"}`, can(chosen, "shares")) : "");
  $("first-row").hidden = !hasFirst();
  $("outside-check").hidden = chosen === SHELL;
  put($("launch-hint"), t(chosen === SHELL ? "shellHint" : "launchHint"));
  $("phone-check").hidden = !can(chosen, "phone");
  const outside = $("outside").checked;
  $("phone").disabled = outside;
  $("phone").checked = phone && !outside; // there it starts without that
  const about = can(chosen, "phone") ? (outside ? "phoneHere" : phone ? `confirm.phone.${chosen}` : "") : { codex: "phoneCodex", copilot: outside ? "phoneHere" : "phoneCopilot" }[chosen] ?? "";
  put($("phone-hint"), about && t(about));
  put($("absent"), noTools() ? t("noTools") : ""); // which tools there are is in Settings, under Agents
  put($("new-start"), t("start", toolName(chosen))); // in a low window the tool itself can be out of sight
  $("new-start").hidden = held !== null;
  for (const id of ["held-why", "held-anyway", "held-wait"]) $(id).hidden = held === null;
  put($("held-why"), held ? heldWords(held) : "");
  $("launch-hint").hidden = held !== null; // the question has its place
  drawFolders($("folders"), foldersBefore(), state.home, (folder) => { $("folder").value = shortPath(folder, state.home); put($("new-error"), ""); held = null; renderNew(); });
  markEdge();
}
const ruleOf = createRuleOf(renderNew);
const markEdge = slides($("new-form"));

let hadKeys = document.body; // what had the keys last behind the dialogs, also when it has gone since, as an answered card has
document.addEventListener("focusin", ({ target }) => { if (!target.closest("dialog")) hadKeys = target; });
/** Whether the user is at nothing behind the dialogs. When what had the keys goes, the browser says that nothing has them,
 *  but the next key can still be meant for it, or for what comes after it. */
const atNothing = () => document.activeElement === document.body && hadKeys.offsetWidth > 0 && !hadKeys.disabled;

/** `what`: what it is filled in with, any of { tool, folder, account }. The user can still change all of it. */
function openNew(what = {}) {
  if (!state || $("new").open) return;
  hadKeys = document.activeElement; // what went before this has nothing to do with the new agent
  put($("new-error"), "");
  held = null;
  openings++;
  const usable = (id) => state.tools.some((tool) => tool.id === id && tool.installed);
  if (usable(what.tool)) chosen = what.tool;
  if (!usable(chosen)) chosen = [localStorage.getItem("tool"), ...state.tools.map((tool) => tool.id)].find(usable) ?? null;
  if (what.folder) $("folder").value = shortPath(what.folder, state.home);
  $("folder").value ||= shortPath(recent[0] ?? state.groups[0]?.root ?? "", state.home);
  byHand = what.account !== undefined && chosen === what.tool; // or `renderNew` decides
  if (byHand) account = what.account;
  $("account-name").value = "";
  phone = state.settings.phoneNew; // each time a new choice: it sends the conversation to the maker's servers
  $("new").showModal();
  renderNew();
  $("new-what").scrollTop = 0; // not where it was left the last time
  // No further than it must: the browser would bring the field into the middle, and the chosen tool out of sight.
  // A first message that is left from the last time goes with this agent, so the user sees it before anything else.
  const field = $(hasFirst() && $("first").value.trim() ? "first" : "folder");
  field.focus({ preventScroll: true });
  field.scrollIntoView({ block: "nearest" });
}
$("folder").addEventListener("input", renderNew);
$("account").addEventListener("change", () => { account = $("account").value; byHand = true; renderNew(); if (account === ANOTHER) $("account-name").focus(); });
$("account-name").addEventListener("input", renderNew);
$("phone").addEventListener("change", () => { phone = $("phone").checked; renderNew(); });
$("outside").addEventListener("change", renderNew);
// The browser brings only the line with the cursor into sight.
$("first").addEventListener("focus", () => $("first").scrollIntoView({ block: "nearest" }));

$("new-cancel").addEventListener("click", () => $("new").close());

function heldWords({ held, working, load }) {
  if (held === "most") return t("queue.held.most", working, state.settings.mostWorking);
  if (held === "memory" && goesBy(load) === "pressure") return t("queue.held.pressure"); // no percentage has decided it
  return t(`queue.held.${held}`, Math.round((held === "memory" ? load?.mem : load?.cpu) ?? 0));
}
/** The question was about the agent as it was chosen then. */
function unhold() {
  if (!held) return;
  held = null;
  renderNew();
}
// A field with text says "change" only when the focus leaves it, and the question itself takes the focus. A menu says
// "input" before what was chosen in it is known here, and would be drawn as it was.
for (const [kind, ofText] of [["input", true], ["change", false]]) $("new-what").addEventListener(kind, ({ target }) => { if (target.matches("[type=text], textarea") === ofText) unhold(); });
for (const [id, line] of [["held-anyway", false], ["held-wait", true]]) {
  // One of them stands where the button was that has brought the question. The second half of a double click there is no
  // answer.
  $(id).addEventListener("click", ({ detail }) => { if (detail < 2) start(line); });
}

/** Opens a terminal here: { id }, or { queued } when the agent waits in the line now, or { full }: nothing has happened,
 *  and that is why the user has to be asked first. */
async function openOrAsk(what, about, line) {
  // There can be room again before the app has said why there was none. Then it is asked once more, and not for ever.
  for (let i = 0; i < 4; i++) {
    try {
      return { id: await openHere(what, about, line) };
    } catch (code) {
      if (code === "queued") return { queued: true };
      if (code !== "held") throw code;
      const now = await askAuto();
      if (now.held) return { full: now };
    }
  }
  throw "failed";
}

/** Says in the dialog what is wrong. That can leave its upper part less room than it needs. */
function refuseNew(words) {
  put($("new-error"), words);
  markEdge();
}

/** Opens what the dialog is about. `line`: what the user has answered when they were asked whether it waits in the line. */
async function start(line = null) {
  if ($("new-start").disabled) return; // the app has not answered yet
  if (!chosen) return refuseNew(t("launchError.noTool"));
  // All that is chosen now. The answers can take a while, and nobody who goes on clicking there means this agent.
  const [typed, mine, tool, picked, outside] = [$("folder").value.trim(), openings, chosen, byHand, goesOutside()];
  const [first, onPhone] = [hasFirst() && $("first").value.trim() ? $("first").value : null, phone && can(tool, "phone")];
  let name = can(tool, "accounts") ? account : null;
  const stays = () => $("new").open && mine === openings; // the user has neither closed it nor begun anew
  // Closing the dialog does not call the agent back, and who goes nowhere else then sees it as always.
  const before = place();
  $("new-start").disabled = true;
  let undo = () => {};
  try {
    const folder = inFull(typed);
    if (name !== null && !picked) name = await accountIn(tool, typed, state.rules, chosenName);
    if (name === ANOTHER) {
      name = await invoke("add_account", { tool, name: $("account-name").value, share: can(tool, "shares") });
      // From now on it is there, also if the rest fails: the tool asks the user to sign in to it.
      if (mine === openings && chosen === tool && account === ANOTHER) account = name;
    }
    if (outside) await invoke("launch", { tool, folder: typed, account: name });
    else {
      const about = { tool, account: name, folder };
      const what = tool === SHELL ? { shell: { folder: typed } } : { new: { tool, folder: typed, account: name, phone: onPhone, first } };
      // Where a question can come, nothing moves behind the dialog before it is clear that there is none.
      const waits = tool !== SHELL && (line ?? (state.settings.mostWorking > 0 || state.settings.holdBusy));
      if (!waits) {
        $("new").close(); // the terminal has to be visible to know its size
        const [settings, has] = [settingsOpen(), document.activeElement];
        undo = () => {
          if (side.current.starting !== about) return; // the user has gone somewhere else by now
          side.goBack();
          if (settings) openSettings();
          render();
          has.focus(); // the dialog gives the keys back to that when it closes
        };
        closeSettings();
        side.prepare(about);
        render(); // whatever stands above and under it has its place before it is measured
      }
      const { id, queued, full } = await openOrAsk(what, about, line);
      if (full) {
        undo();
        if (mine === openings && (stays() || !waits)) ask(full);
        return;
      }
      if (first && $("first").value === first) $("first").value = "";
      // The answer can be here before the page has heard that there is one more in the line.
      if (queued) await askAuto().catch(() => {});
      const there = stays();
      const shows = waits ? there || (mine === openings && place() === before) : side.current.starting === about;
      if (waits && shows) $("new").close();
      if (queued) {
        if (shows) showLine(true);
      } else {
        began(id, first);
        // Who has closed the dialog may be writing to the agent on the screen by now. That one stays there and keeps the
        // keys, and the new one is a tab beside it. Nor does its terminal take them from a button that they have gone to.
        if (shows && (there || !waits || !side.isOpen())) {
          const free = atNothing(); // asked first: Settings close now, and in a narrow window the panel covers the board
          closeSettings();
          side.open(null, id, there || !waits || (free ? false : null));
        }
        render();
      }
    }
    recent = [folder, ...recent.filter((f) => f !== folder)].slice(0, 6);
    localStorage.setItem("folders", JSON.stringify(recent));
    localStorage.setItem("tool", tool);
    if (stays()) $("new").close();
  } catch (code) {
    undo();
    held = null;
    if (!$("new").open) $("new").showModal();
    render();
    if (code === "noFolder" || line !== null) $("folder").focus(); // most likely a typing error; and the buttons of the question are gone
    refuseNew(wordsFor(code, "launchError", "error") ?? t("launchError.failed"));
  } finally {
    $("new-start").disabled = false;
  }
}

/** Asks in the dialog itself whether the agent waits. */
function ask(full) {
  held = full;
  put($("new-error"), "");
  if (!$("new").open) $("new").showModal();
  render();
  $("held-wait").focus();
}

$("new-form").addEventListener("submit", (event) => {
  event.preventDefault();
  if (!held) start(); // Enter in a field does not answer a question
});
document.addEventListener("click", (event) => {
  if (event.target.closest?.("[data-new]")) openNew();
});
// One press of Enter does one thing. What had the focus can be gone while the key is still down, and each repeat would do
// something to what has it now: take one after the other out of the line, say yes to a question, start what a dialog says,
// or answer what a tool asks in a terminal that has just come up. So a repeat counts only where the key was pressed, as in
// a terminal or in a text of several lines, and never on a button. This comes before anything else hears of the key.
let pressed = null;
document.addEventListener("keydown", (event) => {
  if (event.key !== "Enter") return;
  if (!event.repeat) pressed = event.target;
  else if (event.target !== pressed || event.target.closest?.("button")) {
    event.preventDefault();
    event.stopPropagation();
  }
}, true);
addEventListener("blur", () => { pressed = null; }); // one that is pressed in another app is not heard here, only its repeats
// A button can go by itself in the moment in which somebody presses a key for it. What has the keys then (`leaveButton`)
// would take that for its own, and so would whatever Tab leads to from there: the box would send a half-typed message, the
// panel would close, and a terminal would answer what its agent asks. So the first key that does something does nothing,
// however late it comes, as who has not looked does not know it. The next one counts, and so does any after another sign
// that they know where they are.
let strayUntil = 0; // until when a key that does something was meant for a button that is gone
let swallowed = null; // the last key that did nothing for that reason
/** Enter does something everywhere, and the space bar where it is no letter in a text. Tab leads on to the next part, but
 *  a terminal gets every key. */
const acts = ({ target, key }) => key === "Enter" || (key === " " && !target.matches?.("input, textarea:not(.xterm-helper-textarea)")) || (key === "Tab" && target.matches?.(".xterm-helper-textarea"));
const isStray = (event) => performance.now() < strayUntil && acts(event);
const swallow = (event) => { event.preventDefault(); event.stopPropagation(); };
document.addEventListener("keydown", (event) => {
  if (isStray(event)) {
    swallowed = event.key;
    swallow(event);
  } else if (!["Enter", " ", "Tab", "Shift", "Control", "Alt", "Meta"].includes(event.key)) strayUntil = 0;
}, true);
document.addEventListener("keyup", (event) => {
  if (!isStray(event) || (event.key === "Tab" && swallowed !== "Tab")) return; // the Tab that has led into a terminal goes up there
  swallowed = null;
  swallow(event);
  strayUntil = performance.now() + 600;
}, true);
for (const what of ["pointerdown", "input"]) document.addEventListener(what, () => { strayUntil = 0; }, true);
// A terminal takes the keys once the app has answered, and by then a second press can be on its way to the button that has
// opened it. One that comes later was pressed for the terminal, whatever had the keys before.
let byKey = false; // whether the user did the last thing with Enter or the space bar
document.addEventListener("keydown", ({ key }) => { byKey = key === "Enter" || key === " " || (byKey && key === "Tab"); }, true);
document.addEventListener("pointerdown", () => { byKey = false; }, true);
whenTaken(() => { strayUntil = byKey ? performance.now() + 600 : 0; });
document.addEventListener("keydown", (event) => {
  if (document.querySelector("dialog[open]")) return; // it comes first
  // One that belongs to an input method closes only what that shows.
  if (event.key === "Escape" && !event.isComposing && event.keyCode !== 229 && settingsOpen()) leaveSettings();
  const what = shortcut(event, mac);
  if (!what || (mac && what === "settings")) return; // on a Mac the app's own menu has that one
  event.preventDefault();
  // Who holds the keys down goes on from one terminal to the next, and does nothing else twice.
  if (!event.repeat || what === "next" || what === "prev") follow(what);
});

/** Does what a shortcut stands for (keys.js). */
function follow(what) {
  if (what === "new") return openNew();
  if (what === "settings") return showSettings();
  if (what === "wide") return $("side-wide").offsetWidth ? turnWide(settingsOpen()) : undefined; // only where the button is
  if (what === "say") return $("say-text").focus(); // where there is none, nothing happens
  const at = strip.indexOf(side.current.terminal);
  const id = what === "next" ? strip[(at + 1) % strip.length] : what === "prev" ? strip.at(at < 1 ? -1 : at - 1) : strip[what.split(":")[1] - 1];
  if (id === undefined) return;
  // They have chosen a terminal, as with a click. Whoever writes a message goes on with the next one.
  if (document.activeElement?.matches("input, select")) document.activeElement.blur();
  openTab(id);
}

// A reload would lose what is half typed, and the place where the user is.
addEventListener("keydown", (event) => {
  if (event.key === "F5" || ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "r")) event.preventDefault();
});
addEventListener("contextmenu", (event) => { if (!event.target.closest?.("input, textarea:not(.xterm-helper-textarea)")) event.preventDefault(); });

/** For everything that comes by itself, over and over. What it brought is drawn when the page is seen again. */
const renderAwake = () => { if (awake()) render(); };

// Listen first, then ask for what was sent before this page was ready.
await listen("state", ({ payload }) => { onState(payload); renderAwake(); afterSignIn(); });
await listen("beat", ({ payload }) => {
  const slept = !awake();
  setBeat(beat = payload);
  attend();
  if (!awake()) return;
  if (slept) render();
  side.readTalk();
});
await listen("settings-asked", ({ payload }) => showSettings(payload));
// Why a choice in the icon's menu was refused, which that cannot say itself, or null after one that has worked. Like all
// that went wrong in Settings it is over once the user does something else there, or leaves.
await listen("refused", ({ payload }) => {
  failure = null;
  if (payload) trouble = { key: "settings", text: reason(payload), byMenu: true };
  else if (trouble?.byMenu) trouble = null;
  renderAwake();
});
await listen("terminal-opened", ({ payload }) => { adopt(payload); showRun(payload); });
await listen("terminal-behind", ({ payload }) => behind(payload));
await listen("auto", ({ payload }) => hear(payload));
await listen("noted", () => { readLog(); readShown(); });
await listen("first-unsent", ({ payload: { key, id, why, text } }) => {
  firstUnsent(id, why, text);
  // Said where the user looks now: they think that it works. One that has ended at once was never on the board.
  const about = terminals.get(id);
  const s = side.current.terminal !== id && (find(key) ?? (about && { ...about, cwd: about.folder ?? "" }));
  if (s) trouble = { key: key ?? `terminal ${id}`, terminal: id, text: t("named", nameOf(s), why === "unsent" ? reason(why) : t("say.first", reason(why))), boxed: true };
  renderAwake();
});
await listen("terminal-ended", ({ payload }) => {
  ended(payload);
  if (signing?.id === payload) signing.ended = Date.now();
  readShown(); // the schedule that has opened it can run again
  if (terminals.get(payload)?.closing) return closeTab(payload);
  side.forgetOld();
  renderAwake();
});
await listen("quit-asked", async ({ payload: { open, waiting } }) => {
  invoke("heard");
  if (await confirmed({ title: t("confirm.quitH", open), text: t("confirm.quit", open, waiting), yes: t("quit") })) invoke("quit");
});
await listen("go-to", ({ payload }) => {
  const s = sessions().find((one) => one.key === payload);
  showsPast = false;
  if (s) openSide(s);
});
await listen("close-asked", async ({ payload }) => {
  invoke("heard");
  if (payload === "stay") return invoke("hide");
  const dialog = $("closing");
  if (!settleLast(dialog)) return;
  const place = t(mac ? "closing.mac" : "closing.windows");
  put($("closing-text"), t("closing.text", place, auto.queue.length));
  const choice = await askWith(dialog, (value) => value);
  if (!choice) return;
  if ($("closing-box").checked) await invoke("set_settings", { patch: { onClose: choice } }).catch(() => {});
  invoke(choice === "stay" ? "hide" : "quit");
});
await listen("newer", ({ payload }) => {
  newer = payload;
  if (!awake()) return;
  renderSettings();
  fitNew();
});
await listen("update-asked", () => { showSettings("about"); update(); }); // there it says how far it is
newer ??= await invoke("get_newer");
await askAuto();
readLog();
version = await invoke("get_version");
for (const terminal of await invoke("terminals")) adopt(terminal); // before the board can lead to one
const [firstState, firstBeat] = await invoke("get_state");
if (firstState && !state) onState(firstState);
if (!beat) setBeat(beat = firstBeat);
render();
document.addEventListener("visibilitychange", () => { attend(); renderAwake(); });
setInterval(renderAwake, 1000); // ages count up, stale data shows
