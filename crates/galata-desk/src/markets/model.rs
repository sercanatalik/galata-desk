//! What every Markets panel shares: the feed and what it last reported, the
//! watchlist, the period, colour and sort the tiles use, what each market is,
//! and the window's watcher connection. Each panel keeps only its own state
//! (its market, its pointer, what it has open) and reads the rest from here.

use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};

use galata_desk_core::market::candles::Candle;
use galata_desk_core::market::feed::{
    Chart, ChartKey, ChartView, Connection, MarketFeed, MarketSnapshot, Tile,
};
use galata_desk_core::market::option_chart;
use galata_desk_core::market::option_positions::{DeriveBook, Trade};
use galata_desk_core::market::pnl::{self, MarketPnl};
use galata_desk_core::market::shared::{
    self, Add, Added, Client as SharedClient, SharedFeed, SharedState,
};
use galata_desk_core::market::sort::{self, SortBy};
use galata_desk_core::market::watchlist::{AddError, Watchlist};
use galata_desk_core::market::{MarketId, MarketPeriod};
use galata_desk_core::model::PositionRow;
#[cfg(feature = "shot")]
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::venue::Http;
use gpui_kit::{App, Context, Entity, SharedString, Subscription, Task};

use super::CallLevel;
use crate::Core;
use crate::market_about::AboutBook;
use crate::market_tile::ColourBy;
use crate::portfolio::Portfolio;

/// How long a sorted order is held before it is worked out again.
pub(super) const SETTLE: Duration = Duration::from_secs(5);

/// How long to wait for a first connection before saying it has not come.
pub(super) const PATIENCE: Duration = Duration::from_secs(5);

/// Which market a panel shows.
pub enum MarketSource {
    /// The watchlist's selection: the windowed layout's panels.
    Watchlist,
    /// The panel's own: a workspace panel.
    #[allow(dead_code, reason = "the workspace's panels use it")]
    Own(Option<MarketId>),
}

impl MarketSource {
    /// The market a panel with this source shows.
    pub fn market(&self, model: &Entity<MarketsModel>, cx: &App) -> Option<MarketId> {
        match self {
            Self::Watchlist => model.read(cx).selected().cloned(),
            Self::Own(market) => market.clone(),
        }
    }

    /// Show `market`, for a panel that keeps its own. Whether it changed.
    #[allow(dead_code, reason = "the workspace's panels use it")]
    pub fn set(&mut self, market: Option<MarketId>) -> bool {
        match self {
            Self::Own(own) if *own != market => {
                *own = market;
                true
            }
            _ => false,
        }
    }
}

/// How many panels show each chart of their own. Two charts of one market
/// at one period are one chart to the feed: one history, one stream.
#[derive(Default)]
pub struct ChartHolds(HashMap<ChartKey, usize>);

impl ChartHolds {
    /// One more panel shows `key`. Whether the feed must start it.
    pub fn acquire(&mut self, key: ChartKey) -> bool {
        let count = self.0.entry(key).or_default();
        *count += 1;
        *count == 1
    }

    /// One panel fewer shows `key`. Whether the feed may stop it.
    pub fn release(&mut self, key: &ChartKey) -> bool {
        match self.0.get_mut(key) {
            Some(count) if *count > 1 => {
                *count -= 1;
                false
            }
            Some(_) => {
                self.0.remove(key);
                true
            }
            None => false,
        }
    }

    /// Every chart some panel shows.
    pub fn keys(&self) -> Vec<ChartKey> {
        self.0.keys().cloned().collect()
    }

    /// How many panels show `key`.
    #[cfg(test)]
    pub fn count(&self, key: &ChartKey) -> usize {
        self.0.get(key).copied().unwrap_or_default()
    }
}

pub struct MarketsModel {
    pub(super) portfolio: Entity<Portfolio>,
    pub(super) feed: MarketFeed,
    /// The markets are read from the open environment's galata-markets, and
    /// from no venue: one it does not capture is said to be not captured.
    pub(super) through_markets: bool,
    /// The open environment's galata-markets, where there is one.
    through: Option<galata_desk_core::markets::Client>,
    /// The charts the panels show of their own.
    pub(super) holds: ChartHolds,
    /// The History and Funding views, whose lists a blotter mirrors. Set by
    /// the window once Markets is made.
    pub(super) history: Option<Entity<crate::history::History>>,
    pub(super) funding: Option<Entity<crate::funding::Funding>>,
    pub(super) snapshot: MarketSnapshot,
    /// `None` until the default list can be decided, which needs the
    /// account's positions.
    pub(super) watchlist: Option<Watchlist>,
    pub(super) period: MarketPeriod,
    pub(super) colour: ColourBy,
    /// What the tiles are ordered by. Only the drawing order: the watchlist
    /// keeps its own.
    pub(super) sort: SortBy,
    /// The order the tiles were last drawn in, and when it was worked out.
    /// It is held for a few seconds so tiles do not jump on every tick.
    pub(super) order: Vec<MarketId>,
    pub(super) ordered_at: Option<Instant>,
    /// Work the order out again at the next draw, whatever its age.
    pub(super) reorder: bool,
    /// Something the user should know that is not about the venue.
    pub(super) warning: Option<SharedString>,
    /// What each watched market is: company, kind, deployer, oracle.
    pub(super) about: AboutBook,
    pub(super) opened_at: Instant,
    /// The window's connection to galata-watcher, while it has one: its
    /// armed call levels are drawn on the chart, and new ones added from the
    /// chart and the tiles.
    pub(super) watcher: Option<Entity<crate::watcher_link::WatcherLink>>,
    /// The shared watchlist, while galata-markets is configured
    /// (`market-watchlist`): the list is its, the selection this machine's.
    pub(super) shared: Option<SharedLink>,
    /// What the shared watchlist last said back: a refusal, or what the
    /// first copy could not take.
    pub(super) shared_notice: Option<SharedString>,
    /// What the first copy would add, in the headless tests, which reach no
    /// galata-markets.
    #[cfg(test)]
    pub(super) copied: Option<Vec<MarketId>>,
    /// What the add action would have asked galata-markets to add, in the
    /// headless tests.
    #[cfg(test)]
    pub(super) asked_adds: Vec<Add>,
    /// Choosing an option in the add action.
    pub(super) options: OptionsPick,
    /// With the shared watchlist, the perpetuals galata-markets offers, by
    /// dex, read as the add action opens.
    pub(super) perpetuals: Fetch<Vec<shared::Perpetual>>,
    /// Each watched option's figures now, from galata-markets.
    pub(super) option_quotes: HashMap<MarketId, shared::OptionQuote>,
    /// Each option chart some panel shows, from galata-markets
    /// (`markets-workspace`): options never reach the feed.
    pub(super) option_charts: HashMap<ChartKey, OptionChart>,
    /// The options a workspace panel other than a chart shows, by how many:
    /// their figures are read whether or not they are watched.
    pub(super) shown: HashMap<MarketId, usize>,
    /// The options a position panel shows, by how many: the Derive
    /// subaccounts are read while any is shown.
    pub(super) position_shown: HashMap<MarketId, usize>,
    /// The Derive subaccounts as last read, for the option position panel.
    pub(super) derive: DeriveState,
    _derive_task: Option<Task<()>>,
    _watcher_changes: Option<Subscription>,
    _watch: Task<()>,
    _subscriptions: Vec<Subscription>,
}

