// What the app finds and does by itself: the section "Automation" of Settings, with the user's schedules, and the word
// above the board that leads there. The app closes nothing. The user does, with the button of each line here. And the new
// agents that wait in the line above the board until there is room.
import { $, button, el, put, putCut } from "./dom.js";
import { lampOf, memory, shortPath, timeOf, timeOfDay } from "./format.js";
import { DAYS, WORKDAYS } from "./schedules.js";
import { addSection, choice, parts, row, toggle } from "./settings.js";
import { sync } from "./sync.js";

/** One of them has to be idle for this long before anything outside the section speaks of them, in milliseconds. */
const WORTH_A_WORD = 30 * 60_000;

/** Whether one that the app has found to be idle still is. The app looks only now and then, and the board is newer. */
export function rests({ key, since }, find) {
  const s = find(key);
  return Boolean(s?.terminal) && lampOf(s) === "idle" && s.since === since && !s.subagentRunning;
}
export const resting = ({ auto, find }) => auto.idle.filter((one) => rests(one, find));

/** How many are idle and what they hold, or an empty string. */
export function idleWords(ctx) {
  const list = resting(ctx);
  if (!list.some(({ since }) => Date.now() - since >= WORTH_A_WORD)) return "";
  return ctx.t("idle.sum", list.length, memory(list.reduce((sum, { mb }) => sum + mb, 0)));
}

/** So many of these names, and before them how many more there are. */
export const few = (names, most) => [Math.max(0, names.length - most), ...names.slice(0, most)];

let now = null; // as the section was last drawn
/** A time or a size, which is only whole on one line. */
const whole = (text) => text.replaceAll(" ", "\u00a0");

let asked = null; // the button whose question came last, if it had the focus: the dialog has that while it is open

/** A button of a line that can go, and the focus with it. */
export const inList = (cls, run) => button(cls, (event) => {
  asked = document.activeElement === event.currentTarget ? event.currentTarget : null;
  run(event);
});

/** Draws a list whose lines have such buttons. When the line that has the focus goes, who takes one after the other with
 *  the keyboard goes on from the same button of the next line that is left, of the one before when there is none, or from
 *  what `last` gives. */
export function keepPlace(rows, last, draw) {
  const [dialog, lines] = [$("confirm"), [...rows.children]];
  const buttonsOf = (line) => [...line.querySelectorAll("button")];
  const has = dialog.open ? asked : document.activeElement;
  const place = lines.findIndex((line) => buttonsOf(line).includes(has));
  draw();
  if (place < 0 || lines[place].isConnected) return;
  const goOn = () => {
    const left = (some) => some.filter((line) => line.isConnected);
    const next = left(lines.slice(place))[0] ?? left(lines.slice(0, place)).at(-1);
    (next ? buttonsOf(next)[buttonsOf(lines[place]).indexOf(has)] : last()).focus();
  };
  if (!dialog.open) return goOn();
  // Nothing behind a question can have the focus. When the dialog closes it finds nobody to give it back to.
  dialog.addEventListener("close", () => {
    const has = document.activeElement;
    if (has === document.body || dialog.contains(has)) goOn();
  }, { once: true });
}

function drawIdle(node, ctx) {
  const { find, nameOf, fullName, apart, toolOf, span, t } = ctx;
  const [title, about, rows, foot] = node.children;
  const list = resting(ctx);
  foot.hidden = list.length < 2;
  put(foot.firstElementChild, t("idle.all"));
  put(title, t("idle.h"));
  put(about, t(list.length ? "idle.about" : "idle.none"));
  rows.hidden = !list.length;
  keepPlace(rows, () => Object.assign(title, { tabIndex: -1 }), () => sync(rows, list, ({ key }) => key, ({ key }) => row({ control: inList("btn", () => now.closeIdle(key)) }), (line, { key, since, mb, runs }) => {
    const s = find(key);
    const facts = [toolOf(s), apart(s).folder, t("idle.for", whole(span(Date.now() - since))), whole(memory(mb)), runs.length && t("idle.runs", ...few(runs, 2))];
    line.update({ label: nameOf(s), facts: facts.filter(Boolean).join(" · ") });
    line.querySelector("b").title = s.cwd;
    put(line.control, t("shut"));
    line.control.setAttribute("aria-label", t("tabs.close", fullName(s)));
  }));
}

