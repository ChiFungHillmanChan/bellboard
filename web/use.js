// How much of each plan is used, in one place: a dialog that the bar at the top opens. It only shows what the tools
// said (the accounts are chosen and added in Settings), and for each limit how much of its time has passed, so that
// one look tells whether the use is ahead of the time. Names of accounts and plans come from outside: they go in as text.
import { $, el, levelOf, put } from "./dom.js";
import { untilOf } from "./format.js";
import { paceOf } from "./pace.js";
import { sync } from "./sync.js";

let ctx = null; // as the page was last drawn

export function openUse() {
  if (!$("use").open) $("use").showModal();
  drawUse(ctx);
}

const createLimit = () => el("div", "use-limit", el("span", "use-name"), el("b", "use-percent"), el("i", "use-bar", el("b"), el("u")), el("p", "small"), el("p", "small use-pace"));

function updateLimit(node, l, a) {
  const { t, span } = ctx;
  const [name, percent, bar, again, runs] = node.children;
  const pace = paceOf(l, a.at);
  const length = l.minutes % 1440 ? t("use.hours", l.minutes / 60) : t("use.days", l.minutes / 1440);
  node.dataset.level = levelOf(l.percent);
  put(name, [l.models, length].filter(Boolean).join(" · "));
  const used = Math.round(l.percent);
  put(percent, t("use.used", used));
  bar.firstChild.style.width = `${Math.min(100, Math.max(0, l.percent))}%`;
  bar.lastChild.hidden = !pace;
  if (pace) bar.lastChild.style.left = `${(pace.gone * 100).toFixed(1)}%`;
  const [at, full] = [untilOf(l.resetsAt * 1000, t), pace?.fullAt ? untilOf(pace.fullAt, t) : ""];
  // Some tools say on their own screen what is left, and not what is used.
  put(again, [t("use.left", Math.max(0, 100 - used)), at && t("use.again", at, span(l.resetsAt * 1000 - Date.now())), pace && t("use.gone", Math.round(pace.gone * 100))].filter(Boolean).join(" "));
  put(runs, pace?.reached ? t("use.reached") : full ? t("use.over", full) : pace?.lasts ? t("use.lasts") : "");
  runs.hidden = !runs.textContent;
  runs.classList.toggle("ahead", Boolean(pace?.reached || full));
  // In words for who does not see the bar.
  bar.setAttribute("role", "img");
  bar.setAttribute("aria-label", t("use.used", used));
}

function createAccount() {
  const p = { name: el("b"), plan: el("span", "tag"), chosen: el("span", "use"), limits: el("div", "use-limits"), full: el("p", "small wrong"), at: el("p", "small"), old: el("p", "small") };
  return Object.assign(el("section", "use-account", el("div", "line", p.name, p.plan, p.chosen), p.limits, p.full, p.at, p.old), { parts: p });
}

function updateAccount(node, a) {
  const { state, t, span, toolName, accountName } = ctx;
  const p = node.parts;
  put(p.name, `${toolName(a.tool)} · ${accountName(a)}`);
  put(p.plan, a.plan);
  put(p.chosen, a.chosen && state.accounts.filter((one) => one.tool === a.tool && !one.watched).length > 1 ? t("accounts.used") : "");
  sync(p.limits, a.limits, (l) => `${l.models ?? ""}:${l.minutes}`, createLimit, (line, l) => updateLimit(line, l, a));
  put(p.full, a.full ? t("accounts.isFull", untilOf(a.until * 1000, t)) : "");
  const unknown = !state.settings.usage ? "accounts.off" : a.watched ? "accounts.watched" : "accounts.none";
  put(p.at, a.signedIn === false ? t("accounts.signedOut") : a.limits.length ? t("accounts.at", span(Date.now() - a.at)) : t(unknown));
  put(p.old, a.tooOld ? t("accounts.tooOld") : a.unanswered ? t("accounts.unanswered") : "");
  for (const part of [p.plan, p.chosen, p.full, p.old]) part.hidden = !part.textContent;
}

/** Draws the dialog while it is open. `next`: the state of the page, its words, and what its buttons do. */
export function drawUse(next) {
  ctx = next;
  if (!$("use").open || !ctx?.state) return;
  const { state, t, looking } = ctx;
  put($("use-about"), state.accounts.length ? t("use.about") : t("accounts.empty"));
  sync($("use-body"), state.accounts, (a) => a.id, createAccount, updateAccount);
  $("use-mark").hidden = !$("use-body").querySelector(".use-bar u:not([hidden])");
  const again = $("use-again");
  put(again, t(looking ? "accounts.looking" : "accounts.again"));
  again.setAttribute("aria-disabled", String(looking)); // not disabled: whoever has pressed it with a key would lose their place
  again.hidden = !state.settings.usage || !state.accounts.length; // then no tool is asked for anything
}

$("use-again").addEventListener("click", () => ctx?.lookAgain());
$("use-accounts").addEventListener("click", () => {
  $("use").close();
  ctx?.showSettings("accounts");
});
