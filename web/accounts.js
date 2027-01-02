// The accounts of the tools: the section "Accounts and use" of Settings, the dialogs for another account and for what can
// be changed of one, and the rules that tie an account to a folder. What an account is, and which folder is under a rule,
// is for the app to say (core/src/accounts.rs). Names, e-mails and folders come from outside: they go in as text.
import { inList, keepPlace } from "./auto.js";
import { $, button, createMeter, el, put, putCut, putMeter } from "./dom.js";
import { createRuleOf, drawCards, drawFolders, drawOptions } from "./form.js";
import { endOf, shortPath, untilOf } from "./format.js";
import { addSection, parts, row } from "./settings.js";
import { sync } from "./sync.js";

let ctx = null; // as the page was last drawn

const of = (tool) => ctx.state.accounts.filter((a) => a.tool === tool);
/** Those that this app opens. The others belong to another program, and are only shown. */
const toOpen = (tool) => of(tool).filter((a) => !a.watched);
const several = (tool) => toOpen(tool).length > 1;
const whole = (one) => `${ctx.toolName(one.tool)} · ${ctx.accountName(one)}`;
const toolOf = (id) => ctx.state.tools.find((tool) => tool.id === id);
/** The tools that can have another account here. */
const canHave = () => ctx.state.tools.filter((tool) => tool.accounts && tool.installed);
/** The folder of an account that was added here. */
const folderOf = (tool, name) => `~/${toolOf(tool)?.home}-${name}`;

addSection({
  id: "accounts",
  title: "sections.accounts",
  draw(root, next) {
    ctx = next;
    const { state, t, toolName, looking } = ctx;
    const [about, tools, actions, others, rules] = parts(root, () => {
      const [add, again] = [button("btn", () => openAnother()), button("btn", () => ctx.lookAgain())];
      [add.id, again.id] = ["account-add", "accounts-again"];
      return [el("div", "small", el("p", "wrong"), el("p"), el("p")), el("div"), el("div", "pair", add, again), createOthers(), createRules()];
    });
    const used = [...new Set(state.accounts.map((a) => a.tool))];
    const [unread, promise, pick] = about.children;
    put(unread, state.accountsUnread ? t("accounts.unread") : "");
    unread.hidden = !unread.textContent;
    put(promise, t("accounts.promise"));
    promise.hidden = !used.length;
    actions.hidden = !used.length && !canHave().length;
    put(pick, used.some(several) ? t("accounts.pick") : used.length ? "" : t("accounts.empty"));
    pick.hidden = !pick.textContent;
    sync(tools, used, (tool) => tool, () => el("section", "project", el("h3"), el("div", "rows")), (node, tool) => {
      put(node.firstChild, toolName(tool));
      node.lastChild.setAttribute("role", "group");
      node.lastChild.setAttribute("aria-label", toolName(tool));
      sync(node.lastChild, of(tool), (a) => a.id, createAccount, updateAccount);
    });
    const [add, again] = actions.children;
    put(add, t("accounts.add"));
    add.hidden = !canHave().length;
    put(again, t(looking ? "accounts.looking" : "accounts.again"));
    again.setAttribute("aria-disabled", String(looking)); // not disabled: whoever has pressed it with a key would lose their place
    again.hidden = !state.settings.usage || !used.length; // then no tool is asked for anything
    drawOthers(others);
    drawRules(rules, used);
  },
});

function createAccount({ tool, name }) {
  const pick = el("input");
  Object.assign(pick, { type: "radio", name: `account-${tool}` });
  pick.addEventListener("change", () => ctx.chooseAccount(tool, name));
  const small = () => el("p", "small");
  const does = (act) => button("btn", (event) => { if (event.detail < 2 && ctx.isMeant()) act(); });
  const now = () => of(tool).find((a) => a.name === name);
  const [enter, manage, move] = [does(() => ctx.signIn(tool, name)), does(() => openManage(now())), does(() => openAnother(now()))];
  const p = { pick, name: el("b"), plan: el("span", "tag"), use: el("span", "use"), email: small(), limits: el("div", "account-limits"), full: el("p", "small wrong"), same: el("p", "small wrong"), at: small(), enter, manage, move, old: small() };
  const node = el("div", "account", el("label", "line", pick, p.name, p.plan, p.use), p.email, p.limits, p.full, p.same, p.at, el("div", "pair wraps", p.enter, p.manage, p.move), p.old);
  node.parts = p;
  return node;
}