/** The agents that wait. What each waits for is what the app has found now: when there is room for one, the first has its
 *  turn within seconds. One that could not start then says why, and waits for the user. `most`: the user's limit. `whyNot`:
 *  the words for such a code. `last`: what has the focus when nobody waits any more. */
export function drawQueue(node, { auto, most, home, t, span, toolOf, nameInLine, whyNot, onStart, onRemove }, last) {
  const rows = node.lastElementChild;
  keepPlace(rows, () => last, () => sync(rows, auto.queue, ({ id }) => String(id), ({ id }) => {
    const [start, out] = [inList("btn", (event) => onStart(id, event)), inList("btn", (event) => onRemove(id, event))];
    const line = row({ control: el("div", "pair", start, out) });
    line.parts = { start, out, tool: el("span", "tag"), schedule: el("span", "tag"), phone: el("span", "tag"), place: el("span", "place"), begins: el("p", "begins") };
    const words = line.firstElementChild;
    words.prepend(line.parts.place, el("div", "line", words.firstElementChild, line.parts.tool, line.parts.schedule, line.parts.phone), line.parts.begins);
    return line;
  }, (line, one) => {
    const { start, out, tool, schedule, phone, place, begins } = line.parts;
    const at = auto.queue.indexOf(one) + 1;
    const why = one.failed ? t("queue.didNot", whyNot(one.failed)) : auto.held ? t(`queue.why.${one.why}`, most) : t("queue.soon");
    line.update({ label: shortPath(one.folder, home), facts: `${t("waitingFor", whole(span(Date.now() - one.since)))} · ${why}`, wrong: Boolean(one.failed) });
    line.querySelector("b").title = one.folder;
    put(tool, toolOf(one));
    putCut(schedule, one.schedule ? t("queue.schedule", one.schedule) : "");
    schedule.hidden = !one.schedule;
    put(phone, t("queue.phone"));
    phone.hidden = !one.phone;
    // These two tell those apart that wait for the same folder.
    put(place, String(at));
    putCut(begins, one.first ?? "");
    begins.hidden = !one.first;
    put(start, t("queue.now"));
    put(out, t("remove"));
    start.setAttribute("aria-label", t("queue.nowOf", at, nameInLine(one)));
    out.setAttribute("aria-label", t("queue.removeOf", at, nameInLine(one)));
  }));
}

/** So many agents may work at once. 0: as many as the user likes. */
const LIMITS = [0, 1, 2, 3, 4, 6, 8];

/** What decides whether memory is nearly full: a Mac has a word of its own for the pressure on it, and elsewhere a
 *  percentage does. Only a reading tells which, and before the first one the page must not say what may be wrong. */
export const goesBy = (load) => (load ? (load.pressure === undefined ? "percent" : "pressure") : "unknown");

/** How full the computer is now. A word that the Mac did not say, or that is not known here, is none: then it is the
 *  percentage, which is still true. There is no number of the processors before the app has looked at them twice. */
function loadWords(load, t) {
  if (!load) return t("starting");
  const level = `limit.level.${load.pressure}`;
  const memory = t(level) === level ? t("limit.memory", Math.round(load.mem)) : t("limit.pressure", t(level));
  return load.cpu === undefined ? memory : t("limit.load", memory, Math.round(load.cpu));
}

/** When the user is asked before one more agent starts. How full the computer is stands there only while they want to be
 *  warned of that: otherwise the app does not look. */
function drawLimit(node, { auto, state, set, t }) {
  const [title, rows, promise] = node.children;
  const { mostWorking, holdBusy } = state.settings;
  put(title, t("limit.h"));
  if (!rows.childElementCount) {
    rows.append(row({ control: choice({ onPick: (value) => set({ mostWorking: value }) }) }), row({ control: toggle({ onChange: (value) => set({ holdBusy: value }) }) }));
    const load = el("p", "small");
    load.id = "load";
    rows.lastElementChild.firstElementChild.append(load);
  }
  const [most, busy] = rows.children;
  most.control.update({ value: mostWorking, options: LIMITS.map((n) => [n, n ? String(n) : t("limit.off")]) });
  most.update({ label: t("limit.most.name"), hint: t("limit.most.hint") });
  busy.control.update({ on: holdBusy, label: t("limit.busy.name") });
  busy.update({ label: t("limit.busy.name"), hint: t(`limit.busy.hint.${goesBy(auto.load)}`) });
  $("load").hidden = !holdBusy;
  put($("load"), loadWords(auto.load, t));
  put(promise, t("limit.promise"));
}

