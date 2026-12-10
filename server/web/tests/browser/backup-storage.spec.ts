// SPDX-License-Identifier: MIT
// Synthetic UI protocol responses through the existing compiled fixture.
import { test, expect } from "@playwright/test";
import type { Page } from "@playwright/test";
async function fixture(page: Page, origin: string, role = "admin") {
  const local = { previous_storage: "disk", current_storage: "disk", destination: null, remaining_local_points: 3, remote_points: 0 };
  const state = { saved: false, fail: false, reads: 0, posts: [] as Record<string, string>[] };
  await page.route("**/api/**", async route => {
    const request = route.request(), path = new URL(request.url()).pathname;
    const data = (value: unknown) => route.fulfill({ contentType: "application/json", body: JSON.stringify({ data: value }) });
    if (path === "/api/status") return data({ setup_required: false });
    if (path === "/api/me") return data({ id: "synthetic-admin", username: "synthetic.admin", role, server_url: origin });
    if (path === "/api/admin/backup-storage") {
      if (request.method() === "POST") {
        state.posts.push(request.postDataJSON());
        if (state.fail) return route.fulfill({ status: 503, contentType: "application/json", body: JSON.stringify({ error: { code: "backup_storage_unavailable" } }) });
        state.saved = true;
      } else state.reads++;
      return data(state.saved ? { ...local, current_storage: "s3", destination: { endpoint: "https://objects.example.test:9443/prefix", bucket: "synthetic-bucket", region: "auto" } } : local);
    }
    throw new Error(`Unexpected synthetic API route ${path}`);
  });
  return state;
}
async function fill(page: Page) {
  await page.getByLabel("HTTPS endpoint", { exact: true }).fill("https://objects.example.test:9443/prefix");
  await page.getByLabel("Bucket", { exact: true }).fill("synthetic-bucket");
  await page.getByLabel("Access key ID", { exact: true }).fill("synthetic-key");
  await page.getByLabel("Secret access key", { exact: true }).fill("synthetic-value");
}
test("permanent destination form becomes a credential-free read-only status", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!);
  await page.goto("/backup-storage");
  await expect(page.getByRole("navigation", { name: "Administration" }).getByRole("link", { name: "Backup storage" })).toBeVisible();
  await expect(page.getByText("Current storage: Local volume", { exact: true })).toBeVisible();
  await expect(page.getByLabel("Signing region", { exact: true })).toHaveValue("auto");
  await expect(page.getByRole("button", { name: "Refresh status" })).not.toBeFocused();
  await expect(page.getByLabel("Bucket", { exact: true })).toHaveAccessibleDescription("Use a private bucket without versioning, object locks or automatic expiry.");
  await fill(page);
  await expect(page.getByLabel("Secret access key", { exact: true })).toHaveAttribute("type", "password");
  await page.getByRole("button", { name: "Save permanent destination" }).click();
  await expect(page.getByText("Current storage: S3-compatible storage", { exact: true })).toBeVisible();
  await expect(page.getByText("Previous storage: Local volume", { exact: true })).toBeVisible();
  await expect(page.getByText("3 local recovery points remaining; 0 remote recovery points.")).toBeVisible();
  await expect(page.getByRole("textbox")).toHaveCount(0);
  await expect(page.getByText("This destination is permanent.", { exact: false })).toBeVisible();
  await expect(page.getByRole("button", { name: "Refresh status" })).toBeFocused();
  expect(state.posts).toHaveLength(1);
  expect(state.posts[0]).toEqual({ endpoint: "https://objects.example.test:9443/prefix", bucket: "synthetic-bucket", region: "auto", access_key_id: "synthetic-key", secret_access_key: "synthetic-value" });
  await page.reload();
  await expect(page.getByText("Current storage: S3-compatible storage", { exact: true })).toBeVisible();
  await expect(page.locator("body")).not.toContainText("synthetic-value");
  await expect(page.getByRole("button", { name: "Refresh status" })).not.toBeFocused();
});
test("failed probe leaves local status and clears credential inputs", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.fail = true;
  await page.goto("/backup-storage"); await fill(page);
  await page.getByRole("button", { name: "Save permanent destination" }).click();
  await expect(page.getByRole("alert")).toContainText("Storage could not be verified");
  await expect(page.getByText("Current storage: Local volume", { exact: true })).toBeVisible();
  await expect(page.getByLabel("Access key ID", { exact: true })).toHaveValue("");
  await expect(page.getByLabel("Secret access key", { exact: true })).toHaveValue("");
  expect(state.posts).toHaveLength(1);
});
test("member cannot open the administrator form or navigation", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!, "member");
  await page.goto("/backup-storage");
  await expect(page.getByRole("heading", { name: "Administrator access required" })).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Administration" })).toHaveCount(0);
  expect(state.reads).toBe(0); expect(state.posts).toHaveLength(0);
});
