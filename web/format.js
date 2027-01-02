// Pure helpers: numbers in, plain data out. The words are in i18n.js.

/** The same rule as `count_states` in core/src/monitor.rs. */
export function lampOf({ status, pid }) {
  if (status === "busy" || status === "shell") return "working";
  if (status === "waiting") return "waiting";
  if (status === "blocked") return pid == null ? "stalled" : "waiting";
  return status === "idle" || status === "open" ? status : "unknown";
}

/** A conversation of the maker's own desktop app (`DESKTOP` in core/src/types.rs). It can be read here, and that is all. */
export const isInApp = (session) => session?.kind === "desktop";

export function duration(ms) {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return { unit: "s", a: s };
  if (s < 3600) return { unit: "m", a: Math.floor(s / 60) };
  if (s < 86_400) return { unit: "h", a: Math.floor(s / 3600), b: Math.floor((s % 3600) / 60) };
  return { unit: "d", a: Math.floor(s / 86_400) };
}

/** Nothing for 0: then it is not known. */
export const memory = (mb) => (mb < 1 ? "" : mb < 1000 ? `${mb} MB` : `${(mb / 1024).toFixed(1)} GB`);

/** Old data must never look new: three missed refreshes, and at least five seconds. */
export function freshness(now, beatAt, everyMs) {
  const forMs = now - beatAt;
  return { stale: forMs > Math.max(3 * everyMs, 5000), forMs };
}

export function clock(ms) {
  const d = new Date(ms);
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map((n) => String(n).padStart(2, "0")).join(":");
}

/** Minutes after midnight, as a time of day. */
export const timeOfDay = (minutes) => [Math.floor(minutes / 60), minutes % 60].map((n) => String(n).padStart(2, "0")).join(":");

/** The same the other way round, or null when it is none, as in a field that is not filled in. */
export function minutesOf(text) {
  const found = /^(\d\d):(\d\d)/.exec(text);
  return found && Number(found[1]) * 60 + Number(found[2]);
}

/** The beginning of a text, on one line. The same rule as `beginning` in app/src/auto.rs. */
export function beginning(text) {
  const all = [...text.trim().replace(/\s+/g, " ")];
  return all.length > 120 ? `${all.slice(0, 119).join("")}…` : all.join("");
}

const inside = (path, folder) => folder !== "" && (path.startsWith(`${folder}/`) || path.startsWith(`${folder}\\`));

export function shortPath(path, home) {
  if (path === home && home !== "") return "~";
  return inside(path, home) ? `~${path.slice(home.length)}` : path;
}

/** A folder where there is no room for all of a long one. Its end tells it from the others, so that is what stays: as much
 *  as `most` letters take. A Chinese character is as wide as two. */
export function endOf(path, most) {
  const all = [...path];
  let from = all.length;
  for (let room = most; from > 0; from--) {
    room -= all[from - 1] > "\u10ff" ? 2 : 1;
    if (room < 0) return `…${all.slice(from).join("")}`;
  }
  return path;
}

