// The dialog in which the user sets up a schedule: what starts, and when. The list of them is in auto.js. Whether it is
// right is for the app to say (`check` in core/src/schedule.rs). The page only says it beside the field.
import { $, confirmed, el, put, putCut } from "./dom.js";
import { accountIn, card, createRuleOf, drawCards, drawFolders, drawOptions, slides } from "./form.js";
import { minutesOf, shortPath, timeOfDay } from "./format.js";
import { sync } from "./sync.js";

const KINDS = ["daily", "weekly", "every"];
const HOURS = [1, 2, 3, 4, 6, 8, 12];
/** The first bit is Sunday, and calendars begin with it in both languages. */
export const DAYS = [0, 1, 2, 3, 4, 5, 6];
export const WORKDAYS = 0b0111110;
/** No minute of a day, for a field that has no time in it. */
const NO_TIME = 1440;
/** What each code of the app is about. Any other one is said above the buttons. */
const FIELDS = { badName: "plan-name", badTool: "plan-tools", badFolder: "plan-folder", badFirst: "plan-first", badWhen: "plan-time" };

let ctx = null; // as the page was last drawn
let old = null; // the one that is changed, as it was when the dialog opened, or null for a new one
let now = {}; // what is chosen: { tool, account, byHand, kind, days, phone }. The rest is in its field. `byHand`: the user has picked the account
let bad = null; // what the app has said of it last: { field, words }
let openings = 0; // how often the dialog was opened: an answer that comes late may be about another one
let saving = 0; // which of these the app has been asked to save, and has not answered yet
let leaves = false; // the user wants it closed, and has said so while it was being saved
let begun = ""; // what `filled` gave when the dialog opened

const markEdge = slides($("plan-form"));

/** Only an agent that is read in full can be sent a first message. */
const tools = () => ctx.tools.filter((tool) => tool.full && (tool.installed || tool.id === old?.tool));
const can = (what) => Boolean(ctx.tools.find(({ id }) => id === now.tool)?.[what]);
const folder = () => ctx.inFull($("plan-folder").value.trim());

/** Of the accounts of this tool the one that it had stays, also when it is not there at this moment. */
function accounts() {
  const list = ctx.accountsOf(now.tool).map((a) => [a.name, ctx.accountWords(a)]);
  const had = now.tool === old?.tool ? old.account ?? "" : "";
  return had && !list.some(([name]) => name === had) ? [...list, [had, had]] : list;
}
const account = () => (can("accounts") ? now.account : null);
/** Whether the account is still the one that a new agent would get in this folder. One that is saved keeps its own. */
const follows = () => can("accounts") && !now.byHand && now.tool !== old?.tool;
const ruleOf = createRuleOf(() => drawEditor(ctx));
/** Whether it would start something else than what the user has tried. The app has the same rule (`put`). */
const isOther = () => old !== null && (old.tool !== now.tool || old.folder !== folder() || (old.account ?? "") !== (account() ?? ""));
/** All that the user can have typed and chosen. */
const filled = () => JSON.stringify([{ ...now, account: follows() ? null : now.account, byHand: null }, ["name", "folder", "first", "time", "hours"].map((id) => $(`plan-${id}`).value)]);

export function openEditor(schedule = null) {
  if (!ctx?.state || $("plan").open) return;
  old = schedule;
  const { when } = schedule ?? {};
  const first = [localStorage.getItem("tool"), ...ctx.tools.map(({ id }) => id)].find((id) => ctx.tools.some((tool) => tool.id === id && tool.full && tool.installed));
  const tool = schedule?.tool ?? first ?? null;
  // For the phone each new one begins without it, whatever the switch for new agents says: nobody may be looking.
  now = { tool, account: schedule ? schedule.account ?? "" : ctx.chosenName(tool), byHand: false, kind: when?.kind ?? "daily", days: when?.days ?? WORKDAYS, phone: schedule?.phone ?? false };
  bad = null;
  openings++;
  $("plan-name").value = schedule?.name ?? "";
  $("plan-folder").value = shortPath(schedule?.folder ?? ctx.foldersBefore()[0] ?? "", ctx.state.home);
  $("plan-first").value = schedule?.first ?? "";
  $("plan-time").value = timeOfDay(when?.at ?? when?.from ?? 540);
  $("plan").showModal();
  drawEditor(ctx);
  $("plan-hours").value = String(when?.hours ?? 6);
  begun = filled();
  $("plan-what").scrollTop = 0;
  $("plan-name").focus();
}

