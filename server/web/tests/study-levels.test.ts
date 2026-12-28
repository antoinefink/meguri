// SPDX-License-Identifier: MIT
import test from "node:test";
import assert from "node:assert/strict";
import { activityLevels } from "../src/study-levels.js";
test("activity shading follows the AH7 table", () => {
  const table: [number[], [number, number][]][] = [
    [[10, 20, 30, 40, 50, 60, 70, 80], [[10, 1], [20, 1], [30, 2], [40, 2], [50, 3], [60, 3], [70, 4], [80, 4]]],
    [[150, 150, 160, 170, 180, 1400], [[150, 1], [160, 2], [170, 3], [180, 4], [1400, 4]]],
    [[1, 1, 1, 100], [[1, 1], [100, 4]]],
    [[7], [[7, 4]]],
    [[5, 5, 5], [[5, 4]]],
    [[3, 9], [[3, 1], [9, 4]]],
  ];
  for (const [counts, expected] of table) for (const days of [counts, [0, ...counts].reverse()]) {
    const level = activityLevels(days);
    for (const [count, value] of expected) assert.equal(level(count), value, `${count} in ${days}`);
    assert.equal(level(0), 0);
  }
  assert.equal(activityLevels([])(0), 0);
});