/// **An option's chart**, as galata-markets last answered: its mark candles
/// and its volatility, each bar's close the line's point.
#[derive(Default)]
pub(super) struct OptionChart {
    pub(super) mark: Vec<Candle>,
    pub(super) iv: Vec<Candle>,
    /// History has arrived once.
    pub(super) loaded: bool,
    /// The last attempt failed. It is tried again.
    pub(super) failed: bool,
    /// Why it cannot be loaded at all.
    pub(super) unavailable: Option<&'static str>,
    /// Loading it and keeping it current; dropped with it.
    _task: Option<Task<()>>,
}

/// **The owner's Derive book**, as the option position panel shows it.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) enum DeriveState {
    /// Not read: no position panel shows an option.
    #[default]
    Idle,
    /// Asked, not yet answered.
    Loading,
    /// The first read failed. It is tried again.
    #[cfg_attr(test, allow(dead_code, reason = "the headless tests read nothing"))]
    Failed,
    /// It cannot be read at all, and why.
    Unavailable(&'static str),
    /// As read at `read_ms`.
    Ready { book: DeriveBook, read_ms: u64 },
}

/// Why the option position panel has nothing to read.
pub(super) const POSITIONS_NEED_MARKETS: &str =
    "Option positions need galata-markets. Add its address and token in Settings.";
/// Why galata-markets will not show the Derive subaccounts.
pub(super) const POSITIONS_NEED_ACCESS: &str =
    "Option positions need a galata-markets token with account access. Use one in Settings.";

/// How often the Derive subaccounts are read while shown.
#[cfg(not(test))]
const DERIVE_EVERY: Duration = Duration::from_secs(2);

/// Why an option chart has nothing to load from.
pub(super) const NEEDS_MARKETS: &str =
    "Option charts need galata-markets. Add its address and token in Settings.";

/// Something asked of galata-markets for the add action.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) enum Fetch<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

/// Choosing an option to add: an underlying, then an expiry, then a strike
/// and right, each read from galata-markets as it is chosen.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct OptionsPick {
    pub(super) underlyings: Fetch<Vec<shared::Underlying>>,
    pub(super) underlying: Option<String>,
    pub(super) expiries: Fetch<Vec<shared::Expiry>>,
    /// `YYYY-MM-DD`.
    pub(super) expiry: Option<String>,
    pub(super) strikes: Fetch<Vec<shared::Strike>>,
}

/// The window's connection to the shared watchlist.
pub(super) struct SharedLink {
    pub(super) client: SharedClient,
    /// The list as last read, and whether the last read succeeded.
    pub(super) state: SharedState,
    /// The first copy of this machine's list is under way.
    copying: bool,
    _feed: Option<SharedFeed>,
    _watch: Task<()>,
}

/// What the account holds and has made, as the tiles show it.
pub(super) struct Account {
    /// `None` until the positions have first arrived.
    pub(super) positions: Option<Vec<PositionRow>>,
    /// Each market's PNL. `None` until the walk through the account's fills
    /// has finished.
    pub(super) pnl: Option<HashMap<MarketId, MarketPnl>>,
    /// When older fills may exist, the earliest one counted.
    pub(super) reaches_from: Option<u64>,
}

impl Account {
    pub(super) fn position(&self, market: &MarketId) -> Option<Option<&PositionRow>> {
        self.positions.as_ref().map(|all| {
            all.iter()
                .find(|p| p.dex == market.dex() && p.market == market.ticker() && !p.size.is_zero())
        })
    }

    pub(super) fn pnl(&self, market: &MarketId) -> Option<MarketPnl> {
        self.pnl
            .as_ref()
            .map(|all| all.get(market).copied().unwrap_or_default())
    }
}

impl MarketsModel {
    pub fn new(
        portfolio: Entity<Portfolio>,
        through: Option<galata_desk_core::markets::Client>,
        cx: &mut Context<Self>,
    ) -> Self {
        let core = Core::get(cx);
        let stored = core.store.watchlist();
        let watched: Vec<MarketId> = stored
            .as_ref()
            .map(|w| w.markets().to_vec())
            .unwrap_or_default();
        // The feed's tasks run on the I/O runtime.
        let through_markets = through.is_some();
        let environment = through.clone();
        let feed = {
            let _io = core.runtime.enter();
            match through {
                // An environment is open: its galata-markets, and no venue.
                Some(client) => MarketFeed::through(client, MarketPeriod::default(), watched),
                None => MarketFeed::live(
                    Http::at(core.info_url()),
                    core.ws_url(),
                    MarketPeriod::default(),
                    watched,
                ),
            }
        };
        #[allow(unused_mut)]
        let mut snapshots = feed.snapshots();
        // In the headless tests the view is given its snapshots directly. The
        // feed still runs, on the I/O runtime's threads, and a wake-up from
        // one of them is activity the deterministic test scheduler refuses:
        // so there the model does not listen to it.
        #[cfg(test)]
        let watch = {
            drop(snapshots);
            Task::ready(())
        };
        #[cfg(not(test))]
        let watch = cx.spawn(async move |this, cx| {
            while snapshots.changed().await.is_ok() {
                let snapshot = snapshots.borrow_and_update().clone();
                let applied = this.update(cx, |this, cx| {
                    this.snapshot = snapshot;
                    cx.notify();
                });
                if applied.is_err() {
                    break;
                }
            }
        });

        // The portfolio's positions decide the default list, and the held marks.
        let subscriptions = vec![cx.observe(&portfolio, |this, _, cx| {
            this.decide_default(cx);
            cx.notify();
        })];

        // Redraw once patience runs out, so "cannot reach the venue" can show.
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(PATIENCE + Duration::from_millis(100))
                .await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();

        let mut this = Self {
            portfolio,
            feed,
            through_markets,
            through: environment,
            holds: ChartHolds::default(),
            history: None,
            funding: None,
            snapshot: MarketSnapshot::default(),
            watchlist: stored,
            period: MarketPeriod::default(),
            colour: ColourBy::default(),
            sort: SortBy::default(),
            order: Vec::new(),
            ordered_at: None,
            reorder: false,
            warning: None,
            about: AboutBook::default(),
            opened_at: Instant::now(),
            watcher: None,
            shared: None,
            shared_notice: None,
            #[cfg(test)]
            copied: None,
            #[cfg(test)]
            asked_adds: Vec::new(),
            options: OptionsPick::default(),
            option_quotes: HashMap::new(),
            option_charts: HashMap::new(),
            shown: HashMap::new(),
            position_shown: HashMap::new(),
            derive: DeriveState::Idle,
            _derive_task: None,
            perpetuals: Fetch::Idle,
            _watcher_changes: None,
            _watch: watch,
            _subscriptions: subscriptions,
        };
        this.connect_shared(cx);
        this.decide_default(cx);
        this
    }

