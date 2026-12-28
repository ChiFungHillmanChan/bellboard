import assert from "node:assert/strict";
import { test } from "node:test";
import { pickLang, t, TEXT } from "../../web/i18n.js";

const keys = (o, p = "") => Object.entries(o).flatMap(([k, v]) => (v && typeof v === "object" ? keys(v, `${p}${k}.`) : [`${p}${k}`]));
const rendered = (o) => Object.values(o).flatMap((v) => (typeof v === "function" ? [v(1, 2, 3)] : v && typeof v === "object" ? rendered(v) : [v]));

test("both languages have exactly the same keys", () => assert.deepEqual(keys(TEXT.zh).sort(), keys(TEXT.en).sort()));
test("zh wording rules", () => {
  const all = rendered(TEXT.zh).join("\n");
  for (const bad of ["專案", "代理", "會話", "子代理", "終端機"]) assert.equal(all.includes(bad), false, bad);
});
test("fixed strings", () => {
  assert.equal(t("zh", "state.stalled"), "已停滯，程式已不在執行");
  assert.equal(t("zh", "subagents", 3, 1), "3 個 subagent，1 個執行中");
  assert.equal(t("en", "subagents", 1, 0), "1 subagent, 0 running");
  assert.equal(t("zh", "staleFor", "7 秒"), "已有 7 秒沒有更新");
});
test("an unknown key comes back as itself", () => assert.equal(t("zh", "nope.nothing"), "nope.nothing"));
test("auto follows the computer, a choice wins", () => {
  assert.equal(pickLang("auto", "zh-HK"), "zh");
  assert.equal(pickLang("auto", "en-GB"), "en");
  assert.equal(pickLang("auto", undefined), "en");
  assert.equal(pickLang("en", "zh-HK"), "en");
});