/** Closes the dialog. What was typed there is lost then, and a first message can be long, so that needs a yes. */
async function leave() {
  const { t } = ctx;
  if (saving === openings) {
    // It closes by itself as soon as it is saved. The app can still refuse that, and then all that was typed is there.
    // Whoever does not wait for the answer says it once more: see `save`.
    if (!leaves) return void (leaves = true);
  } else if (filled() !== begun && !(await confirmed({ title: t("plan.leaveH"), text: t("plan.leave"), yes: t("plan.leaveYes"), no: t("plan.leaveNo") }))) return;
  $("plan").close();
}

/** Each time the page is drawn. What somebody types stays as it is. */
export function drawEditor(next) {
  ctx = next;
  if (!$("plan").open) return;
  const { t } = ctx;
  put($("plan-h"), t(old ? "plan.edit" : "plan.add"));
  drawCards($("plan-tools"), "plan-tool", tools().map(({ id, name }) => [id, name]), now.tool, (tool) => change({ tool, account: tool === old?.tool ? old.account ?? "" : ctx.chosenName(tool), byHand: false }));
  const rule = follows() ? ruleOf(now.tool, $("plan-folder").value.trim(), ctx.state.rules) : null;
  if (follows()) now.account = rule?.name ?? ctx.chosenName(now.tool);
  const list = accounts();
  const unread = follows() && ctx.state.accountsUnread && list.length > 1;
  putCut($("plan-account-why"), rule ? t("accounts.fromRule", shortPath(rule.folder, ctx.state.home)) : unread ? t("accounts.unreadRules") : "");
  $("plan-account-row").hidden = !can("accounts") || !list.length;
  drawOptions($("plan-account"), list, now.account);
  drawFolders($("plan-folders"), ctx.foldersBefore(), ctx.state.home, (folder) => { $("plan-folder").value = shortPath(folder, ctx.state.home); change({}, "plan-folder"); });
  drawCards($("plan-kinds"), "plan-kind", KINDS.map((kind) => [kind, t(`plan.kind.${kind}`)]), now.kind, (kind) => change({ kind }, "plan-time", "plan-days"));
  $("plan-time").setAttribute("aria-label", t(`plan.kind.${now.kind}`));
  $("plan-days").hidden = now.kind !== "weekly";
  sync($("plan-days"), DAYS, String, (day) => {
    const box = Object.assign(el("input"), { type: "checkbox", value: day });
    box.addEventListener("change", () => change({ days: now.days ^ (1 << day) }, "plan-days"));
    return card(box);
  }, (node, day) => {
    const [box, name] = node.children;
    box.checked = Boolean(now.days & (1 << day));
    node.classList.toggle("chosen", box.checked);
    box.setAttribute("aria-label", t(`plan.weekday.${day}`));
    put(name, t(`plan.day.${day}`));
  });
  $("plan-hours").hidden = now.kind !== "every";
  drawOptions($("plan-hours"), HOURS.map((n) => [n, t("plan.hours", n)]), $("plan-hours").value);
  $("plan-phone-check").hidden = !can("phone");
  $("plan-phone").checked = now.phone;
  put($("plan-phone-hint"), can("phone") && now.phone ? t(`confirm.phone.${now.tool}`) : "");
  put($("plan-off"), old?.on && isOther() ? t("plan.off") : "");
  $("plan-save").disabled = saving === openings;
  for (const node of $("plan").querySelectorAll(".error")) {
    const of = node.id.replace(/-error$/, "");
    put(node, bad?.field === of ? bad.words() : "");
    if (of === "plan-save") continue; // that is no field
    if (bad?.field === of) $(of).setAttribute("aria-invalid", "true");
    else $(of).removeAttribute("aria-invalid");
  }
  markEdge();
}

