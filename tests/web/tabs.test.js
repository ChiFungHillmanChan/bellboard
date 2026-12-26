import assert from "node:assert/strict";
import test from "node:test";
import { inOrder } from "../../web/tabs.js";

test("the terminals stand in the order of the board", () => {
  assert.deepEqual(inOrder([3, 1, 2], [1, 2, 3], []), [3, 1, 2]);
  assert.deepEqual(inOrder([1, 2, 3], [1, 2, 3], [3, 1, 2]), [1, 2, 3], "and follow it");
  assert.deepEqual(inOrder([1, 9], [1], []), [1], "the page does not have number 9 yet");
});

test("one that has left the board stays behind the one that it stood behind", () => {
  assert.deepEqual(inOrder([1, 3], [1, 2, 3], [1, 2, 3]), [1, 2, 3]);
  assert.deepEqual(inOrder([3, 1], [1, 2, 3], [1, 2, 3]), [3, 1, 2], "wherever that goes");
  assert.deepEqual(inOrder([2, 3], [1, 2, 3], [1, 2, 3]), [1, 2, 3], "the first one stays the first");
  assert.deepEqual(inOrder([1, 4], [1, 2, 3, 4], [1, 2, 3, 4]), [1, 2, 3, 4], "several of them stay as they stood");
  assert.deepEqual(inOrder([4], [2, 3, 4], [1, 2, 3, 4]), [2, 3, 4], "also when the one before them is closed");
  assert.deepEqual(inOrder([], [1, 2], [2, 1]), [2, 1]);
});

test("one that has just been opened stands at the end until the board has it", () => {
  assert.deepEqual(inOrder([2, 1], [1, 2, 3], [2, 1]), [2, 1, 3]);
  assert.deepEqual(inOrder([2, 3, 1], [1, 2, 3], [2, 1, 3]), [2, 3, 1]);
});
