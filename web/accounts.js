// The accounts of the tools: the section "Accounts and use" of Settings, with the rules that tie an account to a folder,
// and the dialog for a new one of those. What an account is, and which folder is under a rule, is for the app to say
// (core/src/accounts.rs). Names, e-mails and folders come from outside: they go in as text.
import { inList, keepPlace } from "./auto.js";
import { $, button, createMeter, el, put, putCut, putMeter } from "./dom.js";
import { createRuleOf, drawFolders, drawOptions } from "./form.js";
import { endOf, shortPath, untilOf } from "./format.js";
import { addSection, parts, row } from "./settings.js";
import { sync } from "./sync.js";

let ctx = null; // as the page was last drawn

const of = (tool) => ctx.state.accounts.filter((a) => a.tool === tool);
/** Those that this app opens. The others belong to another program, and are only shown. */
const toOpen = (tool) => of(tool).filter((a) => !a.watched);
const several = (tool) => toOpen(tool).length > 1;
const whole = ({ tool, name }) => `${ctx.toolName(tool)} · ${ctx.accountName({ name })}`;

addSection({
  id: "accounts",
  title: "sections.accounts",
  draw(root, next) {
    ctx = next;
    const { state, t, toolName, looking } = ctx;
    const [about, tools, actions, rules] = parts(root, () => {
      const [add, again] = [button("btn", () => ctx.addAccount()), button("btn", () => ctx.lookAgain())];
      [add.id, again.id] = ["account-add", "accounts-again"];
      return [el("div", "small", el("p", "wrong"), el("p"), el("p")), el("div"), el("div", "pair", add, again), createRules()];
    });
    const used = [...new Set(state.accounts.map((a) => a.tool))];
    const [unread, promise, pick] = about.children;
    put(unread, state.accountsUnread ? t("accounts.unread") : "");
    unread.hidden = !unread.textContent;
    put(promise, t("accounts.promise"));
    promise.hidden = actions.hidden = !used.length;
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
    put(again, t(looking ? "accounts.looking" : "accounts.again"));
    again.setAttribute("aria-disabled", String(looking)); // not disabled: whoever has pressed it with a key would lose their place
    again.hidden = !state.settings.usage; // then no tool is asked for anything
    drawRules(rules, used);
  },
});

function createAccount({ tool, name }) {
  const pick = el("input");
  Object.assign(pick, { type: "radio", name: `account-${tool}` });
  pick.addEventListener("change", () => ctx.chooseAccount(tool, name));
  const small = () => el("p", "small");
  const enter = button("btn", (event) => { if (event.detail < 2 && ctx.isMeant()) ctx.signIn(tool, name); });
  const p = { pick, name: el("b"), plan: el("span", "tag"), use: el("span", "use"), email: small(), limits: el("div", "account-limits"), full: el("p", "small wrong"), at: small(), enter, old: small() };
  const node = el("div", "account", el("label", "line", pick, p.name, p.plan, p.use), p.email, p.limits, p.full, p.at, p.enter, p.old);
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
  const unknown = state.settings.usage ? "accounts.none" : "accounts.off";
  put(p.at, a.signedIn === false ? t("accounts.signedOut") : a.limits.length ? t("accounts.at", span(Date.now() - a.at)) : t(unknown));
  p.enter.hidden = a.signedIn !== false || a.watched || !state.tools.find(({ id }) => id === a.tool)?.login;
  put(p.enter, t("agents.signIn"));
  p.enter.setAttribute("aria-label", t("agents.signInName", whole(a)));
  put(p.old, a.tooOld ? t("accounts.tooOld") : a.unanswered ? t("accounts.unanswered") : a.watched ? t("accounts.watched") : "");
  for (const part of [p.plan, p.email, p.full, p.old]) part.hidden = !part.textContent;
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
