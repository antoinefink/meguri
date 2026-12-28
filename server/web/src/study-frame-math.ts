// SPDX-License-Identifier: MIT
export interface MathManifest {
  path: string;
  sha256: string;
  bytes: number;
  components: Record<string, number>;
}
declare const __MEGURI_CARD_MATH__: MathManifest;

/** The generated identifier is the only fetch authority. Card messages can
 * select inventory keys, never URLs, paths to fetch, or executable shell code. */
export function createMathComponents(manifest: MathManifest, fetcher: typeof fetch = fetch) {
  if (!/^[a-f0-9]{64}$/.test(manifest.sha256) || manifest.path !== `/assets/card-math-${manifest.sha256}.json` ||
      !Number.isSafeInteger(manifest.bytes) || manifest.bytes <= 0 || manifest.bytes > 32 * 1024 * 1024 ||
      !Object.keys(manifest.components).length || Object.keys(manifest.components).length > 128 ||
      Object.entries(manifest.components).some(([name, bytes]) => !/^(?:[A-Za-z0-9_-]+\/)*[A-Za-z0-9_-]+\.js$/.test(name) ||
        !Number.isSafeInteger(bytes) || bytes <= 0 || bytes > manifest.bytes)) throw new Error("Invalid generated math inventory");
  let loaded: Promise<Record<string, string>> | undefined;
  function sources() {
    // Share one request. Wrong bytes stay refused. Only a download that never
    // completed is forgotten, so that a later card can ask again.
    let received = false;
    return loaded ??= (async () => {
      const response = await fetcher(manifest.path, { credentials: "omit", cache: "default", redirect: "error", mode: "same-origin", referrerPolicy: "no-referrer" });
      received = response.ok;
      if (!response.ok || response.headers.get("content-type") !== "application/json; charset=utf-8") throw new Error("Math asset unavailable");
      received = false; const bytes = await response.arrayBuffer(); received = true;
      if (bytes.byteLength !== manifest.bytes) throw new Error("Math asset size differs");
      const digest = [...new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))].map(byte => byte.toString(16).padStart(2, "0")).join("");
      if (digest !== manifest.sha256) throw new Error("Math asset digest differs");
      const data: unknown = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes));
      if (!data || typeof data !== "object" || Array.isArray(data) || Object.keys(data).length !== 2 ||
          !("notices" in data) || typeof data.notices !== "string" || !data.notices.trim() || !("components" in data) ||
          !data.components || typeof data.components !== "object" || Array.isArray(data.components)) throw new Error("Invalid math asset");
      const components = data.components as Record<string, unknown>;
      if (Object.keys(components).length !== Object.keys(manifest.components).length ||
          Object.entries(manifest.components).some(([name, size]) => !Object.hasOwn(components, name) ||
            typeof components[name] !== "string" || new TextEncoder().encode(components[name]).length !== size)) throw new Error("Math components differ");
      return components as Record<string, string>;
    })().catch(caught => { if (!received) loaded = undefined; throw caught; });
  }
  return {
    channel(port: Pick<MessagePort, "postMessage">, currentKey: () => string, current: () => boolean, demand: () => void | (() => void), failure: () => void) {
      const requested = new Set<string>();
      return (value: unknown): boolean => {
        if (!value || typeof value !== "object" || Array.isArray(value)) return false;
        const v = value as Record<string, unknown>;
        if (Object.keys(v).length !== 3 || !Object.hasOwn(v, "m") || !Object.hasOwn(v, "key") || !Object.hasOwn(v, "component") ||
            v.m !== "math_component" || typeof v.key !== "string" || !v.key || v.key.length > 128 || v.key !== currentKey() ||
            typeof v.component !== "string" || !Object.hasOwn(manifest.components, v.component) || requested.has(v.component) || !current()) return false;
        const key = v.key, component = v.component;
        // Each inventory key can consume this document's private channel once.
        // This bound is separate from the rolling budget for other traffic.
        requested.add(component);
        const delivered = demand();
        void sources().then(components => {
          if (current() && currentKey() === key) {
            if (typeof delivered === "function") delivered();
            port.postMessage({ m: "math_component", key, component, source: components[component]! });
          }
        }).catch(() => { if (current() && currentKey() === key) failure(); });
        return true;
      };
    },
  };
}
let studyComponents: ReturnType<typeof createMathComponents> | undefined;
export function studyMathComponents() {
  return studyComponents ??= createMathComponents(__MEGURI_CARD_MATH__);
}