function updateAccount(node, a) {
  const { state, t, span, accountName } = ctx;
  const p = node.parts;
  const choice = several(a.tool) && !a.watched;
  p.pick.hidden = !choice;
  p.pick.checked = a.chosen;
  node.classList.toggle("chosen", choice && a.chosen);
  put(p.name, accountName(a));
  put(p.plan, a.plan);
  put(p.use, choice ? t(a.chosen ? "accounts.used" : "accounts.use") : "");
  put(p.email, a.email);
  const until = (seconds) => untilOf(seconds * 1000, t);
  sync(p.limits, a.limits, (l) => `${l.models ?? ""}:${l.minutes}`, () => el("div", "line", el("span", "small"), createMeter(), el("span", "resets")), (line, l) => {
    const [name, meter, resets] = line.children;
    const length = l.minutes % 1440 ? t("accounts.hours", l.minutes / 60) : t("dur.d", l.minutes / 1440);
    put(name, [l.models, length].filter(Boolean).join(" · "));
    putMeter(meter, l.percent, t("use.used", Math.round(l.percent)));
    const again = until(l.resetsAt);
    put(resets, again && t("accounts.resets", again));
  });
  put(p.full, a.full ? t("accounts.isFull", until(a.until)) : "");
  put(p.same, a.byKey ? t("accounts.byKey") : typeof a.same === "string" ? t("accounts.same", accountName({ tool: a.tool, name: a.same })) : "");
  const tool = toolOf(a.tool);
  const unknown = tool && !tool.full ? "accounts.notRead" : state.settings.usage ? "accounts.none" : "accounts.off";
  put(p.at, a.signedIn === false ? t("accounts.signedOut") : a.limits.length ? t("accounts.at", span(Date.now() - a.at)) : t(unknown));
  const again = a.signedIn !== false;
  p.enter.hidden = (again && p.same.textContent === "") || Boolean(a.byKey) || a.watched || !tool?.login;
  put(p.enter, t(again ? "accounts.signInAgain" : "agents.signIn"));
  p.enter.setAttribute("aria-label", t("agents.signInName", whole(a)));
  p.manage.hidden = !a.name || a.watched;
  put(p.manage, t("accounts.manage"));
  p.manage.setAttribute("aria-label", t("accounts.manageName", whole(a)));
  p.move.hidden = !a.watched || !tool?.installed;
  put(p.move, t("accounts.move"));
  p.move.setAttribute("aria-label", t("accounts.moveName", whole(a)));
  put(p.old, a.tooOld ? t("accounts.tooOld") : a.unanswered ? t("accounts.unanswered") : a.watched ? t("accounts.watched") : "");
  for (const part of [p.plan, p.email, p.full, p.same, p.old]) part.hidden = !part.textContent;
}

// ---- the dialog for another account

let another = null; // the tool that is chosen there
let from = null; // the account of cswap that it takes the place of, if the user came from that one
let adding = false; // the app has not answered yet

/** A name that an account can have, from what stands before the @ of its e-mail. */
const nameFrom = (email) => email.split("@")[0].toLowerCase().replace(/[^a-z0-9_-]+/g, "-").slice(0, 24).replace(/^-+|-+$/g, "");

function openAnother(account = null) {
  if ($("another").open || adding) return;
  from = account;
  another = account?.tool ?? canHave()[0]?.id;
  if (!another) return;
  $("another-name").value = account ? nameFrom(account.email ?? "") : "";
  $("another-same").checked = true;
  put($("another-error"), "");
  $("another").showModal();
  drawAnother();
  $("another-name").focus();
}

function drawAnother() {
  if (!$("another").open) return;
  const { t, toolName, accountName } = ctx;
  const tool = toolOf(another);
  put($("another-from"), from ? t("accounts.moveAbout", accountName(from), from.email) : "");
  $("another-from").hidden = !from;
  $("another-which").hidden = Boolean(from);
  drawCards($("another-tools"), "another-tool", canHave().map(({ id, name }) => [id, name]), another, (id) => { another = id; changedAnother(); });
  put($("another-folder"), t("accounts.anotherFolder", folderOf(another, $("another-name").value.trim() || "work")));
  $("another-share").hidden = !tool?.shares;
  put($("another-same-hint"), t(`accounts.shares.${["claude", "codex"].includes(another) ? another : "others"}`));
  put($("another-next"), t("accounts.anotherNext", toolName(another), tool?.loginInside));
  $("another-save").disabled = adding;
}
function changedAnother() {
  put($("another-error"), "");
  drawAnother();
}

