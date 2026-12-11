# Galata Desk plan

One macOS app, `galata-desk`, that absorbs `galata-controlroom`, signs in with
Tailscale, and reaches everything through galata-markets. Written 2026-12-11
from an explore session with the owner.

- Section designs (canvas, private to the owner): https://claude.ai/artifact/DPU45U2o6Btw43e2ahCrvE
- Progress tracking: Linear project `galata-trading-works` (GAL), one issue per OpenSpec change
- OpenSpec root: the `openspec/` directory of the workspace that holds the galata checkouts (not in this repo)
- This file is in a public repository. Keep host names, account names, addresses, ports and figures out of it.

## 0. How an agent works this plan in a loop

- Each iteration:
  - Read this file top to bottom.
  - Pick the first unchecked task whose "needs" are all checked.
  - Do that one task only. Do not start a second.
  - Tick its box, add one line under it: date, what was done, where (PR, change name, file).
  - If the task cannot be finished, leave the box unticked and add a `BLOCKED:` line saying why and what is needed.
- Stop the loop and wait for the owner when:
  - every remaining task is blocked or waits on an **OWNER** task (a decision, an approval, or a production action). Skip an **OWNER** task and carry on with the next task that can run; never do an **OWNER** task yourself;
  - a task would touch a live algo, a real order, or the production host.
- Never decide an item in section 3 (Open decisions) yourself. Propose, then stop.
- OpenSpec is the workflow:
  - `openspec-propose` writes a change; `openspec-apply-change` implements it; `openspec-archive-change` closes it.
  - Never create a directory under `openspec/changes/` by hand.
  - A task that says "propose" ends when the change validates; it writes no code.
- Report honestly: a failing test is reported with its output, a skipped step is named.

### Guardrails that apply to every task

- **Production and development are separate hosts.** Never restart, rebuild or redeploy anything on the production host without the owner.
- **Live runners exist.** Real-money algos run on `galata-algos`. Do not enable, disable, pause or restart one. A restart with orders resting can double orders.
- **Never `pkill` by name.** Stop only processes you started, by PID.
- **Builds can stall galata-exec.** No full `cargo build` or image build on a host running exec. Targeted tests, at most 4 CPUs, check swap first.
- **Git.** GitHub account `sercanatalik` only. Stage only your own files (other sessions edit the same checkouts); never `git add -A`. Branch first; commit and push only when the task says so. Never merge a PR.
- **Public repos** (`galata-desk`, `galata-controlroom`, `galata-datawatch`, `galata-mcp`): no position sizes, limits, VaR or gross figures, no real account, strategy or host names. Use the placeholder scheme (`example-main`, `example-algo-1`).
- **Naming.** Do not name the previous reference implementation or any outside trading framework in code, tests or docs.
- **galata-datawatch.** Run every `check-*.sh` guard except `check-all` before a commit; prove guards on a clean clone and in the Linux image.
- **galata-watcher.** Never run `cargo fmt` there.
- **Deploys.** galata-markets and galata-exec ship in one image and deploy together.

## 1. Decisions already made (do not reopen)

- **App**
  - One app named `galata-desk`, in this repository. Controlroom's Algos and Squawk fold in. `galata-controlroom` retires.
  - Both apps use `gpui-kit =0.10.0`, the same fonts and theme; the merge keeps them.
- **Connection**
  - Sign-in is Tailscale identity. The desk holds no token and no key.
  - Any device signed in to the tailnet as the owner gets the desk's full rights, real orders included.
  - The desk discovers galata-markets services on the tailnet and lists them as environments.
  - The user switches environment in the app (production and development run on different hosts).
  - A switch closes every stream and rebuilds every section.
- **Venues**
  - No direct venue connection. Every read and every order goes through galata-markets.
  - The desk's Hyperliquid feeds, websocket, signing key and wallet bridge are deleted.
- **Orders**
  - Hand orders use galata-markets' existing `/v1/exec/{venue}/{alias}/orders` routes, through galata-exec.
  - galata-exec learns trigger orders. The desk keeps take-profit and stop-loss.
  - Protective orders placed by hand keep resting through a galata-exec restart, a guard firing and a halt.
  - The user picks the sub-account per venue in the ticket.
