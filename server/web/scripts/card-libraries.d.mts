// SPDX-License-Identifier: MIT
export function readCardInputs(root?: string): Map<string, string>;
export function cardDocument(template: string, root?: string): string;
export function cardMathAsset(root?: string): {
  fileName: string; source: string; notices: string;
  manifest: { path: string; sha256: string; bytes: number; components: Record<string, number> };
};