/** Makes the account, and then its tool asks the user to sign in, in a terminal. */
async function addAnother() {
  if (adding) return;
  adding = true;
  drawAnother();
  const what = { tool: another, name: $("another-name").value.trim(), share: Boolean(toolOf(another)?.shares) && $("another-same").checked };
  const [name, code] = await ctx.invoke("add_account", what).then((name) => [name, null], (code) => [null, String(code)]);
  adding = false;
  if (!$("another").open) return code === null ? undefined : ctx.accountFailed(what, code);
  drawAnother();
  if (code === null) {
    $("another").close();
    return ctx.signIn(what.tool, name);
  }
  put($("another-error"), ctx.accountReason(code));
  $("another-name").focus();
}

$("another-name").addEventListener("input", changedAnother);
$("another-cancel").addEventListener("click", () => $("another").close());
$("another-form").addEventListener("submit", (event) => {
  event.preventDefault();
  addAnother();
});

// ---- the dialog for what can be changed of an account

let managed = null; // its id
let keeps = []; // what has stayed its own when it got the setup of the usual one, as the app has just said
const managedOne = () => ctx.state.accounts.find(({ id }) => id === managed);

function openManage(account) {
  if (!account || $("manage").open) return;
  [managed, keeps] = [account.id, []];
  $("manage-label").value = account.label ?? "";
  put($("manage-error"), "");
  $("manage").showModal();
  drawManage();
  $("manage-label").focus();
}

function drawManage() {
  if (!$("manage").open) return;
  const a = managedOne();
  if (!a) return $("manage").close(); // it was taken off the list somewhere else
  const { t } = ctx;
  const tool = toolOf(a.tool);
  put($("manage-h"), whole(a));
  $("manage-label").placeholder = a.name;
  put($("manage-folder"), t("accounts.manageFolder", folderOf(a.tool, a.name)));
  put($("manage-shares"), tool?.shares ? [t(a.shares ? "accounts.sharesNow" : "accounts.sharesNot"), keeps.length ? t("accounts.keeps", ...keeps) : ""].filter(Boolean).join(" ") : "");
  $("manage-shares").hidden = !tool?.shares;
  const had = document.activeElement === $("manage-share");
  $("manage-share").hidden = !tool?.shares || Boolean(a.shares);
  $("manage-sign-in").hidden = !tool?.login;
  if (had && $("manage-share").hidden) $("manage-save").focus(); // the button is gone that had the keys
}

/** What the app answers stands in the dialog as long as it is about the same account. */
async function manages(command, more = {}) {
  const a = managedOne();
  if (!a) return null;
  const answer = await ctx.invoke(command, { tool: a.tool, name: a.name, ...more }).then((value) => ({ value }), (code) => ({ code: String(code) }));
  const there = $("manage").open && managed === a.id;
  if (answer.code) {
    if (there) put($("manage-error"), ctx.accountReason(answer.code));
    else ctx.accountFailed(a, answer.code);
  }
  return there ? answer : null;
}

$("manage-share").addEventListener("click", async ({ detail }) => {
  const answer = detail < 2 && (await manages("share_account"));
  if (answer?.value) keeps = answer.value;
  drawManage();
});
$("manage-sign-in").addEventListener("click", () => {
  const a = managedOne();
  $("manage").close();
  if (a) ctx.signIn(a.tool, a.name);
});
$("manage-forget").addEventListener("click", () => {
  const a = managedOne();
  $("manage").close();
  if (a) ctx.forgetAccount(a, folderOf(a.tool, a.name));
});
$("manage-cancel").addEventListener("click", () => $("manage").close());
$("manage-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const label = $("manage-label").value.trim();
  if (label === (managedOne()?.label ?? "")) return $("manage").close();
  if ((await manages("rename_account", { label }))?.code === undefined) $("manage").close();
});

/** Both dialogs, each time the page is drawn. */
export function drawAccounts(next) {
  if (!$("another").open && !$("manage").open) return;
  ctx = next;
  drawAnother();
  drawManage();
}

// ---- the tools that keep their accounts by themselves

function createOthers() {
  return Object.assign(el("section", "project", el("h3"), el("div", "rows"), el("p", "small")), { id: "other-accounts" });
}

function drawOthers(node) {
  const { state, t } = ctx;
  const others = state.tools.filter((tool) => tool.installed && !tool.accounts && !tool.own && tool.id !== "shell");
  const [several, single] = [others.filter((tool) => tool.changes), others.filter((tool) => !tool.changes)];
  const [title, rows, one] = node.children;
  node.hidden = !others.length;
  put(title, t("accounts.others"));
  rows.hidden = !several.length;
  sync(rows, several, (tool) => tool.id, ({ id }) => row({ control: button("btn", (event) => { if (event.detail < 2 && ctx.isMeant()) ctx.signIn(id, null); }) }), (line, tool) => {
    line.update({ label: tool.name, facts: t("accounts.changes", tool.changes) });
    put(line.control, t("accounts.addTheirs"));
    line.control.setAttribute("aria-label", t("accounts.addTheirsName", tool.name));
  });
  put(one, single.length ? t("accounts.single", ...single.map((tool) => tool.name)) : "");
  one.hidden = !single.length;
}

