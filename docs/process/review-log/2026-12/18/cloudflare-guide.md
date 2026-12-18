# Cloudflare deployment guide

CF-guide starts at 0497e852930a8c6e1407b617c0d706229d775e20.
This change adds operator instructions. It leaves the README and release files unchanged.

The public link returned HTTP 307 to Cloudflare with the correct repository path.
GitHub returned HTTP 200 for that directory.
The [template documentation](https://developers.cloudflare.com/workers/platform/deploy-buttons/)
and [secret instructions](https://developers.cloudflare.com/workers/configuration/secrets/)
cover the two ways to enter the code.
The review did not start a deployment.

Antigravity checked the guide against the package and application text.
The app uses **Sync** for the settings page.
The guide now includes the switch confirmation and the exact password labels.
It warns operators to stop sync on other devices before replacement.
The command removes the final newline and the Base64 padding.

The preliminary privacy scan and all six static checks passed.
The final branch checks cover both documents.

CodeRabbit identified a missing step at 91c13f26d.
The guide now tells users to restore automatic sync after the transfers.