/** The user has changed this, and with it perhaps what was wrong in one of these fields. */
function change(what, ...fields) {
  Object.assign(now, what);
  if (what.tool) fields.push("plan-tools");
  if (bad && (fields.includes(bad.field) || bad.field === "plan-save")) bad = null;
  drawEditor(ctx);
}
for (const id of ["plan-name", "plan-folder", "plan-first", "plan-time"]) $(id).addEventListener("input", () => change({}, id));
$("plan-account").addEventListener("change", () => change({ account: $("plan-account").value, byHand: true }));
$("plan-phone").addEventListener("change", () => change({ phone: $("plan-phone").checked }));
$("plan-cancel").addEventListener("click", ({ detail }) => { if (detail < 2) leave(); }); // a double click says it once
// On the document, because nothing in the dialog has the focus after a click beside its fields.
document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || event.isComposing || event.keyCode === 229) return; // that one belongs to the input method
  if (!$("plan").open) return;
  event.preventDefault();
  event.stopPropagation(); // it closes one thing, and not what is behind the dialog too
  if (event.repeat) return;
  // A question over it is closed here too, which is no yes. When Chrome closes one by itself after another, without a click
  // between, it closes in the end what is under it as well, and the page cannot say no to that.
  const over = [...document.querySelectorAll("dialog[open]")].find((dialog) => dialog !== $("plan"));
  if (over) over.close();
  else leave();
}, true);
// For whatever else means the same. It is not enough: Chrome lets a page say no to this only once without a click between.
$("plan").addEventListener("cancel", (event) => {
  event.preventDefault();
  leave();
});

function when() {
  const at = minutesOf($("plan-time").value) ?? NO_TIME;
  if (now.kind === "weekly") return { kind: "weekly", days: now.days, at };
  return now.kind === "every" ? { kind: "every", hours: Number($("plan-hours").value), from: at } : { kind: "daily", at };
}

/** Where the words for a code of the app stand, and what they are. */
function fieldOf(code, { kind, days }) {
  if (code === "badWhen" && kind === "weekly" && !days) return { field: "plan-days", words: () => ctx.t("plan.noDay") };
  return { field: FIELDS[code] ?? "plan-save", words: () => ctx.scheduleReason(code) };
}

async function save() {
  if (saving === openings) return; // the app has not answered yet
  const [mine, says] = [openings, when()];
  const same = !isOther() && old ? old.account : account(); // as it was written down, also if that says nothing
  const schedule = { id: old?.id ?? 0, name: $("plan-name").value.trim(), tool: now.tool ?? "", folder: folder(), account: same, first: $("plan-first").value, phone: now.phone && can("phone"), when: says, on: Boolean(old?.on) && !isOther() };
  const given = follows() ? accountIn(schedule.tool, $("plan-folder").value.trim(), ctx.state.rules, ctx.chosenName) : schedule.account;
  saving = mine;
  leaves = false;
  drawEditor(ctx);
  const keep = async () => ctx.keepSchedule({ ...schedule, account: await given });
  const code = await keep().then(() => null, String);
  if (saving === mine) saving = 0;
  if (mine !== openings || !$("plan").open) {
    // Whoever has not waited for the answer hears all the same that nothing was saved.
    if (code !== null) ctx.scheduleFailed({ name: schedule.name || ctx.t(schedule.id ? "plan.edit" : "plan.add") }, code);
    return;
  }
  if (code === null) return $("plan").close();
  bad = fieldOf(code, says);
  drawEditor(ctx);
  const field = $(bad.field);
  (field.matches("div") ? field.querySelector("input:checked") ?? field.querySelector("input") : field)?.focus();
  field.scrollIntoView({ block: "nearest" });
  $(`${bad.field}-error`).scrollIntoView({ block: "nearest" });
}
$("plan-form").addEventListener("submit", (event) => {
  event.preventDefault();
  save();
});