/** The days on which it runs, as people say it: Sunday comes last then. */
function daysOf(days, t) {
  if (days === WORKDAYS) return t("plan.workdays");
  const names = [...DAYS.slice(1), 0].filter((day) => days & (1 << day)).map((day) => t(`plan.day.${day}`));
  return names.length === DAYS.length ? "" : t("plan.on", ...names);
}

/** When it runs, in a few words. */
function whenOf({ kind, days, hours, at, from }, t) {
  if (kind === "every") return t("plan.every", hours, timeOfDay(from));
  const on = kind === "weekly" ? daysOf(days, t) : "";
  return on ? t("plan.weekly", on, timeOfDay(at)) : t("plan.daily", timeOfDay(at));
}

/** What did not even start, by what was wrong. With any other code it did, and its first message was not sent. */
const NOT_STARTED = ["noFolder", "notInstalled", "noAccount", "accountsUnread", "tooLong", "failed"];

/** What became of its last run, or an empty string when there was none. */
function lastOf({ last, open }, ctx) {
  const { t } = ctx;
  if (!last) return "";
  const at = whole(timeOf(last.at, t));
  if (last.how === "started") return t(open ? "plan.last.open" : "plan.last.started", at);
  if (last.how === "failed") return t(NOT_STARTED.includes(last.why) ? "plan.last.failed" : "plan.last.unsent", whyOf(last, ctx), at);
  if (last.how === "queued") return t("plan.last.queued", at);
  const [key, other] = [last.why, "other"].map((why) => `plan.last.${last.how}.${why}`);
  const words = t(key, at);
  return words === key ? t(other, at) : words; // another version of the app has written that
}

/** Whether a terminal is in the way of the next run, and the line above does not say so already. */
const stays = ({ last, open }) => open && last && last.how !== "started" && last.how !== "queued";

/** What the user has the app start at times of their own. */
function drawSchedules(node, ctx) {
  const { schedules, starting, state, toolOf, t } = ctx;
  if (!isNew(node, schedules, ctx, [...starting].join())) return;
  const [title, about, rows, more, promise] = node.children;
  const any = Boolean(schedules?.length);
  put(title, t("plan.h"));
  put(about, t(any ? "plan.about" : "plan.none"));
  put(promise, t("plan.promise"));
  put(more.firstChild, t("plan.add"));
  about.hidden = more.hidden = !schedules; // the app has not said yet whether there are any
  rows.hidden = promise.hidden = !any;
  keepPlace(rows, () => more.firstChild, () => sync(rows, schedules ?? [], ({ id }) => String(id), ({ id }) => {
    // These two do something at once. The others open a dialog, which has the name of the schedule in it.
    const on = toggle({ onChange: (on) => { if (now.isMeant()) now.switchSchedule(id, on); } });
    const run = button("btn", (event) => { if (event.detail < 2 && now.isMeant()) now.runSchedule(id); });
    const [edit, out] = [button("btn", () => now.editSchedule(id)), inList("btn", () => now.removeSchedule(id))];
    const first = el("span", "small");
    first.id = `plan-first-${id}`;
    const line = row({ control: el("div", "plan", el("div", "line", first, on), el("div", "pair", run, edit, out)) });
    line.parts = { on, run, edit, out, first, phone: el("span", "tag"), when: el("span"), next: el("span", "next"), last: el("p", "small"), still: el("p", "small") };
    const words = line.firstElementChild;
    words.prepend(el("div", "line", words.firstElementChild, line.parts.phone));
    words.append(el("p", "", line.parts.when, line.parts.next), line.parts.last, line.parts.still);
    return line;
  }, (line, one) => {
    const { on, run, edit, out, first, phone, when, next, last, still } = line.parts;
    const { id, name, tried } = one;
    line.update({ label: name, facts: `${toolOf(one)} · ${shortPath(one.folder, state.home)}` });
    line.querySelector("b").title = one.folder;
    put(phone, t("plan.onPhone"));
    phone.hidden = !one.phone;
    put(when, whenOf(one.when, t) + (one.next ? " · " : ""));
    put(next, one.next ? t("plan.next", timeOf(one.next, t)) : "");
    put(last, lastOf(one, ctx));
    last.classList.toggle("wrong", one.last?.how === "failed" || one.last?.how === "missed");
    put(still, stays(one) ? t("plan.stays") : "");
    on.update({ on: one.on, label: name, disabled: !tried });
    put(first, t("plan.tryFirst"));
    first.hidden = tried;
    if (tried) on.removeAttribute("aria-describedby");
    else on.setAttribute("aria-describedby", first.id);
    for (const [node, words] of [[run, tried ? "plan.run" : "plan.try"], [edit, "plan.change"], [out, "plan.delete"]]) {
      put(node, t(words));
      node.setAttribute("aria-label", t("plan.of", t(words), name));
    }
    // It is not disabled: whoever has pressed it with a key would lose their place.
    run.setAttribute("aria-disabled", String(starting.has(id)));
  }));
}