    /// Follow the shared watchlist as Settings now say: while galata-markets'
    /// address and token are saved, the list is its; otherwise it is this
    /// machine's, as before.
    pub(super) fn connect_shared(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let client = match &self.through {
            // An open environment's list is its galata-markets', asked with
            // no address and no token saved here.
            Some(markets) => SharedClient::through(markets),
            None => {
                let token = core
                    .secrets
                    .get(galata_desk_core::risk::MARKETS_TOKEN_NAME)
                    .ok()
                    .flatten();
                let (Some(url), Some(token)) = (core.markets_url.clone(), token) else {
                    self.shared = None;
                    self.restart_option_charts(cx);
                    return;
                };
                SharedClient::new(url, token)
            }
        };
        // The headless tests give the model its states directly.
        #[cfg(not(test))]
        let (feed, watch) = {
            let feed = {
                let _io = core.runtime.enter();
                SharedFeed::start(client.clone())
            };
            let mut states = feed.states();
            let watch = cx.spawn(async move |this, cx| {
                while states.changed().await.is_ok() {
                    let state = states.borrow_and_update().clone();
                    if this
                        .update(cx, |this: &mut Self, cx| this.take_shared(state, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            });
            (Some(feed), watch)
        };
        #[cfg(test)]
        let (feed, watch) = (None, Task::ready(()));
        #[cfg(not(test))]
        self.poll_option_quotes(client.clone(), cx);
        self.shared = Some(SharedLink {
            client,
            state: SharedState::default(),
            copying: false,
            _feed: feed,
            _watch: watch,
        });
        self.restart_option_charts(cx);
    }

    /// Read the watched options' figures from galata-markets every two
    /// seconds, for as long as this model lives.
    #[cfg(not(test))]
    fn poll_option_quotes(&mut self, client: SharedClient, cx: &mut Context<Self>) {
        let runtime = Core::get(cx).runtime.clone();
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(names) = this.update(cx, |this: &mut Self, _| {
                    this.quoted_options()
                        .iter()
                        .map(|m| m.ticker().to_string())
                        .collect::<Vec<_>>()
                }) else {
                    break;
                };
                let client = client.clone();
                let answer = runtime
                    .spawn(async move { client.option_quotes(&names).await })
                    .await;
                if let Ok(Ok(quotes)) = answer {
                    let _ = this.update(cx, |this: &mut Self, cx| {
                        this.option_quotes = quotes
                            .into_iter()
                            .map(|(name, q)| (MarketId::option(&name), q))
                            .collect();
                        cx.notify();
                    });
                }
                cx.background_executor().timer(shared::EVERY).await;
            }
        })
        .detach();
    }

    /// Follow a shared watchlist as `state` says, in the headless tests: as
    /// though galata-markets were configured and had answered so.
    #[cfg(test)]
    pub(super) fn share_for_test(&mut self, state: SharedState, cx: &mut Context<Self>) {
        if self.shared.is_none() {
            let url = galata_desk_core::risk::MarketsUrl::parse("http://127.0.0.1:9")
                .expect("a loopback address");
            self.shared = Some(SharedLink {
                client: SharedClient::new(url, "stand-in"),
                state: SharedState::default(),
                copying: false,
                _feed: None,
                _watch: Task::ready(()),
            });
            self.restart_option_charts(cx);
        }
        self.take_shared(state, cx);
    }

    /// The option charts being loaded or kept current, in the headless tests.
    #[cfg(test)]
    pub fn option_chart_keys(&self) -> Vec<ChartKey> {
        let mut keys: Vec<ChartKey> = self.option_charts.keys().cloned().collect();
        keys.sort_by_key(|k| format!("{k:?}"));
        keys
    }

    /// The candles an option chart draws, in the headless tests.
    #[cfg(test)]
    pub fn chart_view_for_test(&self, key: &ChartKey) -> Vec<Candle> {
        match self.chart_view(key) {
            Some(ChartView::Ready(chart)) => chart.candles,
            _ => Vec::new(),
        }
    }

    /// An option chart's volatility points, in the headless tests.
    #[cfg(test)]
    pub fn option_iv_for_test(&self, key: &ChartKey) -> Vec<Candle> {
        self.option_iv(key)
    }

    /// The charts the feed was last reported holding, in the headless tests.
    #[cfg(test)]
    pub fn snapshot_chart_keys(&self) -> Vec<ChartKey> {
        self.snapshot.charts.keys().cloned().collect()
    }

    /// The options whose figures are read, in the headless tests.
    #[cfg(test)]
    pub fn quoted_option_names(&self) -> Vec<String> {
        self.quoted_options()
            .iter()
            .map(|m| m.ticker().to_string())
            .collect()
    }

    /// Whether the list can be changed now. With the shared watchlist, only
    /// while galata-markets answered its latest read.
    pub(super) fn read_only(&self) -> bool {
        self.shared.as_ref().is_some_and(|l| !l.state.reachable())
    }

    /// **Take the shared watchlist as last read**: copy this machine's list
    /// into it once, then follow it — what left it removed as a remove here
    /// would be, what joined it watched — and keep it, so a launch that cannot
    /// reach galata-markets shows the last one received.
    pub(super) fn take_shared(&mut self, state: SharedState, cx: &mut Context<Self>) {
        let Some(link) = &mut self.shared else {
            return;
        };
        link.state = state.clone();
        let Some(rows) = state.rows else {
            cx.notify();
            return;
        };
        if !link.copying && !Core::get(cx).store.shared_copied() {
            let local: Vec<MarketId> = self
                .watchlist
                .as_ref()
                .map(|w| w.markets().to_vec())
                .unwrap_or_default();
            let copy = shared::to_copy(&local, &rows);
            link.copying = true;
            self.copy_to_shared(copy, cx);
        }
        let list = self.watchlist.get_or_insert_with(Watchlist::default);
        let before: Vec<MarketId> = list.markets().to_vec();
        list.follow(&rows);
        for gone in before.iter().filter(|m| !list.contains(m)) {
            self.feed.unwatch(gone.clone());
        }
        for joined in list.markets().iter().filter(|m| !before.contains(m)) {
            self.feed.watch(joined.clone());
        }
        self.feed.select(list.selected().cloned());
        if list.markets() != before.as_slice() {
            self.reorder = true;
        }
        self.save(cx);
        cx.notify();
    }