/** "Edit /a/shop/src/x.ts" in a session that runs in /a/shop reads better as "Edit src/x.ts". */
export function withoutFolder(text, folder) {
  if (folder.length < 2) return text;
  // Only where a path starts: not in the middle of a longer one.
  return text.split(folder).reduce((done, rest) => (/[\s"'=:(]$/.test(done) && /^[\\/]/.test(rest) ? done + rest.slice(1) : done + folder + rest));
}

/** Where an agent runs: in a terminal of this window ("here"), in that of another app, in the background, or in the maker's
 *  own app. */
export const placeOf = (session) => (isInApp(session) ? "app" : session.terminal ? "here" : session.job || session.kind === "background" ? "background" : "elsewhere");
/** One account of one tool, as one word. */
export const accountKey = ({ tool, account }) => `${tool}:${account ?? ""}`;

/** `chosen`: the states to show, none meaning all. The same with `accounts` and `places`. */
export function matches(session, { chosen, accounts, places, tool, text }, toolName) {
  if (chosen.size && !chosen.has(lampOf(session))) return false;
  if (accounts?.size && !accounts.has(accountKey(session))) return false;
  if (places?.size && !places.has(placeOf(session))) return false;
  if (tool && session.tool !== tool) return false;
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  const all = [session.name, session.cwd, toolName, session.doing?.text ?? ""].join("\n").toLowerCase();
  return words.every((word) => all.includes(word));
}

/** What ended or finished after `from`: the last word of each agent, newest first. */
export function recapOf(events, from) {
  const last = new Map();
  for (const e of events) if (e.at >= from) last.set(e.key, e);
  return [...last.values()].filter((e) => e.kind !== "waiting").reverse();
}

/** The question and its numbered choices at the end of a terminal's screen, or null when any
 *  part of it is not certain. */
export function menuOf(rows) {
  const choice = (row) => /^\s*[›❯>]?\s*([1-9])\. (\S.*)$/.exec(row ?? "");
  let first = rows.length - 1;
  while (first >= 0 && choice(rows[first])?.[1] !== "1") first--;
  if (first < 0) return null;
  const choices = [];
  let i = first;
  for (; i < rows.length && rows[i].trim(); i++) {
    const found = choice(rows[i]);
    if (found && Number(found[1]) === choices.length + 1) choices.push(found[2].trim());
    else if (found || !/^\s{3,}/.test(rows[i])) return null;
    else choices.push(`${choices.pop()} ${rows[i].trim()}`);
  }
  // The line under a menu that still waits. An answered one further up has none.
  const under = rows.slice(i).filter((row) => row.trim());
  if (choices.length < 2 || !/^\s*press enter to confirm/i.test(under[0] ?? "") || under.length > 2) return null;
  // What is asked can hold such a line too, and would then hide everything above it. The fields
  // stand under the real heading, so one above it means that the heading is somebody's words.
  const above = rows.slice(0, first);
  const top = above.findIndex((row) => /^\s*(Would you like|Do you want) /.test(row));
  const unsure = (row, i) => (i > top && /^\s*(Would you like|Do you want) /.test(row)) || (i < top && /^\s*(Thread|Environment|Reason|Permission rule|Input|Server): /.test(row));
  if (top < 0 || above.some(unsure)) return null;
  if (above.some((row, i) => i > top && /\[… .*lines\]/.test(row))) return null; // Codex left some out
  const text = rows.slice(top, first).map((row) => row.trim()).join("\n").replace(/\n{2,}/g, "\n").trim();
  return { text, choices: choices.map((c) => c.replace(/\s*\((?:[a-z]|esc|enter)\)$/, "")) };
}

/** Whether this is all that stands in the line where a tool lets the user type: the last one that
 *  begins with its sign, perhaps in a frame. Lists and menus are further in; one that offers
 *  anything else would get the next key. */
export function promptHas(rows, text) {
  const at = rows.findLastIndex((row) => /^([│|]\s?)?[❯›>]/.test(row));
  if (at < 0 || rows[at].replace(/^([│|]\s?)?[❯›>]/, "").replace(/[\s│|]*$/, "").trim() !== text) return false;
  const offered = rows.slice(at + 1).map((row) => /^\s+[❯›>]\s*(.*)$/.exec(row)?.[1]);
  return offered.every((label) => label === undefined || label.startsWith(text));
}

/** The day of a time, counted back from now: 0 is today. */
export function daysAgo(now, at) {
  const day = (ms) => new Date(ms).setHours(12, 0, 0, 0);
  return Math.max(0, Math.round((day(now) - day(at)) / 86_400_000));
}

/** A day and a time of day. Nothing in it goes stale before the day is over. `today`, `tomorrow`: the words for those, or
 *  an empty string for none. */
export function timeOf(at, t, today = t("day.0"), tomorrow = t("day.next")) {
  const [day, ago, ahead] = [new Date(at), daysAgo(Date.now(), at), daysAgo(at, Date.now())];
  const near = ahead === 1 ? tomorrow : ahead > 1 && ahead < 7 ? t(`day.of.${day.getDay()}`) : ahead > 1 || ago > 1 ? null : ago ? t("day.1") : today;
  const date = near ?? day.toLocaleDateString(t("htmlLang"), { month: "short", day: "numeric" });
  return [date, day.toLocaleTimeString(t("htmlLang"), { hour: "2-digit", minute: "2-digit", hourCycle: "h23" })].filter(Boolean).join(" ");
}

/** Until when something is so, within a sentence: only the time of day when that is today, and nothing for a time that is
 *  over or not known. */
export const untilOf = (at, t) => (at > Date.now() ? timeOf(at, t, "", t("day.tomorrow")) : "");

const letters = (text) => text.replace(/[^\p{L}\p{N}]/gu, "");

/** Whether a terminal's screen shows this text, whatever its line breaks and frames. */
export function screenHas(screen, text) {
  const wanted = letters(text).slice(0, 60);
  if (wanted.length >= 12) return letters(screen).includes(wanted);
  // A short one, like "ls", is also a part of other words, so there it has to stand by itself.
  const exact = text.trim().replace(/[\\^$.*+?()[\]{}|]/g, "\\$&");
  return wanted.length > 0 && new RegExp(`(^|[^\\p{L}\\p{N}])${exact}($|[^\\p{L}\\p{N}])`, "mu").test(screen);
}