// ---- which account new agents use in a folder, and below it

function createRules() {
  const add = Object.assign(button("btn", openRule), { id: "rule-add" });
  return Object.assign(el("section", "project", el("h3"), el("p", "small"), el("div", "rows"), el("div", "add", add)), { id: "account-rules" });
}

/** A rule is of use only where a tool has more than one account. One from before stays in sight: it can be taken away. */
function drawRules(node, used) {
  const { state: { rules, home }, t } = ctx;
  const [title, about, rows, more] = node.children;
  node.hidden = !rules.length && !used.some(several);
  put(title, t("accounts.rules"));
  put(about, t("accounts.rulesAbout"));
  put(more.firstChild, t("accounts.addRule"));
  more.hidden = !used.some(several);
  rows.hidden = !rules.length;
  const keyOf = ({ tool, folder }) => `${tool}:${folder}`;
  // Another account can have taken the place of the first one since the line was made.
  const now = (rule) => ctx.state.rules.find((one) => keyOf(one) === keyOf(rule)) ?? rule;
  keepPlace(rows, () => (more.hidden ? Object.assign(title, { tabIndex: -1 }) : more.firstChild), () => sync(rows, rules, keyOf, (rule) => row({ control: inList("btn", (event) => { if (event.detail < 2 && ctx.isMeant()) ctx.removeRule(now(rule)); }) }), (line, rule) => {
    const folder = shortPath(rule.folder, home);
    line.update({ label: folder, facts: t("accounts.rule", whole(rule)) });
    put(line.control, t("remove"));
    line.control.setAttribute("aria-label", t("accounts.removeRule", folder, whole(rule)));
  }));
}

let saving = false; // the app has not answered yet

/** The accounts that a rule can name. */
const choices = () => ctx.state.accounts.filter(({ tool, watched }) => several(tool) && !watched).map((a) => [a.id, whole(a)]);

function openRule() {
  if ($("rule").open || saving) return;
  $("rule-folder").value = "";
  put($("rule-error"), "");
  // One for the account that is used anyway changes little.
  const other = ctx.state.accounts.find(({ tool, chosen, watched }) => several(tool) && !chosen && !watched);
  drawOptions($("rule-account"), choices(), other?.id);
  $("rule").showModal();
  drawRule(ctx);
  $("rule-folder").focus();
}

/** Each time the page is drawn. */
export function drawRule(next) {
  if (!$("rule").open) return;
  ctx = next;
  drawOptions($("rule-account"), choices(), $("rule-account").value);
  drawFolders($("rule-folders"), ctx.foldersBefore(), ctx.state.home, (folder) => {
    $("rule-folder").value = shortPath(folder, ctx.state.home);
    changed();
  });
  // A folder has one rule for each tool: a second one takes the place of the first.
  const [account, folder] = typed();
  const rule = account && folder ? ruleOf(account.tool, folder, ctx.state.rules) : null;
  // The line has room for two rows at all times. In the smallest window they hold a name and so much of a folder.
  const says = (most) => (rule ? ctx.t("accounts.ruleNow", ctx.accountName(rule), endOf(shortPath(rule.folder, ctx.state.home), most)) : "");
  putCut($("rule-now"), says(72), says(Infinity));
  $("rule-save").disabled = saving;
}
const ruleOf = createRuleOf(() => drawRule(ctx));
/** The account and the folder that the dialog has now. */
const typed = () => [ctx.state.accounts.find(({ id }) => id === $("rule-account").value), $("rule-folder").value.trim()];
function changed() {
  put($("rule-error"), "");
  drawRule(ctx);
}

async function save() {
  const [account, folder] = typed();
  if (!account || saving) return;
  saving = true;
  drawRule(ctx);
  const code = await ctx.keepRule({ tool: account.tool, folder, name: account.name }).then(() => null, String);
  saving = false;
  if (!$("rule").open) return code === null ? undefined : ctx.ruleFailed(folder, code);
  if (code === null) return $("rule").close();
  drawRule(ctx);
  put($("rule-error"), ctx.ruleReason(code));
  $("rule-folder").focus();
}

$("rule-folder").addEventListener("input", changed);
$("rule-account").addEventListener("change", () => drawRule(ctx));
$("rule-cancel").addEventListener("click", () => $("rule").close());
$("rule-form").addEventListener("submit", (event) => {
  event.preventDefault();
  save();
});
