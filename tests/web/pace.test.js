import assert from "node:assert/strict";
import { test } from "node:test";
import { paceOf } from "../../web/pace.js";

const HOUR = 3_600_000;
/** A limit of five hours that starts again at 15:00, read at this hour of the same day. */
const at = (hour) => Date.UTC(2026, 0, 5, 0, 0) + hour * HOUR;
const limit = (percent, minutes = 300, ends = 15) => ({ percent, minutes, resetsAt: at(ends) / 1000 });

test("the time that has passed is counted from where the limit began", () => {
  assert.equal(paceOf(limit(10), at(10), at(10)).gone, 0);
  assert.equal(paceOf(limit(10), at(12.5), at(12.5)).gone, 0.5);
  assert.equal(paceOf(limit(10), at(14), at(14)).gone, 0.8);
});

test("use that is ahead of the time reaches the limit before it starts again, and the pace says when", () => {
  // Half of it after one hour of five: all of it after two.
  assert.deepEqual(paceOf(limit(50), at(11), at(11)), { gone: 0.2, fullAt: at(12), lasts: false, reached: false });
});

test("use that is behind the time lasts", () => {
  assert.deepEqual(paceOf(limit(40), at(14), at(14)), { gone: 0.8, fullAt: null, lasts: true, reached: false });
  // Exactly with the time: it is reached as it starts again, which is no sooner.
  assert.deepEqual(paceOf(limit(50), at(12.5), at(12.5)), { gone: 0.5, fullAt: null, lasts: true, reached: false });
});

test("a limit that is reached says so, and no pace", () => {
  assert.deepEqual(paceOf(limit(100), at(11), at(11)), { gone: 0.2, fullAt: null, lasts: false, reached: true });
  assert.equal(paceOf(limit(104), at(11), at(11)).reached, true);
});

test("too early, or with too little used, nobody can say how it runs", () => {
  const unsaid = { fullAt: null, lasts: false, reached: false };
  assert.deepEqual(paceOf(limit(30), at(10.2), at(10.2)), { gone: 0.04, ...unsaid }, "a few minutes say nothing about five hours");
  assert.deepEqual(paceOf(limit(2), at(14), at(14)), { gone: 0.8, ...unsaid }, "two percent can be one message");
  assert.deepEqual(paceOf(limit(0), at(14), at(14)), { gone: 0.8, ...unsaid });
});

test("the pace is that of the reading, and the time that has passed is that of now", () => {
  // Read at 12:00 with half used, looked at at 13:00: the mark has moved on, and the pace is still what was read.
  assert.deepEqual(paceOf(limit(50), at(12), at(13)), { gone: 0.6, fullAt: at(14), lasts: false, reached: false });
  assert.deepEqual(paceOf(limit(20), at(12), at(13)), { gone: 0.6, fullAt: null, lasts: true, reached: false });
});

test("a reading says how the limit runs only while more of the time that has passed lies before it than after it", () => {
  const unsaid = { fullAt: null, lasts: false, reached: false };
  // Read after one hour, looked at two hours later: what happened in two of the three hours, nobody knows.
  assert.deepEqual(paceOf(limit(30), at(11), at(13)), { gone: 0.6, ...unsaid });
  assert.deepEqual(paceOf(limit(10), at(11), at(13)), { gone: 0.6, ...unsaid }, "nor that it lasts");
  assert.deepEqual(paceOf(limit(30), at(11), at(12)), { gone: 0.4, ...unsaid }, "as much after it as before it is too much already");
  assert.equal(paceOf(limit(30), at(11), at(11.9)).fullAt, at(10) + (HOUR * 100) / 30, "a little less is enough");
  // A week that was read on its first day says nothing on its fourth. This stood in the real window.
  const week = { percent: 12, minutes: 10080, resetsAt: at(15 + 24 * 4) / 1000 };
  assert.deepEqual(paceOf(week, at(15 - 24 * 3 + 18), at(15 + 5)), { gone: (24 * 3 + 5) / (24 * 7), ...unsaid });
  // What is reached stays reached until the limit starts again, however old the reading is.
  assert.equal(paceOf(limit(100), at(11), at(14)).reached, true);
});

test("a time that has come already is no time at which the limit will be reached", () => {
  // Four fifths after two hours: all of it after two and a half. Looked at later, that time has passed, and the
  // reading does not say that the limit is reached.
  assert.equal(paceOf(limit(80), at(12), at(12.25)).fullAt, at(12.5));
  assert.deepEqual(paceOf(limit(80), at(12), at(12.5)), { gone: 0.5, fullAt: null, lasts: false, reached: false });
  assert.deepEqual(paceOf(limit(80), at(12), at(13)), { gone: 0.6, fullAt: null, lasts: false, reached: false });
});

test("where the limit's time is not known, nothing is said", () => {
  for (const [one, read, now, why] of [
    [{ percent: 50, minutes: 300, resetsAt: null }, at(11), at(11), "no time at which it starts again"],
    [{ percent: 50, minutes: 300 }, at(11), at(11), "the same"],
    [{ percent: 50, minutes: 0, resetsAt: at(15) / 1000 }, at(11), at(11), "no length"],
    [limit(50), at(11), at(15.5), "it has started again since: what was read is of the time before"],
    [limit(50), at(9), at(11), "read before it began: the time that came with it does not fit"],
    [{ percent: NaN, minutes: 300, resetsAt: at(15) / 1000 }, at(11), at(11), "no number"],
  ]) assert.equal(paceOf(one, read, now), null, why);
});

test("a week is counted like five hours", () => {
  const week = { percent: 91, minutes: 10080, resetsAt: at(15 + 24 * 4) / 1000 };
  const pace = paceOf(week, at(15 + 24 * 1), at(15 + 24 * 1));
  assert.equal(Math.round(pace.gone * 1000), 571, "four of seven days");
  assert.equal(pace.lasts, false);
  assert.ok(pace.fullAt > at(15 + 24) && pace.fullAt < at(15 + 24 * 2), "within the next day");
});
