# Settings and storage

The desk keeps no address, no token and no key: an environment is reached by
this Mac's Tailscale login.

## Settings

- **Quick order sizes**: one to four whole-dollar amounts, each at least $10,
  for the ticket's Quick buttons. The list is saved as you type once every
  amount is valid. **Reset** restores $5k, $10k and $25k.
- **Watched accounts**: the accounts the open environment's watcher watches,
  by venue and alias. Choose **Every account**, which includes one added
  later, or some of them, and **Save accounts**. The desk never sends the
  watcher an address.

## Storage

State is in `~/Library/Application Support/galata-desk/`:

| File | Holds |
|---|---|
| `settings.json` | The quick sizes, Squawk's volume, and its topic switches and where it left off in each environment. |
| `watchlist.json` | The last watchlist received from the environment, and the selected market. |
| `environment.json` | The environment opened last. |
| `ticket-accounts.json` | The account the order ticket last traded from, per venue. |
| `workspace.json` | The Markets workspace's layout and saved layouts. |
| `shared-watchlist.json` | When this machine's watchlist was copied to the shared one. |

No key, token or seed phrase is ever written there, or to the Keychain.

Files that 1.x kept and 2.0 no longer uses (the wallet's address, its link
to an account, the network settings) are removed at 2.0's first start, and
the desk says once what it removed.