/** The page's own words for a code that the app wrote down. They are about then: the user reads them later. */
function whyOf({ why }, { reason, t }) {
  const key = `did.why.${why}`;
  return t(key) === key ? reason(why) : t(key);
}

/** Whether `why` is what stood last in the terminal of an agent that ended before anybody saw it. Otherwise it is a code. */
const hasLastWords = ({ kind }) => kind === "ended";

/** What happened, in a sentence, or only the name of the agent when there are no words for that yet. */
function sentenceOf(one, ctx) {
  const name = ctx.nameOf({ ...one, cwd: one.folder });
  const key = `did.says.${one.kind}`;
  const words = ctx.t(key, name, hasLastWords(one) ? one.why : whyOf(one, ctx));
  return words === key ? name : words;
}

const written = new Map(); // a part, and what it was last drawn from
/** Whether this list has to be drawn. It can be long and changes rarely, so that is not so each time the page is. `more`:
 *  what else is said in it. */
function isNew(node, list, { lang }, more) {
  const from = [list, lang, new Date().toDateString(), more]; // "Today" is another day tomorrow
  if (written.get(node)?.every((one, i) => one === from[i])) return false;
  written.set(node, from);
  return true;
}

function drawLog(node, ctx) {
  const { log, state, toolOf, t } = ctx;
  // An entry can say no account, as each one of an older version does. Then none is named here, also not the usual one.
  const tools = log.map((one) => toolOf({ ...one, account: one.account ?? null }));
  if (!isNew(node, log, ctx, tools.join("\n"))) return;
  const [title, none, rows] = node.children;
  put(title, t("did.h"));
  put(none, t("did.none"));
  none.hidden = log.length > 0;
  rows.hidden = !log.length;
  rows.replaceChildren(...log.map((one, i) => {
    const about = [tools[i], shortPath(one.folder, state.home)].filter(Boolean).join(" · ");
    const last = hasLastWords(one) && one.why ? [el("pre", "", one.why)] : [];
    return el("div", "did", el("span", "at", timeOf(one.at, t)), el("div", "", el("p", "", sentenceOf(one, ctx)), ...last, el("p", "small", about)));
  }));
}

addSection({
  id: "automation",
  title: "sections.automation",
  mark: idleWords,
  draw(root, ctx) {
    now = ctx;
    const [idle, limit, schedules, did] = parts(root, () => {
      const [about, rows] = [() => el("p", "small"), () => el("div", "rows")];
      const part = (id, ...inside) => Object.assign(el("section", "project", el("h3"), ...inside), { id });
      const add = Object.assign(button("btn", () => now.editSchedule()), { id: "schedule-add" });
      const all = inList("btn", () => now.closeAllIdle());
      return [part("idle-list", about(), rows(), el("div", "add", all)), part("limit", rows(), about()), part("schedules", about(), rows(), el("div", "add", add), about()), part("did", about(), rows())];
    });
    drawIdle(idle, ctx);
    drawLimit(limit, ctx);
    drawSchedules(schedules, ctx);
    drawLog(did, ctx);
  },
  enter: ({ readSchedules }) => readSchedules(),
});