    /// Add each market to the shared watchlist, in order, once: a market it
    /// refuses is named, and does not stop the others.
    fn copy_to_shared(&mut self, markets: Vec<MarketId>, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            self.copied = Some(markets);
            let _ = Core::get(cx).store.mark_shared_copied(now_ms());
            if let Some(link) = &mut self.shared {
                link.copying = false;
            }
            return;
        }
        #[allow(unreachable_code)]
        let Some(link) = &self.shared else {
            return;
        };
        let client = link.client.clone();
        let runtime = Core::get(cx).runtime.clone();
        cx.spawn(async move |this, cx| {
            let mut refused = Vec::new();
            for market in markets {
                let Some(add) = Add::of_perpetual(&market) else {
                    continue;
                };
                let client = client.clone();
                match runtime.spawn(async move { client.add(&add).await }).await {
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => refused.push(format!("{market} ({e})")),
                    Err(_) => refused.push(market.to_string()),
                }
            }
            let _ = this.update(cx, |this: &mut Self, cx| {
                if let Err(e) = Core::get(cx).store.mark_shared_copied(now_ms()) {
                    this.warning =
                        Some(format!("The watchlist copy could not be remembered: {e}").into());
                }
                if let Some(link) = &mut this.shared {
                    link.copying = false;
                }
                if !refused.is_empty() {
                    this.shared_notice = Some(
                        format!("Not copied to the shared watchlist: {}", refused.join(", "))
                            .into(),
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// **The perpetuals the add action offers**: galata-markets' with the
    /// shared watchlist — the venue's listing as capture reads it, delisted
    /// ones left out, main dex first — and otherwise the venue's own, as
    /// before. Leverage is the venue's, where the desk has read it.
    pub(super) fn picker_listing(&self) -> galata_desk_core::market::feed::Listing {
        use galata_desk_core::market::feed::{Listed, Listing};
        if self.shared.is_none() {
            return self.snapshot.listing.clone();
        }
        match &self.perpetuals {
            Fetch::Idle | Fetch::Loading => Listing::Loading,
            Fetch::Failed(_) => Listing::Failed,
            Fetch::Ready(perps) => {
                let leverage = |market: &MarketId| match &self.snapshot.listing {
                    Listing::Ready(listed) => listed
                        .iter()
                        .find(|l| &l.market == market)
                        .map_or(0, |l| l.max_leverage),
                    _ => 0,
                };
                let mut listed: Vec<Listed> = perps
                    .iter()
                    .filter(|p| p.active)
                    .map(|p| {
                        let market = match &p.dex {
                            Some(dex) => MarketId::from_parts(dex, &p.ticker),
                            None => MarketId::new(p.ticker.clone()),
                        };
                        Listed {
                            max_leverage: leverage(&market),
                            market,
                        }
                    })
                    .collect();
                // Main dex first, then each builder dex, each in galata-markets' order.
                listed.sort_by_key(|l| (!l.market.dex().is_empty(), l.market.dex().to_string()));
                Listing::Ready(std::sync::Arc::new(listed))
            }
        }
    }

    /// Read the perpetuals galata-markets offers, as the add action opens:
    /// each time, so what was added since reads as watched.
    pub(super) fn load_perpetuals(&mut self, cx: &mut Context<Self>) {
        let Some(link) = &self.shared else {
            return;
        };
        // The headless tests do not reach galata-markets.
        if cfg!(test) {
            return;
        }
        if !matches!(self.perpetuals, Fetch::Ready(_)) {
            self.perpetuals = Fetch::Loading;
        }
        let client = link.client.clone();
        let runtime = Core::get(cx).runtime.clone();
        cx.spawn(async move |this, cx| {
            let answer = runtime
                .spawn(async move { client.perpetuals().await })
                .await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.perpetuals = fetched(answer);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Read the underlyings with options, as the add action opens.
    pub(super) fn load_underlyings(&mut self, cx: &mut Context<Self>) {
        let Some(link) = &self.shared else {
            return;
        };
        if matches!(self.options.underlyings, Fetch::Loading | Fetch::Ready(_)) {
            return;
        }
        // The headless tests do not reach galata-markets.
        if cfg!(test) {
            return;
        }
        self.options.underlyings = Fetch::Loading;
        let client = link.client.clone();
        let runtime = Core::get(cx).runtime.clone();
        cx.spawn(async move |this, cx| {
            let answer = runtime
                .spawn(async move { client.underlyings().await })
                .await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.options.underlyings = fetched(answer);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Choose an underlying, and read its expiries.
    pub(super) fn pick_underlying(&mut self, underlying: String, cx: &mut Context<Self>) {
        let Some(link) = &self.shared else {
            return;
        };
        self.options.underlying = Some(underlying.clone());
        self.options.expiry = None;
        self.options.strikes = Fetch::Idle;
        // The headless tests do not reach galata-markets.
        if cfg!(test) {
            cx.notify();
            return;
        }
        self.options.expiries = Fetch::Loading;
        let client = link.client.clone();
        let runtime = Core::get(cx).runtime.clone();
        cx.spawn(async move |this, cx| {
            let asked = underlying.clone();
            let answer = runtime
                .spawn(async move { client.expiries(&asked).await })
                .await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                if this.options.underlying.as_deref() == Some(&underlying) {
                    this.options.expiries = fetched(answer);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Choose an expiry, and read its strikes.
    pub(super) fn pick_expiry(&mut self, expiry: String, cx: &mut Context<Self>) {
        let (Some(link), Some(underlying)) = (&self.shared, self.options.underlying.clone()) else {
            return;
        };
        self.options.expiry = Some(expiry.clone());
        // The headless tests do not reach galata-markets.
        if cfg!(test) {
            cx.notify();
            return;
        }
        self.options.strikes = Fetch::Loading;
        let client = link.client.clone();
        let runtime = Core::get(cx).runtime.clone();
        cx.spawn(async move |this, cx| {
            let asked = expiry.clone();
            let answer = runtime
                .spawn(async move { client.strikes(&underlying, &asked).await })
                .await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                if this.options.expiry.as_deref() == Some(&expiry) {
                    this.options.strikes = fetched(answer);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Add the chosen underlying and expiry's option at `strike`, `right`
    /// being `call` or `put`.
    pub(super) fn add_option(&mut self, strike: String, right: &str, cx: &mut Context<Self>) {
        let (Some(underlying), Some(expiry)) =
            (self.options.underlying.clone(), self.options.expiry.clone())
        else {
            return;
        };
        self.add_shared(
            Add::Option {
                underlying,
                expiry,
                strike,
                right: right.to_string(),
            },
            cx,
        );
        // Its strikes again, so the one added reads as watched.
        if let Some(expiry) = self.options.expiry.clone() {
            self.pick_expiry(expiry, cx);
        }
    }

    /// Ask galata-markets to add `add`, and watch it once it says so.
    pub(super) fn add_shared(&mut self, add: Add, cx: &mut Context<Self>) {
        let Some(link) = &self.shared else {
            return;
        };
        if !link.state.reachable() {
            self.shared_notice =
                Some("The watchlist is read-only until galata-markets is reached again.".into());
            cx.notify();
            return;
        }
        #[cfg(test)]
        {
            self.asked_adds.push(add);
            cx.notify();
            return;
        }
        #[allow(unreachable_code)]
        let client = link.client.clone();
        let runtime = Core::get(cx).runtime.clone();
        cx.spawn(async move |this, cx| {
            let answer = runtime.spawn(async move { client.add(&add).await }).await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                match answer {
                    Ok(Ok(Added::New(row) | Added::AlreadyWatched(row))) => {
                        this.shared_notice = None;
                        if let (Some(list), Some(market)) = (&mut this.watchlist, row.market())
                            && list.add(market.clone()).is_ok()
                        {
                            this.feed.watch(market);
                            this.feed.select(list.selected().cloned());
                            this.save(cx);
                        }
                    }
                    Ok(Err(e)) => this.shared_notice = Some(e.to_string().into()),
                    Err(_) => {
                        this.shared_notice = Some("galata-markets could not be asked.".into())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Start the feed on the selected market. Called once the shell has
    /// applied any screenshot state.
    pub(super) fn start(&mut self) {
        self.feed
            .select(self.watchlist.as_ref().and_then(|w| w.selected().cloned()));
    }

    /// Each chart some panel holds, with how many hold it.
    #[cfg(test)]
    pub fn chart_holds(&self) -> Vec<(ChartKey, usize)> {
        let mut holds: Vec<_> = self
            .holds
            .keys()
            .into_iter()
            .map(|key| {
                let count = self.holds.count(&key);
                (key, count)
            })
            .collect();
        holds.sort_by_key(|(key, _)| format!("{key:?}"));
        holds
    }

    /// A panel starts showing `key`: the feed streams and loads it unless
    /// another panel already shows it. **An option's chart is galata-markets'**:
    /// it is loaded here, never by the feed.
    pub(super) fn acquire(&mut self, key: ChartKey, cx: &mut Context<Self>) {
        if self.holds.acquire(key.clone()) {
            if key.market.is_option() {
                let before = self.derive_wanted();
                self.start_option_chart(key, cx);
                self.sync_derive(before, cx);
            } else {
                self.feed.set_charts(self.holds.keys());
            }
        }
    }

    /// A panel stops showing `key`: the feed stops it once no panel does,
    /// and an option's chart stops being asked for.
    pub(super) fn release(&mut self, key: &ChartKey) {
        if self.holds.release(key) {
            if key.market.is_option() {
                self.option_charts.remove(key);
                if !self.derive_wanted() {
                    self.stop_derive();
                }
            } else {
                self.feed.set_charts(self.holds.keys());
            }
        }
    }

    /// What a chart panel showing `key` can draw: the feed's for a perpetual;
    /// for an option, galata-markets' mark candles, the newest one moved by
    /// the option's live mark.
    pub(super) fn chart_view(&self, key: &ChartKey) -> Option<ChartView> {
        if !key.market.is_option() {
            return self.snapshot.charts.get(key).cloned();
        }
        let chart = self.option_charts.get(key)?;
        Some(if let Some(why) = chart.unavailable {
            ChartView::Unavailable(why)
        } else if !chart.loaded && chart.failed {
            ChartView::Failed
        } else if !chart.loaded {
            ChartView::Loading
        } else {
            ChartView::Ready(Chart {
                market: key.market.clone(),
                interval: key.period.interval(),
                candles: self.live_tail(key, &chart.mark, |q| q.mark),
            })
        })
    }

    /// An option chart's volatility, a point per candle, the newest moved by
    /// the live quote. Empty where the venue printed none.
    pub(super) fn option_iv(&self, key: &ChartKey) -> Vec<Candle> {
        self.option_charts
            .get(key)
            .filter(|c| c.loaded)
            .map(|c| self.live_tail(key, &c.iv, |q| q.iv))
            .unwrap_or_default()
    }

    fn live_tail(
        &self,
        key: &ChartKey,
        held: &[Candle],
        value: fn(&shared::OptionQuote) -> Option<galata_desk_core::rust_decimal::Decimal>,
    ) -> Vec<Candle> {
        let live = self
            .option_quotes
            .get(&key.market)
            .and_then(value)
            .filter(|_| !self.option_expired(&key.market) && !held.is_empty());
        match live {
            Some(v) => option_chart::with_live(held, key.period.interval(), now_ms(), v),
            None => held.to_vec(),
        }
    }

    /// When an option expires, in milliseconds: its terms where
    /// galata-markets stated them, else the end of the day its name gives.
    pub(super) fn option_expiry_ms(&self, market: &MarketId) -> Option<u64> {
        self.watchlist
            .as_ref()
            .and_then(|w| w.terms(market))
            .and_then(|t| u64::try_from(t.expiry_micros / 1_000).ok())
            .or_else(|| option_chart::expiry_bound_of_name(market.venue_name()))
    }

    /// Whether an option is past its expiry.
    pub(super) fn option_expired(&self, market: &MarketId) -> bool {
        self.watchlist
            .as_ref()
            .is_some_and(|w| w.is_expired(market))
            || self.option_expiry_ms(market).is_some_and(|e| now_ms() >= e)
    }

    /// Start loading an option's chart from galata-markets, or say it cannot.
    fn start_option_chart(&mut self, key: ChartKey, cx: &mut Context<Self>) {
        let mut chart = OptionChart::default();
        match self.shared.as_ref().map(|l| l.client.clone()) {
            None => chart.unavailable = Some(NEEDS_MARKETS),
            #[cfg(not(test))]
            Some(client) => chart._task = Some(self.load_option_chart(key.clone(), client, cx)),
            // The headless tests give the model its answers directly.
            #[cfg(test)]
            Some(_) => {
                let _ = cx;
            }
        }
        self.option_charts.insert(key, chart);
    }

    /// A position panel starts or stops showing a market: the Derive
    /// subaccounts are read while any shows an option, or a chart does (its
    /// trades are marked on it), and not otherwise.
    pub(super) fn show_position(
        &mut self,
        was: Option<&MarketId>,
        now: Option<&MarketId>,
        cx: &mut Context<Self>,
    ) {
        if was == now {
            return;
        }
        let before = self.derive_wanted();
        if let Some(market) = now.filter(|m| m.is_option()) {
            *self.position_shown.entry(market.clone()).or_default() += 1;
        }
        if let Some(market) = was.filter(|m| m.is_option())
            && let Some(count) = self.position_shown.get_mut(market)
        {
            *count -= 1;
            if *count == 0 {
                self.position_shown.remove(market);
            }
        }
        self.sync_derive(before, cx);
    }

    /// Whether anything shown needs the Derive subaccounts: a position panel
    /// on an option, or an option's chart.
    fn derive_wanted(&self) -> bool {
        !self.position_shown.is_empty() || !self.option_charts.is_empty()
    }

    /// Start or stop reading the Derive subaccounts as what is shown needs
    /// them, `before` being whether it did.
    fn sync_derive(&mut self, before: bool, cx: &mut Context<Self>) {
        match (before, self.derive_wanted()) {
            (false, true) => self.start_derive(cx),
            (true, false) => self.stop_derive(),
            _ => {}
        }
    }

    fn stop_derive(&mut self) {
        self._derive_task = None;
        self.derive = DeriveState::Idle;
    }

    /// An option's fills in every Derive subaccount, newest first, once read.
    pub(super) fn option_trades(&self, market: &MarketId) -> Option<&[Trade]> {
        match &self.derive {
            DeriveState::Ready { book, .. } => book
                .fills
                .as_ref()
                .map(|f| f.get(market.venue_name()).map_or(&[][..], Vec::as_slice)),
            _ => None,
        }
    }

    /// Whether the Derive subaccounts are being read.
    #[cfg(test)]
    pub fn derive_read(&self) -> bool {
        !matches!(self.derive, DeriveState::Idle)
    }

    /// Start reading the Derive subaccounts, or say they cannot be read.
    fn start_derive(&mut self, cx: &mut Context<Self>) {
        self._derive_task = None;
        // A screenshot never shows the owner's Derive positions or trades:
        // the pictures are published.
        if cfg!(feature = "shot") {
            self.derive = DeriveState::Unavailable(POSITIONS_NEED_ACCESS);
            cx.notify();
            return;
        }
        match self.shared.as_ref().map(|l| l.client.clone()) {
            None => self.derive = DeriveState::Unavailable(POSITIONS_NEED_MARKETS),
            #[cfg(not(test))]
            Some(client) => {
                self.derive = DeriveState::Loading;
                self._derive_task = Some(self.read_derive(client, cx));
            }
            // The headless tests give the model its answers directly.
            #[cfg(test)]
            Some(_) => {
                let _ = cx;
                self.derive = DeriveState::Loading;
            }
        }
        cx.notify();
    }

    /// **Read the Derive subaccounts while shown**: their holdings and orders
    /// every two seconds, their fills every thirty and at once when a
    /// holding's amount changes, since a fill changes it.
    #[cfg(not(test))]
    fn read_derive(&self, client: SharedClient, cx: &mut Context<Self>) -> Task<()> {
        let runtime = Core::get(cx).runtime.clone();
        cx.spawn(async move |this, cx| {
            let mut schedule = galata_desk_core::market::option_positions::FillsSchedule::default();
            loop {
                let now = now_ms();
                let want_fills = schedule.want(now);
                let reader = client.clone();
                let answer = runtime
                    .spawn(async move { reader.derive_book(want_fills.then_some(now)).await })
                    .await;
                let Ok(()) = this.update(cx, |m: &mut Self, cx| {
                    match answer {
                        Ok(Ok(mut book)) => {
                            let got = want_fills && book.fills.is_some();
                            schedule.took(now, got, &book);
                            // Fills not asked this time are the last ones.
                            if !got && let DeriveState::Ready { book: last, .. } = &m.derive {
                                book.fills = book.fills.take().or_else(|| last.fills.clone());
                            }
                            m.derive = DeriveState::Ready { book, read_ms: now };
                        }
                        Ok(Err(
                            shared::SharedError::NotGranted | shared::SharedError::TokenRefused,
                        )) => m.derive = DeriveState::Unavailable(POSITIONS_NEED_ACCESS),
                        // Kept as last read; a first failure is said.
                        _ => {
                            if !matches!(m.derive, DeriveState::Ready { .. }) {
                                m.derive = DeriveState::Failed;
                            }
                        }
                    }
                    cx.notify();
                }) else {
                    break;
                };
                cx.background_executor().timer(DERIVE_EVERY).await;
            }
        })
    }

    /// Give the Derive book its answer, in the headless tests.
    #[cfg(test)]
    pub fn set_derive_for_test(&mut self, book: Option<DeriveBook>, cx: &mut Context<Self>) {
        self.derive = match book {
            Some(book) => DeriveState::Ready {
                book,
                read_ms: now_ms(),
            },
            None => DeriveState::Unavailable(POSITIONS_NEED_ACCESS),
        };
        cx.notify();
    }

    /// Start every option chart again: galata-markets' settings changed.
    fn restart_option_charts(&mut self, cx: &mut Context<Self>) {
        if self.derive_wanted() {
            self.start_derive(cx);
        }
        let keys: Vec<ChartKey> = self
            .holds
            .keys()
            .into_iter()
            .filter(|k| k.market.is_option())
            .collect();
        for key in keys {
            self.start_option_chart(key, cx);
        }
    }

    /// **Load an option's chart and keep it current**: its whole window once,
    /// then its last two bars every few seconds while it trades. A failure
    /// is said and tried again.
    #[cfg(not(test))]
    fn load_option_chart(
        &self,
        key: ChartKey,
        client: SharedClient,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        use galata_desk_core::market::shared::Sampled;
        let runtime = Core::get(cx).runtime.clone();
        let expiry_ms = self.option_expiry_ms(&key.market);
        cx.spawn(async move |this, cx| {
            loop {
                let window = option_chart::window(key.period, now_ms(), expiry_ms);
                let Ok(held) = this.read_with(cx, |m: &Self, _| {
                    m.option_charts
                        .get(&key)
                        .filter(|c| c.loaded)
                        .map(|c| option_chart::tail_from(&c.mark, window))
                }) else {
                    break;
                };
                let from = held.unwrap_or(window.from_ms);
                let (client, market, interval) =
                    (client.clone(), key.market.clone(), key.period.interval());
                let answer = runtime
                    .spawn(async move {
                        let mark = client
                            .candles(&market, Sampled::Mark, interval, from, window.to_ms)
                            .await?;
                        // No volatility is no line, never a failed chart.
                        let iv = client
                            .candles(&market, Sampled::Iv, interval, from, window.to_ms)
                            .await
                            .unwrap_or_default();
                        Ok::<_, shared::SharedError>((mark, iv))
                    })
                    .await;
                let Ok(loaded) = this.update(cx, |m: &mut Self, cx| {
                    let Some(chart) = m.option_charts.get_mut(&key) else {
                        return false;
                    };
                    match answer {
                        Ok(Ok((mark, iv))) => {
                            if chart.loaded {
                                option_chart::merge(&mut chart.mark, mark, window.from_ms);
                                option_chart::merge(&mut chart.iv, iv, window.from_ms);
                            } else {
                                (chart.mark, chart.iv) = (mark, iv);
                            }
                            chart.loaded = true;
                            chart.failed = false;
                        }
                        _ => chart.failed = true,
                    }
                    cx.notify();
                    chart.loaded
                }) else {
                    break;
                };
                if loaded && !window.live {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(option_chart::TAIL_EVERY_MS))
                    .await;
            }
        })
    }

    /// A panel other than a chart starts or stops showing a market: an
    /// option's figures are read while any panel shows it.
    pub(super) fn show(&mut self, was: Option<&MarketId>, now: Option<&MarketId>) {
        if was == now {
            return;
        }
        if let Some(market) = now.filter(|m| m.is_option()) {
            *self.shown.entry(market.clone()).or_default() += 1;
        }
        if let Some(market) = was.filter(|m| m.is_option())
            && let Some(count) = self.shown.get_mut(market)
        {
            *count -= 1;
            if *count == 0 {
                self.shown.remove(market);
            }
        }
    }

    /// Every option whose figures are read: the watched ones that trade, and
    /// any a panel shows.
    pub(super) fn quoted_options(&self) -> Vec<MarketId> {
        let mut names: Vec<MarketId> = self
            .watchlist
            .as_ref()
            .map(|w| {
                w.markets()
                    .iter()
                    .filter(|m| m.is_option() && !w.is_expired(m))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let shown = self
            .shown
            .keys()
            .cloned()
            .chain(self.holds.keys().into_iter().map(|k| k.market))
            .filter(|m| m.is_option());
        for market in shown {
            if !names.contains(&market) {
                names.push(market);
            }
        }
        names
    }

    /// Give an option chart its answer, in the headless tests.
    #[cfg(test)]
    pub fn set_option_chart(
        &mut self,
        key: &ChartKey,
        answer: Option<(Vec<Candle>, Vec<Candle>)>,
        cx: &mut Context<Self>,
    ) {
        if let Some(chart) = self.option_charts.get_mut(key) {
            match answer {
                Some((mark, iv)) => {
                    (chart.mark, chart.iv) = (mark, iv);
                    chart.loaded = true;
                    chart.failed = false;
                }
                None => chart.failed = true,
            }
        }
        cx.notify();
    }

    /// Use this connection to the watcher, or none.
    pub(super) fn set_watcher(
        &mut self,
        link: Option<Entity<crate::watcher_link::WatcherLink>>,
        cx: &mut Context<Self>,
    ) {
        self._watcher_changes = link.as_ref().map(|l| cx.observe(l, |_, _, cx| cx.notify()));
        self.watcher = link;
        cx.notify();
    }

    /// The watcher's armed levels in `market`, and whether levels can be
    /// added: only while it answers, is configured, and watches the network
    /// shown here.
    pub(super) fn calls_in(&self, market: &MarketId, cx: &App) -> (Vec<CallLevel>, bool) {
        let Some(link) = &self.watcher else {
            return (Vec::new(), false);
        };
        let snapshot = link.read(cx).snapshot();
        let Some(config) = snapshot.config.config() else {
            return (Vec::new(), false);
        };
        if config.network != Core::get(cx).network {
            return (Vec::new(), false);
        }
        let levels = config
            .armed_in(market.coin())
            .map(|l| CallLevel {
                price: l.price,
                note: l.note.clone(),
            })
            .collect();
        (levels, snapshot.editable().is_some())
    }

    /// Ask the venue what each watched market is, once per session. A main
    /// dex market has nothing to ask: it is crypto, its oracle the
    /// validators'. A failed answer is asked again a minute later.
    pub(super) fn want_about(&mut self, cx: &mut Context<Self>) {
        let markets: Vec<MarketId> = self
            .snapshot
            .tiles
            .iter()
            .map(|t| t.market.clone())
            .collect();
        for market in markets {
            if market.dex().is_empty() && self.about.get(&market).is_none() {
                self.about
                    .put(market, galata_desk_core::market::about::About::main_dex());
            }
        }
        // The headless tests do not reach the venue. Nor does an open
        // environment: what a market is, beyond its instrument reference,
        // galata-markets does not serve, and it is not asked of the venue.
        if cfg!(test) || self.through_markets {
            return;
        }
        let core = Core::get(cx);
        let runtime = core.runtime.clone();
        let info = galata_desk_core::venue::Info::new(Http::at(core.info_url()));
        if !self.about.dexes_asked {
            self.about.dexes_asked = true;
            let (runtime, info) = (runtime.clone(), info.clone());
            cx.spawn(async move |this, cx| {
                let answer = runtime.spawn(async move { info.dex_infos().await }).await;
                let _ = this.update(cx, |this, cx| match answer {
                    Ok(Ok(dexes)) => {
                        this.about.put_dexes(dexes);
                        cx.notify();
                    }
                    _ => this.retry_about(None, cx),
                });
            })
            .detach();
        }
        let wanted: Vec<MarketId> = self
            .snapshot
            .tiles
            .iter()
            .filter(|t| !t.unavailable && !t.market.dex().is_empty())
            .map(|t| t.market.clone())
            .filter(|m| self.about.get(m).is_none() && !self.about.asked.contains(m))
            .collect();
        for market in wanted {
            self.about.asked.insert(market.clone());
            let (runtime, info) = (runtime.clone(), info.clone());
            cx.spawn(async move |this, cx| {
                let coin = market.coin().to_string();
                let answer = runtime
                    .spawn(async move { info.perp_annotation(&coin).await })
                    .await;
                let _ = this.update(cx, |this, cx| match answer {
                    Ok(Ok(annotation)) => {
                        let about = galata_desk_core::market::about::About::of(
                            &annotation.unwrap_or_default(),
                            market.ticker(),
                        );
                        this.about.put(market, about);
                        cx.notify();
                    }
                    _ => this.retry_about(Some(market), cx),
                });
            })
            .detach();
        }
    }

    /// Forget that `market` (or, for `None`, the dexes) was asked for, a
    /// minute from now, so the next draw asks again.
    fn retry_about(&mut self, market: Option<MarketId>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(60))
                .await;
            let _ = this.update(cx, |this, cx| {
                match market {
                    Some(m) => {
                        this.about.asked.remove(&m);
                    }
                    None => this.about.dexes_asked = false,
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// With no remembered watchlist, start from what the account holds, once
    /// its positions are known.
    fn decide_default(&mut self, cx: &mut Context<Self>) {
        // The shared watchlist is galata-markets': no default is decided here.
        if self.watchlist.is_some() || self.shared.is_some() {
            return;
        }
        let Some(list) = self
            .portfolio
            .read(cx)
            .positions()
            .map(Watchlist::default_for)
        else {
            return;
        };
        for market in list.markets() {
            self.feed.watch(market.clone());
        }
        self.feed.select(list.selected().cloned());
        self.watchlist = Some(list);
        self.save(cx);
    }

    /// The watchlist's selected market: the one the windowed panel shows.
    pub(super) fn selected(&self) -> Option<&MarketId> {
        self.watchlist.as_ref()?.selected()
    }

    /// Make `market` the watchlist's selection. Whether it changed.
    pub(super) fn select(&mut self, market: &MarketId, cx: &mut Context<Self>) -> bool {
        let Some(list) = &mut self.watchlist else {
            return false;
        };
        let changed = list.selected() != Some(market) && list.select(market);
        if changed {
            self.feed.select(Some(market.clone()));
            self.save(cx);
        }
        cx.notify();
        changed
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if let Some(list) = &self.watchlist
            && let Err(error) = Core::get(cx).store.save_watchlist(list)
        {
            self.warning = Some(format!("The watchlist could not be saved: {error}").into());
        }
    }

    pub(super) fn add(&mut self, market: MarketId, cx: &mut Context<Self>) {
        if self.shared.is_some() {
            if let Some(add) = Add::of_perpetual(&market) {
                self.add_shared(add, cx);
            }
            return;
        }
        let Some(list) = &mut self.watchlist else {
            return;
        };
        match list.add(market.clone()) {
            Ok(()) => {
                self.feed.watch(market);
                // A market added to an empty watchlist becomes the selection.
                self.feed.select(list.selected().cloned());
                self.save(cx);
            }
            // The list shows both states; choosing such a row adds nothing.
            Err(AddError::AlreadyWatched) => {}
        }
        cx.notify();
    }

    /// Stop watching `market`. Whether it was watched.
    pub(super) fn remove(&mut self, market: &MarketId, cx: &mut Context<Self>) -> bool {
        if let Some(link) = &self.shared {
            if self.watchlist.as_ref().is_some_and(|w| w.is_pinned(market)) {
                self.shared_notice = Some(
                    format!("{market} is pinned by the deployment and is removed only there.")
                        .into(),
                );
            } else if !link.state.reachable() {
                self.shared_notice = Some(
                    "The watchlist is read-only until galata-markets is reached again.".into(),
                );
            } else {
                let (client, market) = (link.client.clone(), market.clone());
                let runtime = Core::get(cx).runtime.clone();
                cx.spawn(async move |this, cx| {
                    let asked = market.clone();
                    let answer = runtime
                        .spawn(async move { client.remove(&asked).await })
                        .await;
                    let _ = this.update(cx, |this: &mut Self, cx| match answer {
                        Ok(Ok(_)) => {
                            this.shared_notice = None;
                            this.remove_here(&market, cx);
                        }
                        Ok(Err(e)) => {
                            this.shared_notice = Some(e.to_string().into());
                            cx.notify();
                        }
                        Err(_) => {
                            this.shared_notice = Some("galata-markets could not be asked.".into());
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            cx.notify();
            return false;
        }
        self.remove_here(market, cx)
    }

    /// Stop watching `market` here. Whether it was watched.
    pub(super) fn remove_here(&mut self, market: &MarketId, cx: &mut Context<Self>) -> bool {
        let Some(list) = &mut self.watchlist else {
            return false;
        };
        let removed = list.remove(market);
        if removed {
            // Removing the selected market selects its neighbour.
            self.feed.select(list.selected().cloned());
            self.feed.unwatch(market.clone());
            self.save(cx);
        }
        cx.notify();
        removed
    }

    pub(super) fn set_period(&mut self, period: MarketPeriod, cx: &mut Context<Self>) {
        self.period = period;
        self.feed.set_period(period);
        // Change and volatility are now another period's: order by them at once.
        self.reorder = true;
        cx.notify();
    }

    pub(super) fn set_sort(&mut self, sort: SortBy, cx: &mut Context<Self>) {
        self.sort = sort;
        self.reorder = true;
        cx.notify();
    }

    pub(super) fn set_colour(&mut self, colour: ColourBy, cx: &mut Context<Self>) {
        self.colour = colour;
        cx.notify();
    }

    pub(super) fn refresh_listing(&mut self, cx: &mut Context<Self>) {
        self.feed.refresh_listing();
        cx.notify();
    }

    /// The order to draw `tiles` in, as positions into them; they are in
    /// watchlist order.
    ///
    /// A sort by a moving figure is settled: worked out again only every few
    /// seconds, or at once when the sort, the period or the set of markets
    /// changes.
    pub(super) fn settled_order(&mut self, tiles: &[Tile]) -> Vec<usize> {
        let same_markets =
            self.order.len() == tiles.len() && tiles.iter().all(|t| self.order.contains(&t.market));
        let due = self.ordered_at.is_none_or(|at| at.elapsed() >= SETTLE);
        if self.reorder || !same_markets || !self.sort.moves() || due {
            self.order = sort::order(tiles, self.sort)
                .into_iter()
                .map(|i| tiles[i].market.clone())
                .collect();
            self.ordered_at = Some(Instant::now());
            self.reorder = false;
        }
        self.order
            .iter()
            .filter_map(|market| tiles.iter().position(|t| &t.market == market))
            .collect()
    }

    /// Every watched market's tile, in watchlist order: one the feed has not
    /// reported yet is all placeholders. `None` until the list is decided.
    pub(super) fn watched_tiles(&self) -> Option<Vec<Tile>> {
        let list = self.watchlist.as_ref()?;
        Some(
            list.markets()
                .iter()
                .map(|market| self.tile_of(market))
                .collect(),
        )
    }

    /// The periods offered: every one, but through galata-markets not the
    /// one built from a candle its tape does not have.
    pub(super) fn periods(&self) -> Vec<MarketPeriod> {
        MarketPeriod::ALL
            .into_iter()
            .filter(|p| {
                !self.through_markets || p.interval() != galata_desk_core::market::Interval::D3
            })
            .collect()
    }

    /// What a tile says of a market that cannot be shown.
    pub(super) fn unavailable_says(&self) -> &'static str {
        if self.through_markets {
            "Not captured"
        } else {
            "Unavailable"
        }
    }

    /// What the feed last reported for `market`, or a blank tile.
    pub(super) fn tile_of(&self, market: &MarketId) -> Tile {
        self.snapshot
            .tiles
            .iter()
            .find(|t| &t.market == market)
            .cloned()
            .unwrap_or(Tile {
                stale_secs: None,
                market: market.clone(),
                live: None,
                stats: None,
                max_leverage: None,
                unavailable: false,
            })
    }

    /// The last price of `market`, while the feed has one.
    #[cfg(feature = "shot")]
    pub(super) fn last_price(&self, market: &MarketId) -> Option<Decimal> {
        self.snapshot
            .tiles
            .iter()
            .find(|t| &t.market == market)
            .and_then(|t| t.live.as_ref())
            .map(|l| l.last)
    }

    /// The account's positions and per-market PNL, for the tiles.
    pub(super) fn account(&self, cx: &App) -> Account {
        let portfolio = self.portfolio.read(cx);
        let positions = portfolio.positions().map(<[PositionRow]>::to_vec);
        let walked = portfolio.fills().filter(|f| f.walked);
        let now_ms = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        Account {
            pnl: match (walked, &positions) {
                (Some(fills), Some(positions)) => Some(pnl::market_pnl(fills, positions, now_ms)),
                _ => None,
            },
            reaches_from: walked.and_then(|f| f.reaches_from()),
            positions,
        }
    }

    /// Whether the feed has failed to connect for long enough to say so.
    pub(super) fn unreachable(&self) -> bool {
        self.snapshot.connection == Connection::Connecting && self.opened_at.elapsed() >= PATIENCE
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// A request's answer, as the add action shows it.
fn fetched<T>(answer: Result<Result<T, shared::SharedError>, tokio::task::JoinError>) -> Fetch<T> {
    match answer {
        Ok(Ok(value)) => Fetch::Ready(value),
        Ok(Err(e)) => Fetch::Failed(e.to_string()),
        Err(_) => Fetch::Failed("galata-markets could not be asked.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(coin: &str, period: MarketPeriod) -> ChartKey {
        ChartKey {
            market: MarketId::new(coin),
            period,
        }
    }

    #[test]
    fn two_holds_of_one_chart_start_it_once_and_stop_it_with_the_last() {
        let mut holds = ChartHolds::default();
        let btc = key("BTC", MarketPeriod::Day);
        assert!(holds.acquire(btc.clone()), "the first starts it");
        assert!(!holds.acquire(btc.clone()), "the second shares it");
        assert_eq!(holds.keys(), std::slice::from_ref(&btc));
        assert!(!holds.release(&btc), "one panel still shows it");
        assert!(holds.release(&btc), "the last one stops it");
        assert!(holds.keys().is_empty());
        assert!(!holds.release(&btc), "a stray release changes nothing");
    }

    #[test]
    fn another_period_or_market_is_another_chart() {
        let mut holds = ChartHolds::default();
        assert!(holds.acquire(key("BTC", MarketPeriod::Day)));
        assert!(holds.acquire(key("BTC", MarketPeriod::Week)));
        assert!(holds.acquire(key("ETH", MarketPeriod::Day)));
        assert_eq!(holds.keys().len(), 3);
    }
}
