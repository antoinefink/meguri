<!-- SPDX-License-Identifier: MIT -->
# Deploy Meguri Sync on Cloudflare

Use Workers Free to run a new Meguri Sync server for a small collection.
Cloudflare creates a Worker and a SQLite-backed Durable Object.
The object stores your collection, media and recovery points.
You do not need Containers, D1 or R2.

You need a Cloudflare account, a GitHub or GitLab account and a terminal with OpenSSL.
For deployment without a Git account, use the [Wrangler instructions](../deploy/cloudflare/DEPLOY.md#setup).

## 1. Create a setup code

**Keep the code private.** Anyone with the code can create the first administrator before you do.
Never put the code in a URL or a Git repository.

1. Run this command in your terminal.

   ```sh
   openssl rand -base64 32 | tr '+/' '-_' | tr -d '=\n'
   ```

2. Save the 43 characters in your password manager as `SETUP_SECRET`.

## 2. Deploy the Worker

1. Open [Deploy Meguri Sync to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/antoinefink/meguri/tree/master/deploy/cloudflare).
2. Sign in to Cloudflare.
3. Select the account that uses Workers Free.
4. Connect your GitHub or GitLab account. Cloudflare copies the [deployment files](../deploy/cloudflare/) into a new repository.
5. Choose a unique Worker name.
6. If Cloudflare requests `SETUP_SECRET`, paste the code into the secret field.
7. Select **Deploy**.
8. Wait for Cloudflare to confirm the deployment.
9. Save the permanent HTTPS address of the Worker.
   The default address has the form `https://<worker>.<subdomain>.workers.dev`.

If Cloudflare did not request the code, add it before you open Meguri Sync.

1. In **Workers & Pages**, select your Worker.
2. Open **Settings** → **Variables and Secrets** → **Add**.
3. Select **Secret** as the type.
4. Enter `SETUP_SECRET` as the name.
5. Paste the code into **Value**.
6. Select **Deploy**.

## 3. Create the administrator

**Use the permanent address.** Meguri binds the server to this address during setup.
Do not use a preview address.

1. Open the permanent HTTPS address in your browser.
2. On **Set up Meguri**, paste the code into **One-time setup code**.
3. Enter a username.
4. In **New password**, enter a separate password of at least 12 characters.
5. Enter it again in **Confirm new password**.
6. Select **Set up Meguri**. The setup code now expires.
7. Sign in with the new username and password.
8. In the same browser, open the server address with `/api/me` at the end.
9. Save the `id` value under `data` in your password manager. You need it for [account recovery](../server/cloudflare/OPERATOR.md).

## 4. Connect your devices

**Back up each collection and its media before you sync.** Meguri cannot merge two collections.
**Stop sync on your other devices until the transfer finishes.** You can lose changes from those devices.

An upload replaces the server copy. A download replaces the copy on the device.

1. Start on the device with the collection you want to keep.
2. In Meguri, open **Settings** → **Sync**.
3. Select **Meguri Sync**.
   If Meguri asks for confirmation, select **Switch to Meguri Sync**.
4. Enter the permanent HTTPS address in **Server Address**. Omit `/api/me`.
5. Enter your Meguri username and password.
6. Select **Sign In**.
7. If Meguri asks which collection to keep, select **Keep This Device’s Collection**.
   If Meguri offers only an upload, select **Upload This Device’s Collection**.
8. Wait for the collection and media to finish syncing.
9. On the next device, repeat steps 2 through 6.
10. If Meguri asks which collection to keep, select **Keep the Meguri Sync Collection**.
    If Meguri offers only a download, select **Download the Collection**.
11. Check that the second device shows your cards and media.
12. After all transfers finish, turn **Sync Automatically** back on wherever you turned it off.

## If setup fails

| What you see | What to check |
| --- | --- |
| The setup page does not load. | Check the Worker secret name and the 43-character code. |
| The server shows **Sign in** instead of **Set up Meguri**. | Check the address. If an administrator already exists, changing the secret cannot reopen setup. |
| Sync stops at a resource limit. | Stop repeated attempts. Check [storage and daily limits](../deploy/cloudflare/DEPLOY.md#limits-and-first-recovery-steps). |

**Keep a separate backup.** Deleting the Durable Object also deletes its recovery points.