- **Sections**
  - Markets: heatmap tiles grouped by asset class (crypto, commodities, equities). Each tile shows mark, 24-hour move, PnL, volatility and a high/low bar. Live orders and trade history sit below as a tabbed grid.
  - Portfolio: positions grouped by sub-account with USD-equivalent totals. Options count at delta (size x delta x underlying mark). A separate "Algo performance" section lists real algos by name.
  - Paper trading is visible only in the Algos section, for paper algos.
  - Algos: total performance for real algos with a per-algo breakdown; paper algos in a separate section; list plus detail below.

## 2. Proposed defaults (use these unless the owner says otherwise)

- "Protective" is judged by what the venue states about the order (a trigger, reduce-only, placed by a person's client), not by a label in the client id.
- A halt still refuses new and amended protective orders; cancels stay allowed.
- Trigger orders are for person clients on shared accounts only, not for algos.
- The Tailscale login maps to one named client, `desk`, so grants, limits and order attribution keep their key.
- Funding is a tab inside History. Squawk is a strip in every screen's footer with its settings on the Watcher screen. There is no Settings screen.
- An option's gross is the absolute delta-dollar amount, not netted per underlying.
- The live orders grid shows every sub-account, not only the ticket's.
- "Vol" on a tile is volatility, not traded volume.

## 3. Open decisions (OWNER; an agent proposes and stops)

- [ ] **Derive hand trading.** The ticket design shows a Derive sub-account that takes hand orders. galata-exec treats every Derive account as algo-only today. In scope or not?
- [ ] **Orders placed outside Galata** on a shared account. The desk can show them. May it cancel or amend them, and how?
- [ ] **Hand paper trading.** Under the paper rule the desk's ticket places real orders only. Retire or narrow the `paper-desk` spec?
- [ ] **Development environment.** It holds paper accounts only, so Portfolio, Risk, History and the ticket would be empty there. Accept with a plain message, or give development a real-shaped account?
- [ ] **Public product.** The site, installer, README and book describe a standalone Hyperliquid app. After the merge the desk needs a Galata stack. Rewrite them for that, in this repository.
- [ ] **Same-host callers.** If spike S2 shows a container on the host arrives with the owner's login, how is that closed?
- [ ] **Risk, History and Watcher designs** have a first draft on the canvas and have not been reviewed.

## 4. Spikes (read-only investigation; each ends with a written finding in this file)

- [x] **S1. Tailscale Serve in front of the galata-markets container on the production host.**
  - Question: can Serve proxy to the container while `host-service-addressing` forbids a loopback port?
  - Look at: how galata-mcp does it (a loopback service behind a Tailscale Serve port); the production host's container networking.
  - Finding needed: a working arrangement, or the spec change it requires.
  - Do on the development host first. Touching the production host is **OWNER**.
  - 2026-12-11, finding (development host, read-only; nothing was changed):
    - **The arrangement already runs here.** Another Galata service's container publishes two ports on the host's loopback, and Tailscale Serve fronts each with a tailnet-only HTTPS port. So "container publishes on loopback, Serve proxies to it" works with this host's container runtime and Tailscale build.
    - **galata-markets today** publishes its port on the host's tailnet address only, as the spec requires. The Serve path would be a second, separate listener; the token port stays as it is.
    - **Serve proxies only to the local machine**: a loopback port or a Unix domain socket. It cannot proxy to the tailnet address or to the container's own address. So the admitted listener must be reachable from the host itself.
    - **Spec change required.** `host-service-addressing`, "A reached service answers nowhere else", forbids a loopback port outright. Change A must add an exception for a listener that exists only to be fronted by Serve.
    - **Risk the change must close.** Identity arrives as request headers that Serve adds. A listener on loopback cannot tell Serve from any other process on the host, so a local process could send the headers itself and be admitted as the owner. galata-mcp accepts this ("the Mac account is the trust boundary"); for a listener that grants real orders it should be decided, not inherited.
    - **Option worth designing in A1:** publish the admitted listener as a Unix domain socket (the container runtime has `--publish-socket`, and Serve accepts `unix:` targets), with file permissions limiting who can connect. Not tested.
    - **Also seen:** Serve has `--accept-app-caps`, which forwards Tailscale app capabilities to the server. That is the route to per-device grants if they are ever wanted.
- [ ] **S1b. OWNER: confirm the same arrangement on the production host** (its container runtime and Tailscale build differ from development's and were not looked at).
- [x] **S2. What login does a container's request arrive with?**
  - Question: does a request from an algo runner container to the host's tailnet name reach Serve as the owner's login?
  - Why it matters: if yes, an algo runner would gain the desk's real-order rights.
  - Finding needed: yes or no, on the development host. Record the header names seen, not their values.
  - 2026-12-11, finding (development host; one temporary Serve port and a throwaway listener, both removed afterwards):
    - **No. A container on the host did not reach Serve at all.** From a throwaway container on the default container network, a connection to the host's tailnet name timed out on every Serve port: the temporary one and the two that already exist. The listener behind Serve recorded no request from the container, in two tries.
    - **The same container did reach the host's raw tailnet ports** (the bus, galata-markets, the voice service). So the container can reach the host's tailnet address; it is Serve's ports alone it cannot open.
    - **From the Mac itself, through Serve, the request arrived with the owner's login.** Header names seen: `Tailscale-User-Login`, `Tailscale-User-Name`, `Tailscale-User-Profile-Pic`, `Tailscale-Headers-Info`, `X-Forwarded-For`, `X-Forwarded-Host`, `X-Forwarded-Proto`. The listener saw every request come from loopback.
    - **A request straight to the loopback listener carried no Tailscale header**, and the container could not open the loopback listener by the gateway address or by the tailnet name.
    - **What this does and does not settle:**
      - An algo runner in a container does not gain the desk's rights through Serve on this host, as things stand.
      - That is how this Tailscale build (standalone, 1.104) and this container network behave, not something either promises. Change A must hold it with a test that runs on each deploy, and must not rely on it alone.
      - A process on the Mac itself, outside a container, reaches Serve as the owner, and reaches the loopback listener directly, where it could write the login header itself (spike S1). Change A still has to close that, or state that the Mac account is the boundary.
      - Not checked: the production host (covered by S1b), a container on another network, a container that runs Tailscale itself.
- [x] **S3. Reading Tailscale state from a macOS app.**
  - Question: how does the desk learn "signed in or not, as whom, which peers are online"? Local API, the CLI inside the app bundle, or another way; App Store build versus standalone build.
  - Finding needed: one method that works on both hosts, and its failure modes (stopped, signed out).
  - 2026-12-11, finding (development host, read-only):
    - **Method: run the CLI inside the Tailscale app bundle** (`/Applications/Tailscale.app/Contents/MacOS/Tailscale status --json`), falling back to a `tailscale` on the path. It answered in about 20 ms here. The desk is not sandboxed, so it may run it.
    - **One call gives everything the Connect screen needs:**
      - `BackendState`: `Running`, or a state that means stopped or needs login;
      - `Self.UserID` looked up in `User` gives the login name;
      - each `Peer` has its DNS name, `Online`, owner `UserID` and OS;
      - `MagicDNSSuffix` gives the tailnet's name suffix, so no name is configured in the desk;
      - `Health` lists Tailscale's own warnings.
    - **Discovery:** for each online peer, and this host itself, ask `/health` at the agreed port and keep the ones that answer as galata-markets. Peers owned by another user can be skipped before asking.
    - **Failure modes to word separately:** no Tailscale app found; the command fails or times out; `BackendState` not `Running` (stopped); needs login (signed out); running with no peer answering.
    - **Why not the local API directly:** the installed build here is the standalone one. Its local API needs a port and a proof file under `/Library/Tailscale`; the file is readable by root and the admin group only, and the App Store build keeps its equivalents elsewhere. The CLI hides that difference.
    - **Not checked:** the production host's Tailscale build. If it is the App Store build, the same bundle path and command should apply; confirm with S1b.
    - **Poll, do not stream:** call it when the Connect screen opens and every few seconds while it is shown; once an environment is chosen, galata-markets' own answers say whether the connection lives.
- [x] **S4. Latency through galata-markets.**
  - Question: how old are prices and order acknowledgements at the desk compared with the venue's own stream?
  - Finding needed: measured ages on development, and whether the ticket's 5% market-order bound still makes sense.
  - 2026-12-11, finding (read-only, through galata-mcp's price read; two samples of three perpetuals, so indicative, not a distribution):
    - **Mid and mark:** stamped 75 ms and 110 ms before a clock read taken alongside the answer. Under a second in both samples.
    - **Top of book:** stamped about 0.4 s earlier than the mid in the same answer, so roughly half a second old.
    - **Against the venue:** the venue's public mid, read about a quarter of a second later, differed by about one basis point on one of the three and matched to the tick on another.
    - **What the stamp means was not checked.** If it is the time capture received the message, the venue-to-capture leg is not in these figures.
    - **The 5% market-order bound still makes sense:** a price under a second old is far inside it. The exec route also checks its own price band against the newest mid.
    - **Order acknowledgements were not measured:** that needs an order placed. Measure it in B6, on testnet, from request to the status the strategy window states.
    - **Design consequence:** the ticket and tiles should show a price's age only when it passes a threshold (a few seconds), not always.

## 5. Change A: admit the desk by tailnet login (galata-datawatch)

Needs: S1, S2. Change name: `admit-desk-by-tailnet-login`.

- [x] **A1. Propose the change.**
  - 2026-12-11: proposed as `admit-desk-by-tailnet-login` (proposal, design, tasks, four spec deltas); it validates. New capability `tailnet-admission`; `host-service-addressing`, `market-data-access` and `shared-account-orders` modified. It needs `add-exec-shared-accounts` archived first. Decisions added for review: the host's own account is the boundary and a deploy check holds that a container cannot reach the listener; `desk` may halt and not resume; galata-markets forwards the desk's watcher and voice requests; the token port's health answer is unchanged.
  - Capabilities touched: `market-data-access`, `host-service-addressing`, `account-data-access`, `service-health`; a new capability for tailnet admission.
  - Requirements to write:
    - A Tailscale-admitted address beside the token port; token clients (algos, watcher, risk, mcp) are unchanged.
    - A login allow-list in configuration; an admitted login is the client `desk`.
    - Tagged nodes, other users' logins and shared-in devices are refused.
    - `desk` is added to the account, risk, paper-read, watchlist, strategy, halt and real-order grant lists, with an order number in `galata_wire::client_id::ORDER_CLIENTS` that is never reused.
    - `/health` (unauthenticated) states the environment's name and whether it trades real accounts, and nothing else new.
    - A route that tells an admitted client where this environment's watcher and voice service answer, or that proxies them.
    - The S2 outcome: how a same-host caller is treated.
  - Read first: `crates/galata-markets/src/access.rs`, `exec_client.rs`, galata-mcp's `src/admit.rs` and `tests/admission.rs`.
- [x] **A2. OWNER: review the proposal.** Approved 2026-12-11.
- [x] **A3. Apply: admission and the `desk` client** (needs A2).
  - 2026-12-11: done on branch `admit-desk-by-tailnet-login` of galata-datawatch, with the read of accounts, halt state and limits. Deployed to the development host and tested live through Tailscale Serve; the deploy check passes there. Not pushed.
  - Tests: admitted login, refused login, no identity header, tagged node, header spoofed on the token port.
  - A test holds the grant list and the wire's order-client list the same.
- [ ] **A4. Apply: `/health` environment statement and the watcher/voice lookup.**
  - 2026-12-11: the environment statement is done and live on development. The watcher and voice forwarding is not started: it waits on the owner's choice between forwarding and a Serve entry per service.
  - Seen on development: it states that it trades real accounts, because its configuration still declares execution accounts though no execution service runs there. The owner decides whether that declaration stays.
- [ ] **A5. Configuration and docs:** `config/datawatch.toml` comments, deploy notes, the launcher guard that checks the tailnet is up.
- [ ] **A6. OWNER: deploy to development, then production, markets and exec together.**

## 6. Change B: trigger orders and protective orders (galata-datawatch)

Independent of A. Change name: `add-exec-protective-orders`.

- 2026-12-11: `add-exec-shared-accounts` is archived at the owner's word, so `shared-account-orders` is in the main specs and changes A and B modify what is there. One of its rewrites (the reconciliation rule) was older than the main spec and was refreshed from it before archiving, keeping only its scoping to algo accounts.
- [x] **B1. Propose the change.**
  - 2026-12-11: proposed as `add-exec-protective-orders` (proposal, design, tasks, three spec deltas); it validates. New capability `protective-orders`; `shared-account-orders` and `execution-gateway` modified. It needs `add-exec-shared-accounts` archived first (its tasks are all done). Decision added for review: an order whose kind the venue's listing does not state is cancelled, not left.
  - Capabilities touched: `execution-gateway`, the shared-account orders capability from `add-exec-shared-accounts`, `algo-pretrade-checks` if it shares the handler.
  - Requirements to write:
    - `POST .../orders` admits trigger kinds (take-profit, stop-loss) from a granted person client on a shared account; an algo client is still refused.
    - Two shapes: sent with an entry order, and set on a whole position. Changing a price amends in place.
    - Checks for a trigger: correct side of the mark, reduce-only against the account's position, the venue's price rules. The price band does not apply to a trigger price.
    - galata-exec signs them as ordinary order actions; the list of actions it may sign does not grow.
    - Protective orders are exempt from the start cancel, the guard and a halt's cancel, on shared accounts only. An algo account is unchanged.
    - "Protective" is read from the venue's open-order statement.
    - The exec status report counts the protective orders left resting per account.
    - A client's "cancel every order of its own" leaves protective orders unless asked for them.
  - Read first: `crates/galata-exec/src/{exec.rs,guard.rs,bus.rs,sign.rs}`, `crates/galata-markets/src/exec_client.rs`, this repo's `crates/galata-desk-core/src/trade/gate.rs` for the shapes the desk sends today.
- [ ] **B2. OWNER: review the proposal.**
- [ ] **B3. Apply: wire and markets-side admission and checks** (needs B2).
- [ ] **B4. Apply: galata-exec builds and signs trigger orders.**
- [ ] **B5. Apply: start cancel, guard and halt skip protective orders; status counts them.**
  - Tests: a restart with one limit and one stop resting cancels the limit only; the same for the guard and for a halt; an algo account still loses everything.
- [ ] **B6. Testnet proof:** place, amend, trigger and cancel a stop on a testnet shared account; restart exec in between.
  - Also measure, for S4: the time from an order request to the status the strategy window states.
- [ ] **B7. OWNER: deploy, markets and exec together; halt test on production.**

## 7. Change C: the merged desk (this repository)

Needs: A deployed to development for C3 onward; B deployed to development for C7. Change name: `merge-controlroom-into-desk`.

- [ ] **C0. OWNER: land or park the open Squawk changes** (`add-voice-notes`, `add-squawk-private-desk`, `add-squawk-public-feed`).
- [x] **C1. Propose the change.**
  - 2026-12-11: proposed as `merge-controlroom-into-desk` (proposal, design, tasks, seven spec deltas); it validates. New capabilities `desk-connection` and `desk-data-source`; `order-actions` rewritten for orders through galata-markets; `wallet-account-connection` and `paper-desk` removed whole; key, network and token requirements removed from `app-settings` and `controlroom-app`. `controlroom-algos` and `controlroom-algo-settings` keep their names until the Algos redesign. Each section's own spec is left for its D change. Its first task group is an audit of every figure against a galata-markets route, before code moves.
  - Specs to rename or fold: `controlroom-app`, `controlroom-algos`, `controlroom-algo-settings`.
  - Specs to rewrite: `order-actions` (no signing key; orders through exec), `wallet-account-connection` (removed), `app-settings`, `paper-desk` (per the open decision).
  - New requirements: connection by Tailscale, discovery, environment switch, the environment shown on every screen and in every confirmation.
  - 2026-12-11: the change's audit (its task 1.1) is done and written into its design: most of Portfolio, Funding and History is already served. Eleven gaps, each with a proposed outcome awaiting the owner. The one that blocks the ticket: galata-markets does not state, as a read, a login's limits, which accounts are shared or algo, or which are halted. Added to change A on 2026-12-11 as a read for any client granted real orders.
- [ ] **C2. OWNER: review the proposal.**
- [ ] **C3. Connection** (needs A6 on development, S3).
  - Read Tailscale state; list online peers; ask each for `/health`; list the environments.
  - States with their own words: Tailscale stopped, signed out, nothing answered, answered and refused the login.
  - Remove the token fields, the keychain entries and the connect-account screen.
- [ ] **C4. Shell.**
  - Top bar: sections, the environment pill (amber for real accounts), the switch.
  - Footer: Squawk strip and the age of each connection.
  - A switch tears down every section entity and stream, then rebuilds.
- [ ] **C5. Move Algos and Squawk in.**
  - Copy `galata-controlroom-core` modules (`markets`, `state`, `tuning`, `squawk`, `voice`, `feed`) and the app's `algos.rs`, `tabs.rs`, `squawk.rs`, `player.rs` with their tests.
  - Squawk lives as long as the window. Add the `objc2-avf-audio` dependency.
  - No redesign in this task: it must look and behave as controlroom does today.
- [ ] **C6. Reads through galata-markets.**
  - Portfolio, Markets, Funding, History and Risk read `/v1/accounts`, `/v1/candles`, `/v1/prices`, `/v1/live`, `/v1/instruments`, `/v1/watchlist`, `/v1/risk`, `/v1/strategies`.
  - Accounts are ledger aliases across venues, not a connected wallet.
  - Delete `market/ws.rs`, the venue feeds, `connect/`, the `connect/` web bundle and `rust-embed`.
- [ ] **C7. Orders through galata-exec** (needs B deployed to development).
  - Ticket, amend, cancel, close, close all, TP/SL rewritten onto the exec routes.
  - The ticket lists the venue's sub-accounts; algo accounts are shown and not selectable; the last sub-account per venue is remembered.
  - Confirmations name the sub-account, the venue and the environment.
  - Delete `trade/sign.rs`, `trade/exchange.rs`, `api_key.rs`, `k256`, `sha3`, the mainnet switch.
- [ ] **C8. Paper only in Algos.** Remove the paper account from every other section.
- [ ] **C9. Retire controlroom.** README pointer to galata-desk; archive the repo (**OWNER**).
- [ ] **C10. Docs, site and installer** in this repository, rewritten for a desk that needs a Galata stack.

## 8. Change D: section redesigns (this repository)

Needs: C4. One change per section, in this order. Each task: propose from the canvas, owner review, apply, screenshots with the `shot` feature.

- [ ] **D1. Connect screen.** Canvas: "0 Connect".
- [ ] **D2. Portfolio.** Canvas: "1 Portfolio".
  - Summary cards: account value, 24-hour PnL, margin used, protective orders resting.
  - Positions by sub-account, a Net row each, a whole-book line; USD equivalent and Delta columns.
  - "Who made it, 24 hours": by hand, algos, outside Galata.
  - Algo performance: one row per real algo, with a total.
- [ ] **D3. Markets.** Canvas: "2 Markets and the order ticket".
  - Tiles grouped by asset class with a class PnL; colour by 24-hour move, PnL or volatility, mixed up to 42% as today.
  - Chart with TP/SL lines.
  - Tabbed grid: Live orders (with "if exec stops" and actions on the desk's own orders) and Trade history; All markets / This market.
  - Order ticket as in C7.
- [ ] **D4. Algos.** Canvas: "3 Algos".
  - Totals for real algos with a breakdown; paper algos in a separate card.
  - List grouped real and paper; opens on the first that needs attention.
  - Detail: health strip (runner report, market data, orders, execution account), attention banner, controls that depend on the algo, "waiting for the runner" after a switch.
  - "Made and done": PnL and counts on one period switch.
  - Tabs: Now (holdings, resting orders with the algo's own check), Past trades, Limits, Params, Changes.
  - Limits and Params edit-and-review flows are not drawn yet; design them before applying.
- [ ] **D5. Risk.** Canvas: "4 Risk". **OWNER review of the draft first.**
- [ ] **D6. History and funding.** Canvas: "5 History and funding". **OWNER review of the draft first.**
- [ ] **D7. Watcher and Squawk.** Canvas: "6 Watcher and Squawk". **OWNER review of the draft first.**

### Visual rules every section keeps

- Gains blue, losses orange. Amber only for what needs attention.
- A state is a shape and a word as well as a colour.
- A real account carries REAL, a paper account PAPER.
- No write is sent until the user confirms a dialog that names what will change and what will not.
- A figure the service cannot state reads "unknown" or "stale", never zero.

## 9. Order of work

```
S1 S2 S3 S4      spikes, any order
A1 -> A2 -> A3 A4 A5 -> A6
B1 -> B2 -> B3 B4 B5 -> B6 -> B7        (alongside A)
C0, C1 -> C2 -> C3 C4 C5 C6 -> C7 C8 -> C9 C10
D1 .. D7         after C4, one at a time
```

## 10. Done means

- The desk opens with no token, lists production and development, and switches between them.
- No request leaves the desk for a venue.
- A stop-loss placed from the desk is still resting after a galata-exec restart.
- An algo can be enabled, paused and disabled from the desk, and its paper account reset.
- Squawk plays in every section and follows the environment.
- `galata-controlroom` is archived and its three specs are folded into the desk's.
