// SPDX-License-Identifier: MIT
/** Shading levels 0 to 4 for the days shown (specs/stats/activity-heatmap.md, AH7), as in the native app. */
export function activityLevels(counts: readonly number[]): (count: number) => number {
  const studied = counts.filter(count => count > 0).sort((a, b) => a - b), last = studied.length - 1;
  const busiest = studied[last] ?? 0;
  const thresholds = [1, 2, 3].map(quarter => studied[Math.floor(quarter * last / 4)] ?? 0);
  return count => {
    if (count <= 0) return 0;
    if (count >= busiest) return 4;
    const quarter = thresholds.findIndex(threshold => count <= threshold);
    return quarter < 0 ? 4 : quarter + 1;
  };
}
