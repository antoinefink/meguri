// SPDX-License-Identifier: MIT
export interface BrowserSettings { autoplay: boolean; keys: boolean; tap: boolean; progress: boolean; zoom: number }
export const defaultBrowserSettings: BrowserSettings = { autoplay: true, keys: true, tap: true, progress: true, zoom: 100 };
export function readBrowserSettings(account: string): BrowserSettings {
  try {
    const value = JSON.parse(localStorage.getItem(`meguri.study.preferences.${account}`) ?? "{}") as Partial<BrowserSettings>;
    return { autoplay: typeof value.autoplay === "boolean" ? value.autoplay : true, keys: typeof value.keys === "boolean" ? value.keys : true,
      tap: typeof value.tap === "boolean" ? value.tap : true, progress: typeof value.progress === "boolean" ? value.progress : true,
      zoom: [80, 100, 125, 150, 200].includes(value.zoom ?? 0) ? value.zoom! : 100 };
  } catch { return { ...defaultBrowserSettings }; }
}
export function writeBrowserSettings(account: string, settings: BrowserSettings): boolean {
  try { localStorage.setItem(`meguri.study.preferences.${account}`, JSON.stringify(settings)); return true; } catch { return false; }
}
