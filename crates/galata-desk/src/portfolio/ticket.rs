//! The order ticket: the one place the app opens or adds to a position.
//!
//! Opened from the Markets panel's Buy and Sell buttons, drawn by the
//! Portfolio's dialog layer over whichever section is showing, and sent
//! through the same `Trading` and shared action state as every other action.
//! Its checks are `rules::check_order`; the figures it shows come from the
//! venue (`activeAssetData`, the mid) wherever the venue has them.

use galata_desk_core::market::{MarketId, PERPS_VENUE};
use galata_desk_core::markets::hand::{self, Answered, HandOrder, Placed};
use galata_desk_core::markets::{TicketAccount, ticket_accounts};
use galata_desk_core::store::QuickSizes;
use galata_desk_core::trade::assets::Asset;
use galata_desk_core::trade::rules::{
    self, CheckedOrder, MARKET_SLIPPAGE_PCT, OrderContext, OrderInput, OrderPrice, Rule, SizeUnit,
};
use galata_desk_core::trade::{Answer, NewOrder, Outcome, Pricing, Unavailable};
use galata_desk_core::venue::{ActiveAsset, MarginMode};
use std::rc::Rc;

use gpui_kit::component::Disableable;
use gpui_kit::component::button::ButtonCustomVariant;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, ElementId, Subscription};

use super::orders::{
    Acting, Doing, Report, explain, facts, field, message_line, mono, network_badge, note, refused,
    signer, unsent,
};
use super::strategies::OPENING;
use super::*;

/// Something the ticket asks the venue for when it opens.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Fetch<T> {
    Loading,
    Got(T),
    Failed(String),
}

impl<T> Fetch<T> {
    fn got(&self) -> Option<&T> {
        match self {
            Fetch::Got(value) => Some(value),
            _ => None,
        }
    }
}

pub(super) struct Ticket {
    /// The venue of the market shown: the ticket's venue.
    venue: String,
    /// The account chosen in this ticket; until one is, the one remembered
    /// for the venue, or the first that takes orders by hand.
    account: Option<String>,
    market: MarketId,
    buy: bool,
    /// At market; otherwise a resting limit order.
    at_market: bool,
    unit: SizeUnit,
    reduce_only: bool,
    with_tpsl: bool,
    size: Entity<InputState>,
    price: Entity<InputState>,
    take_profit: Entity<InputState>,
    stop_loss: Entity<InputState>,
    /// A paper order's strategy: empty is the venue's name (`paper-desk`).
    strategy: Entity<InputState>,
    asset: Fetch<Asset>,
    active: Fetch<ActiveAsset>,
    mid: Fetch<Decimal>,
    /// Confirmed: the ticket now shows the venue's answer.
    sent: bool,
    _typing: Vec<Subscription>,
}

impl Ticket {
    fn unit_word(&self) -> String {
        match self.unit {
            SizeUnit::Usd => "USD".into(),
            SizeUnit::Coin => self.market.ticker().to_string(),
        }
    }

    fn label(&self) -> String {
        if self.market.dex().is_empty() {
            self.market.ticker().to_string()
        } else {
            format!("{} ({})", self.market.ticker(), self.market.dex())
        }
    }
}

/// What places an order through galata-markets and reads its outcome.
pub type Placer =
    Rc<dyn Fn(HandOrder) -> std::pin::Pin<Box<dyn std::future::Future<Output = Answered>>>>;

/// A venue's accounts as the ticket lists them, and the one it trades from.
type Listed = (Vec<TicketAccount>, Option<String>);

/// An account as a test reads it off the ticket: alias, why it cannot be
/// chosen, and whether it is the one traded from.
#[cfg(test)]
pub type ListedForTest = (String, Option<String>, bool);

/// One Quick button as the ticket draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickButton {
    /// Whole US dollars.
    pub amount: u64,
    /// The size in USD is this amount.
    pub marked: bool,
    /// Within what the venue says can be traded on this side, or not known
    /// yet.
    pub usable: bool,
}

impl QuickButton {
    /// Its name for assistive technology.
    pub fn name(&self) -> String {
        let label = QuickSizes::label(self.amount);
        if self.usable {
            format!("Size {label}")
        } else {
            format!("Size {label}, more than this account can trade")
        }
    }
}

/// A small muted word that names a row of buttons.
fn small_caption(text: &'static str) -> gpui_kit::Div {
    div()
        .mr(px(2.))
        .text_size(px(11.5))
        .text_color(Palette::muted())
        .child(text)
}

/// What the ticket's form comes to: a sendable order, or what to fix (and
/// whether that is a problem rather than something still loading).
pub(super) type TicketCheck = Result<(CheckedOrder, Pricing), (String, bool)>;

impl Portfolio {
    /// Open the order ticket for `market`, set to buy or sell.
    pub fn open_ticket(
        &mut self,
        market: MarketId,
        buy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_ticket(PERPS_VENUE.to_string(), market, buy, true, window, cx);
    }

    /// The same, for a market of `venue`. Markets shows one venue's markets
    /// today, so only the tests open a ticket on another.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn open_ticket_on(
        &mut self,
        venue: &str,
        market: MarketId,
        buy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_ticket(venue.to_string(), market, buy, true, window, cx);
    }

    fn start_ticket(
        &mut self,
        venue: String,
        market: MarketId,
        buy: bool,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.actions.pending.is_some() {
            return;
        }
        let mut typing = Vec::new();
        let mut input = |value: &str, window: &mut Window, cx: &mut Context<Self>| {
            let input = cx.new(|cx| InputState::new(window, cx));
            input.update(cx, |input, cx| {
                input.set_value(value.to_string(), window, cx)
            });
            // Typing redraws the form: its checks are made as it is drawn.
            typing.push(cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
            input
        };
        let size = input("", window, cx);
        let price = input("", window, cx);
        let take_profit = input("", window, cx);
        let stop_loss = input("", window, cx);
        let strategy = input("", window, cx);
        let ticket = Ticket {
            venue,
            account: None,
            market: market.clone(),
            buy,
            at_market: true,
            unit: SizeUnit::Usd,
            reduce_only: false,
            with_tpsl: false,
            size,
            price,
            take_profit,
            stop_loss,
            strategy,
            asset: Fetch::Loading,
            active: Fetch::Loading,
            mid: Fetch::Loading,
            sent: false,
            _typing: typing,
        };
        // A result from an earlier action is not this ticket's.
        self.actions.report = None;
        self.actions.ticket = Some(Box::new(ticket));
        if !focus {
            // Filled in by a linked panel: the keyboard stays where it is.
        } else if self.actions.ticket_docked {
            // The panel holds it: keys go to its size field.
            self.focus_ticket(window, cx);
        } else {
            // Over the screen, keys go to the dialog: Escape backs out.
            window.focus(&self.actions.focus, cx);
        }
        self.fetch_ticket_facts(market, cx);
        self.read_exec_accounts(cx);
        cx.notify();
    }

    /// Read the environment's accounts again: which take orders by hand
    /// changes with a halt. The headless tests hand them in.
    fn read_exec_accounts(&mut self, cx: &mut Context<Self>) {
        #[cfg(not(test))]
        if let Some(client) = self.actions.exec_client.clone() {
            let runtime = Core::get(cx).runtime.clone();
            self.actions.exec_read = Some(cx.spawn(async move |this, cx| {
                let read = runtime
                    .spawn(async move {
                        let accounts = client.exec_accounts().await?;
                        // Whose each strategy is: an algo's is never offered
                        // or placed under. Not read is not "none": the
                        // execution service still refuses an algo's.
                        let held = client
                            .algos()
                            .await
                            .map(|algos| {
                                algos
                                    .into_iter()
                                    .map(|a| (a.strategy, a.name))
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        let mut strategies = std::collections::HashMap::new();
                        for account in accounts.iter().filter(|a| a.takes_hand_orders().is_ok()) {
                            if let Ok(names) =
                                client.strategy_names(&account.venue, &account.alias).await
                            {
                                strategies
                                    .insert((account.venue.clone(), account.alias.clone()), names);
                            }
                        }
                        Ok::<_, galata_desk_core::markets::MarketsError>((
                            accounts, held, strategies,
                        ))
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.actions.exec = Some(match read {
                        Ok(Ok((accounts, held, strategies))) => {
                            this.actions.algo_strategies = held;
                            this.actions.account_strategies = strategies;
                            Ok(accounts)
                        }
                        Ok(Err(e)) => Err(e.to_string().trim_end_matches('.').to_string()),
                        Err(_) => Err("the read was interrupted".into()),
                    });
                    cx.notify();
                });
            }));
        }
        #[cfg(test)]
        let _ = (&self.actions.exec_client, &self.actions.exec_read, &cx);
    }

    /// The accounts the ticket lists on its venue and the one it trades
    /// from, once they are read.
    fn ticket_accounts(&self, t: &Ticket, cx: &App) -> Option<Result<Listed, String>> {
        let read = self.actions.exec.as_ref()?;
        Some(read.clone().map(|all| {
            let remembered = t
                .account
                .clone()
                .or_else(|| Core::get(cx).store.ticket_account(&t.venue));
            ticket_accounts(&all, &t.venue, remembered.as_deref())
        }))
    }

    /// Why the ticket cannot send for want of an account, and whether that
    /// is a problem rather than something still loading. `None` where it
    /// has one, or where this portfolio's orders do not go through
    /// galata-markets.
    fn ticket_account_problem(&self, t: &Ticket, cx: &App) -> Option<(String, bool)> {
        if !self.actions.through {
            return None;
        }
        if self.actions.not_answering {
            return Some(("The environment is not answering.".into(), true));
        }
        match self.ticket_accounts(t, cx) {
            None => Some(("Reading the accounts\u{2026}".into(), false)),
            Some(Err(why)) => Some((format!("The accounts could not be read: {why}."), true)),
            Some(Ok((listed, None))) => {
                // The account the ticket would have traded from, where it
                // is the one that cannot be: the one remembered, or the
                // venue's only one.
                let remembered = t
                    .account
                    .clone()
                    .or_else(|| Core::get(cx).store.ticket_account(&t.venue));
                let refused = listed
                    .iter()
                    .find(|a| Some(&a.alias) == remembered.as_ref())
                    .or_else(|| listed.first().filter(|_| listed.len() == 1))
                    .and_then(|a| Some((a.alias.as_str(), a.reason?)));
                Some((
                    match refused {
                        Some((alias, why)) => {
                            format!("{}/{alias} cannot be traded from: {why}", t.venue)
                        }
                        None => format!(
                            "No account on {} takes this login\u{2019}s orders by hand.",
                            t.venue
                        ),
                    },
                    true,
                ))
            }
            Some(Ok((_, Some(_)))) => None,
        }
    }

    /// The account the ticket trades from, once the accounts are read and
    /// one takes orders by hand.
    fn ticket_account(&self, t: &Ticket, cx: &App) -> Option<String> {
        self.ticket_accounts(t, cx)?.ok()?.1
    }

    /// This login's limits on the account the ticket trades from.
    fn ticket_limits(
        &self,
        t: &Ticket,
        cx: &App,
    ) -> Option<galata_desk_core::markets::OrderLimits> {
        let alias = self.ticket_account(t, cx)?;
        self.actions
            .exec
            .as_ref()?
            .as_ref()
            .ok()?
            .iter()
            .find(|a| a.venue == t.venue && a.alias == alias)?
            .limits
            .clone()
    }

    /// The limits as the ticket shows them: the largest order, the largest
    /// holding in one instrument, and how far through the mid a price may
    /// be. A figure not stated is said to be.
    fn ticket_limit_words(&self, t: &Ticket, cx: &App) -> Option<[String; 3]> {
        let limits = self.ticket_limits(t, cx)?;
        let usd = |text: &Option<String>| {
            text.as_deref()
                .and_then(|text| text.parse::<Decimal>().ok())
                .map_or("not stated".to_string(), f::usd)
        };
        Some([
            usd(&limits.order_usd),
            usd(&limits.instrument_usd),
            limits
                .price_band_pct
                .as_deref()
                .and_then(|text| text.parse::<Decimal>().ok())
                .map_or("not stated".to_string(), |band| {
                    format!("{}% through the mid", band.normalize())
                }),
        ])
    }

    /// The strategies offered for an order through galata-markets: those
    /// this desk placed under since it started, latest first, then the
    /// chosen account's as galata-markets lists them; never one an algo
    /// holds.
    pub(super) fn through_strategies(&self) -> Vec<String> {
        let mut offered = self.actions.used_strategies.clone();
        if let Some(t) = &self.actions.ticket {
            let alias = t.account.clone().or_else(|| {
                let all = self.actions.exec.as_ref()?.as_ref().ok()?;
                ticket_accounts(all, &t.venue, None).1
            });
            if let Some(names) = alias.and_then(|alias| {
                self.actions
                    .account_strategies
                    .get(&(t.venue.clone(), alias))
            }) {
                for name in names {
                    if !offered.contains(name) {
                        offered.push(name.clone());
                    }
                }
            }
        }
        offered.retain(|name| self.algo_holding(name).is_none() && name != OPENING);
        offered
    }

    /// The algo that holds the strategy `name`, if one does.
    fn algo_holding(&self, name: &str) -> Option<&str> {
        self.actions
            .algo_strategies
            .iter()
            .find(|(strategy, _)| strategy == name)
            .map(|(_, algo)| algo.as_str())
    }

    /// Why the ticket cannot place at all, whatever it holds.
    fn ticket_unavailable(&self) -> Option<Unavailable> {
        if self.actions.through {
            // An environment's orders go through galata-markets: the
            // account list is the guard.
            return (self.actions.placer.is_none() && self.actions.exec_client.is_none())
                .then_some(Unavailable::ReadOnly);
        }
        self.actions.availability.as_ref().err().cloned()
    }

    /// What places the ticket's order through galata-markets.
    fn the_placer(&self, cx: &App) -> Option<Placer> {
        self.actions.placer.clone().or_else(|| {
            let client = self.actions.exec_client.clone()?;
            let runtime = Core::get(cx).runtime.clone();
            Some(Rc::new(move |order: HandOrder| {
                let client = client.clone();
                let placing =
                    runtime.spawn(async move { hand::place(&client, &order, &hand::WAITS).await });
                Box::pin(async move {
                    placing.await.unwrap_or(Answered {
                        placed: Placed::Unknown("the request was interrupted".into()),
                        repeat: false,
                    })
                }) as std::pin::Pin<Box<dyn std::future::Future<Output = Answered>>>
            }) as Placer)
        })
    }

    /// The user confirmed a ticket of an environment: one request to its
    /// galata-markets for the chosen account, under an id of the desk's own.
    fn confirm_through(
        &mut self,
        mut t: Box<Ticket>,
        order: CheckedOrder,
        pricing: Pricing,
        cx: &mut Context<Self>,
    ) {
        let (Some(alias), Some(placer)) = (self.ticket_account(&t, cx), self.the_placer(cx)) else {
            self.actions.ticket = Some(t);
            return;
        };
        let typed = t.strategy.read(cx).value().trim().to_string();
        let price = match pricing {
            Pricing::Market { worst } => worst,
            Pricing::Limit { price } => price,
        };
        let sending = HandOrder {
            venue: t.venue.clone(),
            alias: alias.clone(),
            order: galata_desk_core::markets::exec::NewOrder {
                client_order_id: galata_desk_core::trade::ClientId::fresh().hex(),
                ticker: t.market.ticker().to_string(),
                dex: Some(t.market.dex().to_string()).filter(|dex| !dex.is_empty()),
                side: Some(if t.buy { "buy" } else { "sell" }.to_string()),
                size: Some(rules::wire(order.size)),
                // A market order is sent at its worst price, to fill at once
                // or not at all.
                price: Some(rules::wire(price)),
                time_in_force: Some(if t.at_market { "ioc" } else { "gtc" }.to_string()),
                reduce_only: t.reduce_only,
                strategy: (!typed.is_empty()).then(|| typed.clone()),
                ..Default::default()
            },
        };
        if !typed.is_empty() {
            self.actions.used_strategies.retain(|s| s != &typed);
            self.actions.used_strategies.insert(0, typed);
        }
        // The account an order was last sent from is the one the venue's
        // next ticket starts on.
        let _ = Core::get(cx)
            .store
            .remember_ticket_account(&t.venue, &alias);
        let what = OrderSummary {
            buy: t.buy,
            label: t.label(),
            ticker: t.market.ticker().to_string(),
            size: order.size,
            price: order.price,
            at_market: t.at_market,
        };
        t.sent = true;
        self.actions.ticket = Some(t);
        self.send_for(
            Vec::new(),
            Vec::new(),
            Doing::Placing,
            placer(sending),
            cx,
            move |answered| report_placed(&what, answered),
        );
    }

    /// Read what a ticket of an environment needs from its galata-markets:
    /// the market's size step and its mid. The headless tests hand them in.
    fn fetch_through_facts(&mut self, market: MarketId, cx: &mut Context<Self>) {
        #[cfg(not(test))]
        if let (Some(client), Some(venue)) = (
            self.actions.exec_client.clone(),
            self.actions.ticket.as_ref().map(|t| t.venue.clone()),
        ) {
            let runtime = Core::get(cx).runtime.clone();
            self.actions.ticket_pricing = Some(cx.spawn(async move |this, cx| {
                let (at, ticker) = (venue.clone(), market.ticker().to_string());
                let read = runtime
                    .spawn(async move {
                        let said = |e: galata_desk_core::markets::MarketsError| {
                            e.to_string().trim_end_matches('.').to_string()
                        };
                        let asset = client
                            .instruments(&at)
                            .await
                            .map(|listed| hand::asset(&listed, &ticker))
                            .map_err(said);
                        let mid = hand::mid(&client, &at, &ticker)
                            .await
                            .map_err(|why| why.trim_end_matches('.').to_string());
                        (asset, mid)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let Some(t) = this
                        .actions
                        .ticket
                        .as_mut()
                        .filter(|t| t.market == market && t.venue == venue)
                    else {
                        return;
                    };
                    let (asset, mid) = read.unwrap_or_else(|_| {
                        let why = || "the read was interrupted".to_string();
                        (Err(why()), Err(why()))
                    });
                    t.asset = match asset {
                        Ok(Some(asset)) => Fetch::Got(asset),
                        Ok(None) => Fetch::Failed(
                            "galata-markets states no size step for this market".into(),
                        ),
                        Err(why) => Fetch::Failed(why),
                    };
                    t.mid = match mid {
                        Ok(Some(mid)) => Fetch::Got(mid),
                        Ok(None) => {
                            Fetch::Failed("galata-markets states no price for this market".into())
                        }
                        Err(why) => Fetch::Failed(why),
                    };
                    cx.notify();
                });
            }));
        }
        #[cfg(test)]
        let _ = (&market, &cx);
    }

    /// Trade the ticket's venue from `alias`, and start from it next time.
    fn choose_account(&mut self, alias: String, cx: &mut Context<Self>) {
        let Some(t) = self.ticket_mut() else {
            return;
        };
        let venue = t.venue.clone();
        t.account = Some(alias.clone());
        let _ = Core::get(cx).store.remember_ticket_account(&venue, &alias);
        cx.notify();
    }

    /// The ticket's account list: each account of the venue, the one traded
    /// from marked, and one that cannot be chosen with its reason.
    fn ticket_account_rows(&self, t: &Ticket, cx: &mut Context<Self>) -> AnyElement {
        let caption = div()
            .text_size(px(11.5))
            .text_color(Palette::muted())
            .child(format!("Account on {}", t.venue));
        let rows = v_flex().gap(px(6.)).child(caption);
        let (listed, start) = match self.ticket_accounts(t, cx) {
            Some(Ok(read)) => read,
            _ => {
                let (text, problem) = self.ticket_account_problem(t, cx).unwrap_or_default();
                return rows
                    .child(message_line("ticket-accounts-unread", text, problem))
                    .into_any_element();
            }
        };
        let mut choosable = h_flex().gap_1().flex_wrap();
        let mut refused = Vec::new();
        for (ix, account) in listed.iter().enumerate() {
            match account.reason {
                None => {
                    let alias = account.alias.clone();
                    let button = Button::new(("ticket-account", ix))
                        .small()
                        .label(account.alias.clone());
                    let button = if start.as_deref() == Some(account.alias.as_str()) {
                        button.primary()
                    } else {
                        button.ghost()
                    };
                    choosable = choosable.child(button.disabled(t.sent).on_click(
                        cx.listener(move |this, _, _, cx| this.choose_account(alias.clone(), cx)),
                    ));
                }
                Some(reason) => {
                    let says = format!("{}: {reason}", account.alias);
                    refused.push(
                        div()
                            .id(SharedString::from(format!("ticket-account-refused-{ix}")))
                            .aria_label(says.clone())
                            .text_size(px(12.))
                            .text_color(Palette::muted())
                            .child(says)
                            .test_support(),
                    )
                }
            }
        }
        let rows = rows.child(choosable).children(refused);
        match self.ticket_account_problem(t, cx) {
            Some((text, _)) => rows.child(
                div()
                    .id("ticket-no-account")
                    .aria_label(text.clone())
                    .text_size(px(12.5))
                    .text_color(Palette::amber_text())
                    .child(text)
                    .test_support(),
            ),
            None => rows,
        }
        .into_any_element()
    }

    /// Buy or Sell pressed on `market`: a docked ticket is filled and
    /// focused; without one, the ticket opens over the screen.
    pub fn trade(
        &mut self,
        market: MarketId,
        buy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.actions.ticket_docked {
            self.fill_ticket(market, buy, window, cx);
        } else {
            self.open_ticket(market, buy, window, cx);
        }
    }

    /// Whether a ticket panel is docked.
    pub fn ticket_is_docked(&self) -> bool {
        self.actions.ticket_docked
    }

    /// Put `market` and the side in the ticket. A docked ticket that is
    /// still being filled in for this market keeps what was typed and only
    /// changes side; anything else starts a new ticket.
    fn fill_ticket(
        &mut self,
        market: MarketId,
        buy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.ticket_mut() {
            Some(t) if t.market == market => {
                t.buy = buy;
                self.focus_ticket(window, cx);
                cx.notify();
            }
            _ => self.open_ticket(market, buy, window, cx),
        }
    }

    /// Show `market` in the docked ticket, as a linked panel asks. What was
    /// typed for another market goes; the side stays. The keyboard is left
    /// where it is.
    pub fn show_ticket_market(
        &mut self,
        market: MarketId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An option is watched here, not traded: the ticket keeps its market.
        if market.is_option() || !self.actions.ticket_docked || self.actions.pending.is_some() {
            return;
        }
        match &self.actions.ticket {
            Some(t) if t.market == market && !t.sent => {}
            other => {
                let buy = other.as_ref().is_none_or(|t| t.buy);
                self.start_ticket(PERPS_VENUE.to_string(), market, buy, false, window, cx);
            }
        }
    }

    /// Put `price` in the docked ticket's limit price field, for `market`,
    /// as typing it would: the ticket becomes a limit order at that price.
    pub fn fill_ticket_limit(
        &mut self,
        market: MarketId,
        price: Decimal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A price picked on an option's chart fills no ticket.
        if market.is_option() || !self.actions.ticket_docked {
            return;
        }
        self.show_ticket_market(market, window, cx);
        let Some(t) = self.ticket_mut() else {
            return;
        };
        t.at_market = false;
        let input = t.price.clone();
        input.update(cx, |i, cx| i.set_value(rules::wire(price), window, cx));
        cx.notify();
    }

    /// Move the keyboard to the ticket's size field.
    pub fn focus_ticket(&self, window: &mut Window, cx: &mut App) {
        if let Some(t) = &self.actions.ticket {
            t.size.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    /// Whether the keyboard is in the ticket's size field.
    #[cfg(test)]
    pub fn ticket_focused(&self, window: &Window, cx: &App) -> bool {
        self.actions.ticket.as_ref().is_some_and(|t| {
            use gpui_kit::Focusable as _;
            t.size.read(cx).focus_handle(cx).is_focused(window)
        })
    }

    /// A ticket panel was made, or closed. While one is on screen the
    /// ticket is drawn there. Counted, since a new layout can make its
    /// ticket panel before the old one's is closed.
    pub fn ticket_panel_added(&mut self, cx: &mut Context<Self>) {
        self.actions.ticket_panels += 1;
        self.redock_ticket(cx);
    }

    pub fn ticket_panel_removed(&mut self, cx: &mut Context<Self>) {
        self.actions.ticket_panels = self.actions.ticket_panels.saturating_sub(1);
        self.redock_ticket(cx);
    }

    /// The workspace, and any ticket panel in it, is on screen, or not.
    pub fn set_ticket_panels_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.actions.ticket_panels_shown = shown;
        self.redock_ticket(cx);
    }

    fn redock_ticket(&mut self, cx: &mut Context<Self>) {
        let docked = self.actions.ticket_panels > 0 && self.actions.ticket_panels_shown;
        self.set_ticket_docked(docked, cx);
    }

    /// Whether a ticket panel is docked, so the ticket is drawn there.
    fn set_ticket_docked(&mut self, docked: bool, cx: &mut Context<Self>) {
        if self.actions.ticket_docked != docked {
            self.actions.ticket_docked = docked;
            // A ticket left over the screen goes with its panel, and the
            // panel does not take over one that was open over the screen.
            self.close_ticket(cx);
        }
    }

    /// Close the ticket. Its form, and anything it was fetching, go with it.
    pub(super) fn close_ticket(&mut self, cx: &mut Context<Self>) {
        if self.actions.ticket.take().is_some() {
            self.actions.ticket_pricing = None;
            cx.notify();
        }
    }

    /// Cancel or Done in the ticket. Over the screen the ticket closes; in a
    /// docked panel it starts again, empty, on the same market and side.
    fn finish_ticket(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let again = self
            .actions
            .ticket
            .as_ref()
            .filter(|_| self.actions.ticket_docked)
            .map(|t| (t.market.clone(), t.buy));
        self.close_ticket(cx);
        if let Some((market, buy)) = again {
            self.open_ticket(market, buy, window, cx);
        }
    }

    /// Place the order the ticket shows. The ticket's button is the
    /// confirmation: it is enabled only while the form checks out.
    fn place_ticket(&mut self, cx: &mut Context<Self>) {
        let can = if self.actions.through {
            self.ticket_unavailable().is_none() && self.actions.pending.is_none()
        } else {
            self.can_act()
        };
        if !can {
            return;
        }
        if let Some(t) = self.actions.ticket.take() {
            self.confirm_ticket(t, cx);
        }
    }

    /// Ask the venue what the ticket needs: the market's number and size
    /// step, what the account can trade in it, and its mid.
    fn fetch_ticket_facts(&mut self, market: MarketId, cx: &mut Context<Self>) {
        if self.actions.through {
            return self.fetch_through_facts(market, cx);
        }
        let trading = self.actions.trading.clone();
        self.actions.ticket_pricing = Some(cx.spawn(async move |this, cx| {
            fn still<'a>(this: &'a mut Portfolio, market: &MarketId) -> Option<&'a mut Ticket> {
                match &mut this.actions.ticket {
                    Some(t) if &t.market == market => Some(t),
                    _ => None,
                }
            }
            let asset = trading
                .market(market.dex().to_string(), market.coin().to_string())
                .await;
            let asset = match asset {
                Ok(Some(asset)) => Fetch::Got(asset),
                Ok(None) => Fetch::Failed("Hyperliquid does not list this market".into()),
                Err(why) => Fetch::Failed(why),
            };
            if this
                .update(cx, |this, cx| {
                    if let Some(t) = still(this, &market) {
                        t.asset = asset;
                        cx.notify();
                    }
                })
                .is_err()
            {
                return;
            }
            let active = match trading.active_asset(market.coin().to_string()).await {
                Ok(active) => Fetch::Got(active),
                Err(why) => Fetch::Failed(why),
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(t) = still(this, &market) {
                    t.active = active;
                    cx.notify();
                }
            });
            let mid = match trading
                .mid(market.dex().to_string(), market.ticker().to_string())
                .await
            {
                Ok(Some(mid)) => Fetch::Got(mid),
                Ok(None) => Fetch::Failed("Hyperliquid lists no price for this market".into()),
                Err(why) => Fetch::Failed(why),
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(t) = still(this, &market) {
                    t.mid = mid;
                    cx.notify();
                }
            });
        }));
    }

    fn retry_ticket(&mut self, cx: &mut Context<Self>) {
        let Some(t) = &mut self.actions.ticket else {
            return;
        };
        t.asset = Fetch::Loading;
        t.active = Fetch::Loading;
        t.mid = Fetch::Loading;
        let market = t.market.clone();
        self.fetch_ticket_facts(market, cx);
        cx.notify();
    }

    fn ticket_mut(&mut self) -> Option<&mut Ticket> {
        match &mut self.actions.ticket {
            Some(t) if !t.sent => Some(t),
            _ => None,
        }
    }

    fn set_ticket(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Ticket)) {
        if let Some(t) = self.ticket_mut() {
            change(t);
            cx.notify();
        }
    }

    /// The account's position in the ticket's market, signed; zero for none.
    /// The position in the ticket's market: through galata-markets, the
    /// one held in the account the ticket trades from.
    fn ticket_position(&self, t: &Ticket, cx: &App) -> Decimal {
        let market = &t.market;
        let account = self
            .actions
            .through
            .then(|| self.ticket_account(t, cx))
            .flatten();
        self.holdings()
            .and_then(|h| {
                h.positions.iter().find(|p| {
                    p.dex == market.dex()
                        && p.market == market.ticker()
                        && (!self.actions.through
                            || p.account.as_ref().is_some_and(|held| {
                                held.venue == t.venue && Some(&held.alias) == account.as_ref()
                            }))
                })
            })
            .map(|p| p.size)
            .unwrap_or_default()
    }

    /// Check the ticket's form as it stands.
    pub(super) fn ticket_check(&self, t: &Ticket, cx: &App) -> TicketCheck {
        if let Some(problem) = self.ticket_account_problem(t, cx) {
            return Err(problem);
        }
        // What the account can trade in the market is the venue's to say;
        // through galata-markets the order is held to this login's limits.
        let through = self.actions.through;
        if through {
            let typed = t.strategy.read(cx).value().trim().to_string();
            if !typed.is_empty() {
                if let Err(why) = super::strategies::strategy_name_ok(&typed) {
                    return Err((why.into(), true));
                }
                if let Some(algo) = self.algo_holding(&typed) {
                    return Err((
                        format!(
                            "The strategy {typed} is the algo {algo}\u{2019}s: an order by hand cannot be placed under it."
                        ),
                        true,
                    ));
                }
            }
        }
        let Some(asset) = t.asset.got().copied() else {
            return Err(match &t.asset {
                Fetch::Failed(why) => (format!("The market could not be read: {why}."), true),
                _ => ("Reading the market\u{2026}".into(), false),
            });
        };
        let worst = match (&t.mid, t.at_market) {
            (Fetch::Got(mid), true) => {
                Some(rules::slippage(*mid, t.buy, &asset, MARKET_SLIPPAGE_PCT))
            }
            (Fetch::Failed(why), true) => {
                return Err((format!("The market price could not be read: {why}."), true));
            }
            (Fetch::Loading, true) => {
                return Err(("Reading the market price\u{2026}".into(), false));
            }
            (_, false) => None,
        };
        if let (Fetch::Failed(why), false) = (&t.active, through) {
            return Err((
                format!("What this account can trade could not be read: {why}."),
                true,
            ));
        }
        let size = t.size.read(cx).value().to_string();
        let price = t.price.read(cx).value().to_string();
        let tp = t.take_profit.read(cx).value().to_string();
        let sl = t.stop_loss.read(cx).value().to_string();
        let input = OrderInput {
            buy: t.buy,
            size: &size,
            unit: t.unit,
            price: match worst {
                Some(worst) => OrderPrice::Market { worst },
                None => OrderPrice::Limit { text: &price },
            },
            reduce_only: t.reduce_only,
            take_profit: t.with_tpsl.then_some(tp.as_str()),
            stop_loss: t.with_tpsl.then_some(sl.as_str()),
        };
        let ctx = OrderContext {
            asset,
            position: self.ticket_position(t, cx),
            max_size: t.active.got().map(|a| a.max_size(t.buy)),
        };
        let checked = rules::check_order(&input, &ctx).map_err(|rule| {
            let unchanged = matches!(rule, Rule::SizeNotNumber) && size.trim().is_empty();
            (rule.to_string(), !unchanged)
        })?;
        if t.active == Fetch::Loading && !through {
            return Err(("Reading what this account can trade\u{2026}".into(), false));
        }
        // This login's limits on the account, said before anything is sent.
        if let Some(limits) = self.ticket_limits(t, cx) {
            let signed = if t.buy { checked.size } else { -checked.size };
            let held = hand::Held {
                buy: t.buy,
                value: checked.value(),
                holding_after: ctx.position + signed,
                price: checked.price,
                mid: t.mid.got().copied(),
                market_pct: t.at_market.then(|| Decimal::from(MARKET_SLIPPAGE_PCT)),
            };
            if let Some(named) = hand::broken(&limits, &held) {
                return Err((named, true));
            }
        }
        let pricing = match worst {
            Some(worst) => Pricing::Market { worst },
            None => Pricing::Limit {
                price: checked.price,
            },
        };
        Ok((checked, pricing))
    }

    /// The Quick buttons for the saved quick sizes, and, while any of them is
    /// more than can be traded on this side, the most that can (in whole
    /// dollars). Until the venue says what the account can trade, every
    /// button is usable and the order's own checks are the guard.
    pub(super) fn ticket_quick(&self, t: &Ticket, cx: &App) -> (Vec<QuickButton>, Option<u64>) {
        let size = t.size.read(cx).value().trim().to_string();
        let typed = (t.unit == SizeUnit::Usd)
            .then(|| size.parse::<Decimal>().ok())
            .flatten();
        let most = t.active.got().map(|active| {
            // The order's price: the worst price at market, the limit price
            // once it is a price, and the mark until then.
            let price = if t.at_market {
                match (&t.mid, t.asset.got()) {
                    (Fetch::Got(mid), Some(asset)) => {
                        Some(rules::slippage(*mid, t.buy, asset, MARKET_SLIPPAGE_PCT))
                    }
                    _ => None,
                }
            } else {
                t.price
                    .read(cx)
                    .value()
                    .trim()
                    .parse::<Decimal>()
                    .ok()
                    .filter(|p| p.is_sign_positive() && !p.is_zero())
            };
            active.max_size(t.buy) * price.unwrap_or(active.mark_px)
        });
        let buttons: Vec<QuickButton> = Core::get(cx)
            .quick_sizes
            .amounts()
            .iter()
            .map(|&amount| QuickButton {
                amount,
                marked: typed == Some(Decimal::from(amount)),
                usable: most.is_none_or(|most| Decimal::from(amount) <= most),
            })
            .collect();
        let most = most
            .filter(|_| buttons.iter().any(|b| !b.usable))
            .map(|most| u64::try_from(most.floor().max(Decimal::ZERO)).unwrap_or(0));
        (buttons, most)
    }

    /// Fill in a quick size: that many US dollars, in USD.
    fn pick_ticket_quick(&mut self, amount: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.ticket_mut() else {
            return;
        };
        t.unit = SizeUnit::Usd;
        let size = t.size.clone();
        size.update(cx, |input, cx| {
            input.set_value(amount.to_string(), window, cx)
        });
        cx.notify();
    }

    /// Fill in a share of the largest size the venue allows on this side.
    fn pick_ticket_share(&mut self, pct: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.ticket_mut() else {
            return;
        };
        let (Some(asset), Some(active)) = (t.asset.got().copied(), t.active.got()) else {
            return;
        };
        let coin = rules::share_of(active.max_size(t.buy), pct, &asset);
        let text = match t.unit {
            SizeUnit::Coin => rules::wire(coin),
            SizeUnit::Usd => {
                let price = match (&t.mid, t.at_market) {
                    (Fetch::Got(mid), _) => *mid,
                    _ => active.mark_px,
                };
                // Whole dollars, down, so the coin size it makes stays within
                // the share.
                rules::wire((coin * price).floor())
            }
        };
        let size = t.size.clone();
        size.update(cx, |input, cx| input.set_value(text, window, cx));
        cx.notify();
    }

    fn use_ticket_mid(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.ticket_mut() else {
            return;
        };
        if let Fetch::Got(mid) = t.mid {
            let price = t.price.clone();
            price.update(cx, |input, cx| {
                input.set_value(rules::wire(mid), window, cx)
            });
            cx.notify();
        }
    }

    /// The user confirmed the ticket: send what it shows.
    pub(super) fn confirm_ticket(&mut self, mut t: Box<Ticket>, cx: &mut Context<Self>) {
        let checked = self.ticket_check(&t, cx);
        let (Ok((order, pricing)), Some(asset)) = (checked, t.asset.got().copied()) else {
            // The button is disabled while the form is not valid.
            self.actions.ticket = Some(t);
            return;
        };
        if self.actions.through {
            return self.confirm_through(t, order, pricing, cx);
        }
        // A real order's strategy must be one galata-markets would store:
        // said before anything is sent.
        if self.paper.is_none() && self.linked_account().is_some() {
            let typed = t.strategy.read(cx).value().trim().to_string();
            if !typed.is_empty()
                && let Err(why) = super::strategies::strategy_name_ok(&typed)
            {
                self.actions.report = Some(Report {
                    text: why.into(),
                    more: None,
                    problem: true,
                });
                self.actions.ticket = Some(t);
                cx.notify();
                return;
            }
        }
        let new_order = NewOrder {
            asset,
            buy: t.buy,
            size: order.size,
            pricing,
            reduce_only: t.reduce_only,
            take_profit: order.take_profit,
            stop_loss: order.stop_loss,
            client_id: galata_desk_core::trade::ClientId::fresh(),
        };
        // A paper order carries its strategy (`paper-desk`); the account
        // remembers it to offer again.
        if let Some(paper) = &mut self.paper {
            let typed = t.strategy.read(cx).value().trim().to_string();
            paper.trader.set_strategy(Some(typed.clone()));
            if !typed.is_empty() {
                paper.used.retain(|s| s != &typed);
                paper.used.insert(0, typed);
            }
        }
        // A real order's strategy is stored under its client id first, then
        // the order is sent whatever came of that (`order-actions`).
        let store = self.store_for(&new_order, &t, cx);
        self.ticket_store = store.as_ref().map(|(stored, _)| stored.clone());
        let trading = self.actions.trading.clone();
        let reply: std::pin::Pin<Box<dyn std::future::Future<Output = _>>> = match store {
            Some((stored, storing)) => Box::pin(async move {
                let outcome = storing.await;
                *stored.outcome.borrow_mut() = Some(outcome);
                trading.place(new_order).await
            }),
            None => trading.place(new_order),
        };
        let what = OrderSummary {
            buy: t.buy,
            label: t.label(),
            ticker: t.market.ticker().to_string(),
            size: order.size,
            price: order.price,
            at_market: t.at_market,
        };
        t.sent = true;
        self.actions.ticket = Some(t);
        self.send_for(
            Vec::new(),
            vec![asset.number],
            Doing::Placing,
            reply,
            cx,
            move |answer| report_order(&what, answer),
        );
    }

    /// The galata account the connected wallet is linked to, for a real
    /// order's strategy (`strategy-account-link`).
    pub fn linked_account(&self) -> Option<galata_desk_core::store::GalataAccount> {
        self.real.as_ref()?.linked.clone()
    }

    fn the_storer(&self, cx: &App) -> Option<super::strategies::Storer> {
        let real = self.real.as_ref()?;
        real.storer.clone().or_else(|| {
            real.client
                .clone()
                .map(|c| super::strategies::storer(c, Core::get(cx).runtime.clone()))
        })
    }

    /// What a real order's strategy is stored as before it is sent, and the
    /// storing: `None` for a paper order, an unlinked wallet, or the venue's
    /// name.
    #[allow(clippy::type_complexity)]
    fn store_for(
        &self,
        order: &NewOrder,
        t: &Ticket,
        cx: &App,
    ) -> Option<(
        Stored,
        std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>>>>,
    )> {
        if self.paper.is_some() {
            return None;
        }
        let account = self.linked_account()?;
        let typed = t.strategy.read(cx).value().trim().to_string();
        if typed.is_empty() {
            return None;
        }
        let storer = self.the_storer(cx)?;
        let stored = Stored {
            account: account.clone(),
            client_id: order.client_id.hex(),
            strategy: typed.clone(),
            outcome: Default::default(),
        };
        let storing = storer(account, stored.client_id.clone(), typed);
        Some((stored, storing))
    }

    /// Store the last real order's strategy again, after it failed.
    pub fn store_strategy_again(&mut self, cx: &mut Context<Self>) {
        let (Some(stored), Some(storer)) = (self.ticket_store.clone(), self.the_storer(cx)) else {
            return;
        };
        *stored.outcome.borrow_mut() = None;
        let storing = storer(
            stored.account.clone(),
            stored.client_id.clone(),
            stored.strategy.clone(),
        );
        cx.notify();
        self.drill_store_task = Some(cx.spawn(async move |this, cx| {
            let outcome = storing.await;
            *stored.outcome.borrow_mut() = Some(outcome);
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
    }

    /// The ticket, over the screen.
    /// The ticket over the screen, unless a panel holds it or a
    /// confirmation is showing.
    pub(super) fn ticket_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.actions.ticket_docked || self.actions.dialog.is_some() {
            return None;
        }
        let t = self.actions.ticket.as_ref()?;
        let (title, body, buttons) = self.ticket_parts(t, cx);
        Some(self.dialog_frame("ticket-dialog", title, body, buttons, cx))
    }

    /// The ticket in its docked panel, if it is open and docked.
    pub fn ticket_inline(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.actions.ticket_docked {
            return None;
        }
        let t = self.actions.ticket.as_ref()?;
        let (title, body, buttons) = self.ticket_parts(t, cx);
        Some(
            v_flex()
                .id("ticket-inline")
                .size_full()
                .gap_3()
                .p_3()
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(body)
                .child(buttons)
                .test_support()
                .into_any_element(),
        )
    }

    /// The ticket's title, form and buttons, wherever it is drawn.
    fn ticket_parts(&self, t: &Ticket, cx: &mut Context<Self>) -> (String, AnyElement, AnyElement) {
        let network = Core::get(cx).network;
        let ticker = t.market.ticker().to_string();
        let checked = self.ticket_check(t, cx);
        let unavailable = self.ticket_unavailable();
        let through = self.actions.through;
        let position = self.ticket_position(t, cx);
        let side_button =
            |id: &'static str, label: &'static str, on: bool, cx: &mut Context<Self>| {
                let buy = id == "ticket-buy";
                let button = Button::new(id).label(label).flex_1();
                // Buy in the gain colour and Sell in the loss colour, as on
                // the panel that opened the ticket.
                let button = if on {
                    let ground = if buy {
                        Palette::gain()
                    } else {
                        Palette::loss()
                    };
                    button.custom(
                        ButtonCustomVariant::new(cx)
                            .color(ground)
                            .foreground(ground)
                            .hover(ground.opacity(0.3))
                            .active(ground.opacity(0.4)),
                    )
                } else {
                    button.outline()
                };
                button.disabled(t.sent).on_click(
                    cx.listener(move |this, _, _, cx| this.set_ticket(cx, |t| t.buy = buy)),
                )
            };
        let mode_button = |id: &'static str,
                           label: &'static str,
                           on: bool,
                           cx: &mut Context<Self>| {
            let button = Button::new(id).small().label(label);
            let button = if on { button.primary() } else { button.ghost() };
            let market = id == "ticket-market";
            button.disabled(t.sent).on_click(
                cx.listener(move |this, _, _, cx| this.set_ticket(cx, |t| t.at_market = market)),
            )
        };
        let unit_button = |unit: SizeUnit, label: String, cx: &mut Context<Self>| {
            let id = match unit {
                SizeUnit::Usd => "ticket-unit-usd",
                SizeUnit::Coin => "ticket-unit-coin",
            };
            let button = Button::new(id).small().label(label);
            let button = if t.unit == unit {
                button.primary()
            } else {
                button.ghost()
            };
            button
                .on_click(cx.listener(move |this, _, _, cx| this.set_ticket(cx, |t| t.unit = unit)))
        };

        let leverage = match &t.active {
            Fetch::Got(a) => format!(
                "{}x {}",
                a.leverage.value,
                match a.leverage.mode {
                    MarginMode::Cross => "Cross",
                    MarginMode::Isolated => "Isolated",
                }
            ),
            Fetch::Loading => "\u{2026}".into(),
            Fetch::Failed(_) => "\u{2014}".into(),
        };
        let available = match &t.active {
            Fetch::Got(a) => format!("{} USDC", f::amount(a.available(t.buy).round_dp(2))),
            Fetch::Loading => "\u{2026}".into(),
            Fetch::Failed(_) => "\u{2014}".into(),
        };
        let position_text = if position.is_zero() {
            "None".to_string()
        } else {
            f::size(position, &ticker)
        };

        let (order_value, margin, fee, coin_size) = match &checked {
            Ok((order, _)) => {
                let value = order.value();
                let lev = t
                    .active
                    .got()
                    .map(|a| Decimal::from(a.leverage.value.max(1)))
                    .unwrap_or(Decimal::ONE);
                let rate = self.overview().map(|o| {
                    if t.at_market {
                        o.fees.user_cross_rate
                    } else {
                        o.fees.user_add_rate
                    }
                });
                (
                    f::usd(value),
                    if t.reduce_only {
                        "\u{2014}".to_string()
                    } else {
                        f::usd(value / lev)
                    },
                    rate.map(|r| f::usd(value * r))
                        .unwrap_or_else(|| "\u{2014}".into()),
                    Some(order.size),
                )
            }
            Err(_) => (
                "\u{2014}".into(),
                "\u{2014}".into(),
                "\u{2014}".into(),
                None,
            ),
        };

        let (quick, most) = self.ticket_quick(t, cx);
        let verb = if t.buy { "Buy" } else { "Sell" };
        let (message, problem) = match (&unavailable, &checked) {
            (Some(why), _) => (explain(why, Acting::Placing).0, true),
            (None, Ok((order, pricing))) => (
                format!(
                    "Sends: {verb} {} {ticker} {}{}{} on {}.",
                    rules::wire(order.size),
                    match pricing {
                        Pricing::Market { worst } =>
                            format!("at market, no worse than {}", rules::wire(*worst)),
                        Pricing::Limit { price } =>
                            format!("at {}, resting until it fills", rules::wire(*price)),
                    },
                    if t.reduce_only { ", reduce-only" } else { "" },
                    match (order.take_profit, order.stop_loss) {
                        (Some(tp), Some(sl)) => format!(
                            ", with a take-profit at {} and a stop-loss at {}",
                            rules::wire(tp),
                            rules::wire(sl)
                        ),
                        (Some(tp), None) => format!(", with a take-profit at {}", rules::wire(tp)),
                        (None, Some(sl)) => format!(", with a stop-loss at {}", rules::wire(sl)),
                        (None, None) => String::new(),
                    },
                    network.label()
                ),
                false,
            ),
            (None, Err((text, problem))) => (text.clone(), *problem),
        };

        // After confirming: the venue's answer, in place of the form's line.
        let pending = t.sent && self.actions.pending.is_some();
        let outcome = t.sent.then_some(self.actions.report.as_ref()).flatten();

        let estimate = |text: String| -> String {
            match (
                &checked,
                rules::limit_close_price(
                    &text,
                    &t.asset.got().copied().unwrap_or(Asset {
                        number: 0,
                        sz_decimals: 0,
                        spot: false,
                    }),
                ),
            ) {
                (Ok((order, _)), Ok(at)) => {
                    let signed = if t.buy { order.size } else { -order.size };
                    format!(
                        "about {}",
                        f::usd_signed(rules::result_at(signed, order.price, at).round_dp(2))
                    )
                }
                _ => "\u{2014}".into(),
            }
        };

        let mut body = v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(side_button("ticket-buy", "Buy / Long", t.buy, cx))
                    .child(side_button("ticket-sell", "Sell / Short", !t.buy, cx)),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(mode_button("ticket-market", "Market", t.at_market, cx))
                    .child(mode_button("ticket-limit", "Limit", !t.at_market, cx)),
            )
            .children(
                self.actions
                    .through
                    .then(|| self.ticket_account_rows(t, cx)),
            )
            .children(self.ticket_limit_words(t, cx).map(|[order, holding, band]| {
                let says = format!(
                    "This login\u{2019}s limits: order {order}, holding in one instrument {holding}, price {band}"
                );
                div()
                    .id("ticket-limits")
                    .aria_label(says)
                    .child(facts(vec![
                        ("Order limit", mono(order)),
                        ("Holding limit", mono(holding)),
                        ("Price band", mono(band)),
                    ]))
                    .test_support()
            }))
            .child(facts(if through {
                // What the account can trade and its leverage are the
                // venue's to say; the order is held to this login's limits.
                vec![("Position", mono(position_text))]
            } else {
                vec![
                    ("Available", mono(available)),
                    ("Position", mono(position_text)),
                    ("Leverage", mono(leverage)),
                ]
            }));
        if t.at_market {
            let worst = match (&t.mid, t.asset.got()) {
                (Fetch::Got(mid), Some(asset)) => format!(
                    "{} (5% from mid {})",
                    rules::wire(rules::slippage(*mid, t.buy, asset, MARKET_SLIPPAGE_PCT)),
                    rules::wire(*mid)
                ),
                (Fetch::Failed(_), _) => "\u{2014}".into(),
                _ => "\u{2026}".into(),
            };
            body = body.child(facts(vec![("Worst price", mono(worst))]));
        } else {
            body = body.child(
                h_flex()
                    .gap_2()
                    .items_end()
                    .child(div().flex_1().child(field("Price (USDC)".into(), &t.price)))
                    .child(
                        Button::new("ticket-mid")
                            .small()
                            .outline()
                            .label("Mid")
                            .disabled(t.mid.got().is_none())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.use_ticket_mid(window, cx)),
                            ),
                    ),
            );
        }
        body = body
            .child(
                h_flex()
                    .gap_2()
                    .items_end()
                    .child(
                        div()
                            .flex_1()
                            .child(field(format!("Size ({})", t.unit_word()), &t.size)),
                    )
                    .child(unit_button(SizeUnit::Usd, "USD".into(), cx))
                    .child(unit_button(SizeUnit::Coin, ticker.clone(), cx)),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(small_caption("Quick"))
                    .children(quick.into_iter().map(|q| {
                        let amount = q.amount;
                        let button =
                            Button::new(ElementId::NamedInteger("ticket-quick".into(), amount))
                                .small()
                                .font_family(MONO)
                                .label(QuickSizes::label(amount))
                                .accessibility_label(q.name());
                        let button = if q.marked {
                            button.primary()
                        } else {
                            button.outline()
                        };
                        button.disabled(!q.usable || t.sent).on_click(cx.listener(
                            move |this, _, window, cx| this.pick_ticket_quick(amount, window, cx),
                        ))
                    }))
                    .child(div().w(px(1.)).h(px(18.)).mx_1().bg(Palette::line()))
                    .child(small_caption("Of max"))
                    .children([25u32, 50, 75, 100].map(|pct| {
                        Button::new(ElementId::NamedInteger(
                            "ticket-share".into(),
                            u64::from(pct),
                        ))
                        .small()
                        .outline()
                        .label(format!("{pct}%"))
                        .disabled(t.active.got().is_none() || t.asset.got().is_none())
                        .on_click(cx.listener(
                            move |this, _, window, cx| this.pick_ticket_share(pct, window, cx),
                        ))
                    })),
            )
            .when(
                most.is_some() || (coin_size.is_some() && t.unit == SizeUnit::Usd),
                |d| {
                    d.child(
                        h_flex()
                            .text_size(px(12.5))
                            .children(most.map(|most| {
                                let text = format!(
                                    "You can trade up to {} on this side.",
                                    QuickSizes::label(most)
                                );
                                div()
                                    .id("ticket-quick-most")
                                    .aria_label(text.clone())
                                    .text_color(Palette::amber_text())
                                    .child(text)
                            }))
                            .child(div().flex_1())
                            .children(coin_size.filter(|_| t.unit == SizeUnit::Usd).map(|size| {
                                div()
                                    .font_family(MONO)
                                    .text_color(Palette::muted())
                                    .child(format!("= {} {ticker}", rules::wire(size)))
                            })),
                    )
                },
            )
            .child(
                h_flex()
                    .gap_4()
                    .child(
                        Checkbox::new("ticket-reduce")
                            .label("Reduce only")
                            .checked(t.reduce_only)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                let on = *on;
                                this.set_ticket(cx, |t| t.reduce_only = on)
                            })),
                    )
                    // A paper order takes no take-profit or stop-loss. An
                    // order through galata-markets takes them once its
                    // protective orders are built.
                    .when(self.paper.is_none() && !through, |d| {
                        d.child(
                            Checkbox::new("ticket-tpsl")
                                .label("Take-profit / Stop-loss")
                                .checked(t.with_tpsl)
                                .on_click(cx.listener(|this, on: &bool, _, cx| {
                                    let on = *on;
                                    this.set_ticket(cx, |t| t.with_tpsl = on)
                                })),
                        )
                    }),
            );
        // A paper order names its strategy: empty is the venue's name, and
        // every strategy the account has used is offered, this desk's latest
        // first (`strategy-desk-view`).
        if self.paper.is_none() && self.real.is_some() && self.linked_account().is_none() {
            body = body.child(message_line(
                "ticket-strategy-unlinked",
                "This wallet is not linked to a galata account: the order is placed under hyperliquid. Link it in Settings."
                    .into(),
                false,
            ));
        }
        if self.paper.is_some() || self.linked_account().is_some() || through {
            let used = self.offered_strategies();
            let venue_name = if through {
                t.venue.as_str()
            } else {
                "hyperliquid"
            };
            body = body.child(field("Strategy".into(), &t.strategy)).child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .text_size(px(12.5))
                    .child(
                        div()
                            .id("ticket-strategy-default")
                            .text_color(Palette::muted())
                            .child(format!("Empty is the venue's name: {venue_name}."))
                            .test_support(),
                    )
                    .children(used.into_iter().enumerate().map(|(i, name)| {
                        let chosen = name.clone();
                        Button::new(("ticket-strategy-used", i))
                            .xsmall()
                            .ghost()
                            .label(name)
                            .disabled(t.sent)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let chosen = chosen.clone();
                                if let Some(t) = &this.actions.ticket {
                                    t.strategy.update(cx, |input, cx| {
                                        input.set_value(chosen, window, cx)
                                    });
                                }
                            }))
                    })),
            );
        }
        if t.with_tpsl {
            let tp_text = t.take_profit.read(cx).value().to_string();
            let sl_text = t.stop_loss.read(cx).value().to_string();
            body = body
                .child(
                    h_flex()
                        .gap_3()
                        .child(field("Take-profit price".into(), &t.take_profit))
                        .child(field("Stop-loss price".into(), &t.stop_loss)),
                )
                .child(facts(vec![
                    ("At TP", mono(estimate(tp_text))),
                    ("At SL", mono(estimate(sl_text))),
                ]));
        }
        body = body.child(facts(match &self.paper {
            // A paper order is never signed, and no network takes it.
            Some(paper) => {
                let typed = t.strategy.read(cx).value().trim().to_string();
                vec![
                    ("Order value", mono(order_value)),
                    ("Margin", mono(margin)),
                    ("Fee", mono(fee)),
                    ("Account", paper_badge(&paper.label)),
                    (
                        "Strategy",
                        mono(if typed.is_empty() {
                            "hyperliquid".into()
                        } else {
                            typed
                        }),
                    ),
                ]
            }
            // Through galata-markets: the account it is placed on and the
            // strategy it is placed under.
            None if through => {
                let typed = t.strategy.read(cx).value().trim().to_string();
                let account = match self.ticket_account(t, cx) {
                    Some(alias) => format!("{}/{alias}", t.venue),
                    None => "\u{2014}".into(),
                };
                let environment = self
                    .actions
                    .environment
                    .clone()
                    .unwrap_or_else(|| "unknown".into());
                vec![
                    ("Order value", mono(order_value)),
                    ("Account", mono(account)),
                    (
                        "Environment",
                        div()
                            .id("ticket-environment")
                            .aria_label(environment.clone())
                            .text_size(px(12.5))
                            .child(environment)
                            .test_support()
                            .into_any_element(),
                    ),
                    (
                        "Strategy",
                        div()
                            .id("ticket-strategy-named")
                            .aria_label(if typed.is_empty() {
                                t.venue.clone()
                            } else {
                                typed.clone()
                            })
                            .font_family(MONO)
                            .text_size(px(12.5))
                            .child(if typed.is_empty() {
                                t.venue.clone()
                            } else {
                                typed
                            })
                            .test_support()
                            .into_any_element(),
                    ),
                ]
            }
            None => {
                let mut facts = vec![
                    ("Order value", mono(order_value)),
                    ("Margin", mono(margin)),
                    ("Fee", mono(fee)),
                    ("Network", network_badge(network)),
                    ("Signed by", signer(self.actions.wallet.as_deref())),
                ];
                if self.linked_account().is_some() {
                    let typed = t.strategy.read(cx).value().trim().to_string();
                    facts.push((
                        "Strategy",
                        mono(if typed.is_empty() {
                            "hyperliquid".into()
                        } else {
                            typed
                        }),
                    ));
                }
                facts
            }
        }));

        let failed = matches!(t.asset, Fetch::Failed(_))
            || matches!(t.active, Fetch::Failed(_))
            || (t.at_market && matches!(t.mid, Fetch::Failed(_)));
        // A real order's strategy, as stored before it was sent.
        if t.sent
            && let Some(stored) = &self.ticket_store
        {
            let outcome = stored.outcome.borrow().clone();
            body = body.child(match outcome {
                None => message_line(
                    "ticket-strategy-storing",
                    format!("Storing the strategy {}\u{2026}", stored.strategy),
                    false,
                ),
                Some(Ok(())) => message_line(
                    "ticket-strategy-stored",
                    format!("Under {}.", stored.strategy),
                    false,
                ),
                Some(Err(why)) => h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(message_line(
                        "ticket-strategy-failed",
                        format!(
                            "Placed under hyperliquid: {} was not stored ({why}).",
                            stored.strategy
                        ),
                        true,
                    )))
                    .child(
                        Button::new("ticket-strategy-retry")
                            .small()
                            .label(format!("Store {} again", stored.strategy))
                            .on_click(cx.listener(|this, _, _, cx| this.store_strategy_again(cx))),
                    )
                    .into_any_element(),
            });
        }
        body = match (pending, outcome) {
            (true, _) => body.child(message_line("ticket-message", "Sending\u{2026}".into(), false)),
            (false, Some(report)) => body
                .child(message_line("ticket-message", report.text.to_string(), report.problem))
                .children(report.more.clone().map(note)),
            (false, None) => body
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(message_line("ticket-message", message, problem)),
                        )
                        .when(unavailable.as_ref().is_some_and(|u| explain(u, Acting::Placing).2), |d| {
                            d.child(
                                Button::new("ticket-settings")
                                    .small()
                                    .label("Open Settings")
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PortfolioEvent::OpenSettings))),
                            )
                        })
                        .when(failed && unavailable.is_none(), |d| {
                            d.child(
                                Button::new("ticket-retry")
                                    .small()
                                    .label("Try again")
                                    .on_click(cx.listener(|this, _, _, cx| this.retry_ticket(cx))),
                            )
                        }),
                )
                .child(note(if through {
                    "Nothing is sent until you confirm. This order can open or add to a position."
                } else {
                    "Nothing is sent until you confirm. This order can open or add to a position. Leverage is set on Hyperliquid."
                })),
        };

        let buttons = if t.sent {
            h_flex()
                .gap_2()
                .justify_end()
                .child(
                    Button::new("ticket-done")
                        .primary()
                        .label("Done")
                        .disabled(pending)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.finish_ticket(window, cx)),
                        ),
                )
                .into_any_element()
        } else {
            let label = match &checked {
                Ok((order, _)) => format!("{verb} {} {ticker}", rules::wire(order.size)),
                Err(_) => format!("{verb} {ticker}"),
            };
            // The confirm control names the paper account it places on.
            let label = match &self.paper {
                Some(paper) => format!("{label} on {}", paper.label),
                None => label,
            };
            h_flex()
                .gap_2()
                .justify_end()
                // The ticket's own buttons: in a docked panel a confirmation
                // may be open over the screen at the same time, and these
                // must not act on it.
                .child(
                    Button::new("dialog-keep")
                        .outline()
                        .label("Cancel")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.finish_ticket(window, cx)),
                        ),
                )
                .child(
                    Button::new("dialog-confirm")
                        .primary()
                        .label(label)
                        .disabled(!(checked.is_ok() && unavailable.is_none()))
                        .on_click(cx.listener(|this, _, _, cx| this.place_ticket(cx))),
                )
                .into_any_element()
        };
        let title = match &self.paper {
            Some(_) => format!("PAPER \u{b7} Place an order \u{b7} {}", t.label()),
            None => format!("Place an order \u{b7} {}", t.label()),
        };
        (title, body.into_any_element(), buttons)
    }
}

/// **A real order's strategy, stored before it was sent**
/// (`attribute-real-accounts`): under the client id it was sent with, so
/// the order lands under it whatever the venue answered. A failure leaves the
/// order on the venue's name, said, with a way to store it again.
#[derive(Clone)]
pub struct Stored {
    pub account: galata_desk_core::store::GalataAccount,
    pub client_id: String,
    pub strategy: String,
    /// `None` while it is being stored.
    pub outcome: std::rc::Rc<std::cell::RefCell<Option<Result<(), String>>>>,
}

/// The paper account an order goes to, marked as paper.
fn paper_badge(label: &str) -> AnyElement {
    h_flex()
        .gap_1()
        .child(
            div()
                .id("ticket-paper-badge")
                .px_1()
                .rounded(px(4.))
                .bg(Palette::amber().opacity(0.16))
                .text_color(Palette::amber())
                .text_size(px(11.))
                .child("PAPER")
                .test_support(),
        )
        .child(div().font_family(MONO).child(label.to_string()))
        .into_any_element()
}

/// What a sent order was, to say what came of it.
pub(super) struct OrderSummary {
    buy: bool,
    label: String,
    ticker: String,
    size: Decimal,
    price: Decimal,
    at_market: bool,
}

/// What the ticket says of an order sent through galata-markets, from the
/// outcome read by the order's id.
pub(super) fn report_placed(o: &OrderSummary, answered: Answered) -> Report {
    let (did, side) = if o.buy {
        ("Bought", "Buy")
    } else {
        ("Sold", "Sell")
    };
    let average = |a: Option<Decimal>| {
        a.map(|a| format!(" at an average of {}", rules::wire(a)))
            .unwrap_or_default()
    };
    let (text, more, problem) = match answered.placed {
        Placed::Filled { size, average: a } => (
            format!(
                "{did} {} {}{}.",
                rules::wire(size.unwrap_or(o.size)),
                o.label,
                average(a)
            ),
            None,
            false,
        ),
        Placed::Partly {
            size,
            average: a,
            rests,
        } => (
            format!(
                "{did} {} of {} {}{}.",
                rules::wire(size),
                rules::wire(o.size),
                o.label,
                average(a)
            ),
            Some(if rests {
                "The rest rests at its price, listed in Open orders.".to_string()
            } else if o.at_market {
                format!(
                    "The rest did not fill within its worst price of {}; nothing is left resting.",
                    rules::wire(o.price)
                )
            } else {
                "The rest was cancelled; nothing is left resting.".to_string()
            }),
            false,
        ),
        Placed::Resting => (
            format!(
                "Order placed: {side} {} {} at {}. It is resting and listed in Open orders.",
                rules::wire(o.size),
                o.ticker,
                rules::wire(o.price)
            ),
            None,
            false,
        ),
        Placed::Sent => (
            format!(
                "Order sent: {side} {} {}. galata-markets stored it and the execution service has not answered yet; positions and orders are being reloaded.",
                rules::wire(o.size),
                o.ticker
            ),
            None,
            false,
        ),
        Placed::Cancelled { by, reason } => (
            if o.at_market {
                format!(
                    "Nothing filled within the worst price of {}; the order was cancelled.",
                    rules::wire(o.price)
                )
            } else {
                "The order was cancelled with nothing filled.".to_string()
            },
            match (by, reason) {
                (Some(by), Some(reason)) => Some(format!("Cancelled by {by}: {reason}")),
                (Some(by), None) => Some(format!("Cancelled by {by}.")),
                (None, Some(reason)) => Some(reason),
                (None, None) => None,
            },
            true,
        ),
        Placed::Refused { by, reason } => (
            format!("{} refused the order: {reason}", by.words()),
            None,
            true,
        ),
        Placed::Unknown(why) => (
            format!(
                "No answer from galata-markets ({why}). The order may or may not have gone through; positions and orders are being reloaded."
            ),
            None,
            true,
        ),
    };
    // Sent before under this id: nothing was placed again.
    let more = match (more, answered.repeat) {
        (more, false) => more,
        (None, true) => Some("This order's id was already used: nothing was placed again.".into()),
        (Some(more), true) => Some(format!(
            "{more} This order's id was already used: nothing was placed again."
        )),
    };
    Report {
        text: text.into(),
        more: more.map(Into::into),
        problem,
    }
}

/// An IOC that met no order within its price is refused in these words.
fn unmatched(why: &str) -> bool {
    why.contains("could not immediately match")
}

pub(super) fn report_order(o: &OrderSummary, answer: Result<Answer, Unavailable>) -> Report {
    let (did, side) = if o.buy {
        ("Bought", "Buy")
    } else {
        ("Sold", "Sell")
    };
    match answer {
        Err(e) => unsent(&e),
        Ok(Answer::Unknown(why)) => Report {
            text: format!(
                "No answer from Hyperliquid ({why}). The order may or may not have gone through; positions and orders are being reloaded."
            )
            .into(),
            more: None,
            problem: true,
        },
        Ok(Answer::Refused(why)) => refused("order", &why),
        Ok(Answer::Each(outcomes)) => {
            // The entry's outcome comes first; its take-profit and stop-loss
            // follow.
            let triggers: Vec<String> = outcomes
                .iter()
                .skip(1)
                .filter_map(|o| match o {
                    Outcome::Refused(why) => Some(format!("A take-profit or stop-loss was not placed: {why}")),
                    _ => None,
                })
                .collect();
            let more_triggers = (!triggers.is_empty()).then(|| triggers.join(" "));
            match outcomes.first() {
                Some(Outcome::Done {
                    filled: Some(traded),
                    resting,
                }) => {
                    let avg = traded
                        .avg_price
                        .map(|a| format!(" at an average of {}", rules::wire(a)))
                        .unwrap_or_default();
                    let filled = traded.size.unwrap_or(o.size);
                    let (text, rest) = if filled < o.size {
                        (
                            format!("{did} {} of {} {}{avg}.", rules::wire(filled), rules::wire(o.size), o.label),
                            Some(if *resting || !o.at_market {
                                "The rest rests at its price, listed in Open orders.".to_string()
                            } else {
                                format!(
                                    "The rest did not fill within the price limit of {}; nothing is left resting.",
                                    rules::wire(o.price)
                                )
                            }),
                        )
                    } else {
                        (format!("{did} {} {}{avg}.", rules::wire(filled), o.label), None)
                    };
                    let more = [rest, more_triggers].into_iter().flatten().collect::<Vec<_>>();
                    Report {
                        text: text.into(),
                        more: (!more.is_empty()).then(|| more.join(" ").into()),
                        problem: !triggers.is_empty(),
                    }
                }
                Some(Outcome::Done { resting: true, .. }) => Report {
                    text: format!(
                        "Order placed: {side} {} {} at {}. It is resting and listed in Open orders.",
                        rules::wire(o.size),
                        o.ticker,
                        rules::wire(o.price)
                    )
                    .into(),
                    more: more_triggers.map(Into::into),
                    problem: !triggers.is_empty(),
                },
                Some(Outcome::Done { .. }) => Report {
                    text: format!("Order sent: {side} {} {}.", rules::wire(o.size), o.ticker).into(),
                    more: more_triggers.map(Into::into),
                    problem: !triggers.is_empty(),
                },
                Some(Outcome::Refused(why)) if o.at_market && unmatched(why) => Report {
                    text: format!(
                        "Not filled: nothing on the book within the price limit of {}.",
                        rules::wire(o.price)
                    )
                    .into(),
                    more: Some(format!("Hyperliquid said: {why}").into()),
                    problem: true,
                },
                Some(Outcome::Refused(why)) => refused("order", why),
                None => Report {
                    text: "Hyperliquid's answer named no order. The orders are being reloaded.".into(),
                    more: None,
                    problem: true,
                },
            }
        }
    }
}

#[cfg(feature = "shot")]
impl Portfolio {
    /// `ticket=buy|sell-limit|tpsl|bad|nokey|filled|resting|refused` in
    /// `GALATA_DESK_SHOT_STATE`: open the ticket for `market` at `mid` in
    /// that state. The trading is a stand-in, so nothing can be sent.
    pub fn stage_ticket_shot(
        &mut self,
        market: MarketId,
        mid: Decimal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.actions.ticket_shot.take() else {
            return;
        };
        let availability = match state.as_str() {
            "nokey" => Err(Unavailable::NoKey(
                galata_desk_core::network::Network::Testnet,
            )),
            _ => Ok(()),
        };
        let staged = super::orders::Staged::new(availability);
        *staged.mid.borrow_mut() = Ok(Some(mid));
        let mut active = super::orders::staged_active_asset();
        active.mark_px = mid;
        // Up to about $18,700 either way, as at 5x on 3,737 USDC.
        let max = (Decimal::from(18_687) / mid).round_dp(2);
        active.max_trade_szs = [max, max];
        *staged.active.borrow_mut() = Ok(active);
        self.use_trading(std::rc::Rc::new(staged));
        let buy = !state.starts_with("sell");
        self.open_ticket(market.clone(), buy, window, cx);
        let up = |pct: i64| (mid * (Decimal::ONE + Decimal::new(pct, 2))).round_dp(2);
        let set = |input: &Entity<InputState>,
                   text: String,
                   window: &mut Window,
                   cx: &mut Context<Self>| {
            input.update(cx, |i, cx| i.set_value(text, window, cx));
        };
        let Some(t) = &mut self.actions.ticket else {
            return;
        };
        let (size, price, tp, sl) = (
            t.size.clone(),
            t.price.clone(),
            t.take_profit.clone(),
            t.stop_loss.clone(),
        );
        match state.as_str() {
            "sell-limit" => {
                t.at_market = false;
                t.unit = SizeUnit::Coin;
                set(&size, "2".into(), window, cx);
                set(&price, rules::wire(up(2)), window, cx);
            }
            "tpsl" => {
                t.with_tpsl = true;
                set(&size, "250".into(), window, cx);
                set(&tp, rules::wire(up(8)), window, cx);
                set(&sl, rules::wire(up(-5)), window, cx);
            }
            "bad" => set(&size, "5".into(), window, cx),
            "filled" | "resting" | "refused" => {
                let at_market = state != "resting";
                t.at_market = at_market;
                t.sent = true;
                let what = OrderSummary {
                    buy: true,
                    label: t.label(),
                    ticker: market.ticker().to_string(),
                    // What the form's $250 comes to at the order's price.
                    size: (Decimal::from(250) / if at_market { up(5) } else { up(-1) })
                        .round_dp_with_strategy(
                            2,
                            galata_desk_core::rust_decimal::RoundingStrategy::ToZero,
                        ),
                    price: if at_market { up(5) } else { up(-1) },
                    at_market,
                };
                let outcome = match state.as_str() {
                    "filled" => Outcome::Done {
                        filled: Some(galata_desk_core::trade::Traded {
                            size: Some(what.size),
                            avg_price: Some(mid),
                        }),
                        resting: false,
                    },
                    "resting" => Outcome::Done {
                        filled: None,
                        resting: true,
                    },
                    _ => Outcome::Refused(
                        "Order could not immediately match against any resting orders.".into(),
                    ),
                };
                set(&size, "250".into(), window, cx);
                self.actions.report = Some(report_order(&what, Ok(Answer::Each(vec![outcome]))));
            }
            _ => set(&size, "250".into(), window, cx),
        }
        cx.notify();
    }
}

#[cfg(test)]
impl Portfolio {
    /// Whether an action could be taken now, and who it is shown as acting
    /// for: the signing wallet, or a paper account.
    pub fn acting_as(&self) -> (bool, Option<String>) {
        (
            self.actions.availability.is_ok(),
            self.actions.wallet.clone(),
        )
    }

    /// The ticket's strategy field, as typed.
    pub fn ticket_strategy_text(&self, cx: &App) -> Option<String> {
        self.actions
            .ticket
            .as_ref()
            .map(|t| t.strategy.read(cx).value().to_string())
    }

    /// Type into the ticket's strategy field.
    pub fn type_ticket_strategy(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = &self.actions.ticket {
            t.strategy.update(cx, |input, cx| {
                input.set_value(text.to_string(), window, cx)
            });
        }
    }

    /// The ticket's limit price field, as typed.
    pub fn ticket_price_text(&self, cx: &App) -> Option<String> {
        self.actions
            .ticket
            .as_ref()
            .map(|t| t.price.read(cx).value().to_string())
    }

    /// Hand the open ticket its market's size step and mid, as a read of
    /// galata-markets does.
    pub fn set_ticket_facts(&mut self, sz_decimals: u32, mid: Decimal, cx: &mut Context<Self>) {
        if let Some(t) = &mut self.actions.ticket {
            t.asset = Fetch::Got(Asset {
                number: 0,
                sz_decimals,
                spot: false,
            });
            t.mid = Fetch::Got(mid);
        }
        cx.notify();
    }

    /// Place through `placer` in place of galata-markets.
    pub fn set_placer(&mut self, placer: Placer) {
        self.actions.placer = Some(placer);
    }

    /// The strategies algos hold, each with its algo's name, and the
    /// strategies of `venue/alias`, as a read does.
    pub fn set_strategies_read(
        &mut self,
        held: &[(&str, &str)],
        venue: &str,
        alias: &str,
        names: &[&str],
        cx: &mut Context<Self>,
    ) {
        self.actions.algo_strategies = held
            .iter()
            .map(|(strategy, algo)| (strategy.to_string(), algo.to_string()))
            .collect();
        self.actions.account_strategies.insert(
            (venue.to_string(), alias.to_string()),
            names.iter().map(|n| n.to_string()).collect(),
        );
        cx.notify();
    }

    /// How many times the lists were asked for again after an action.
    pub fn reloads(&self) -> usize {
        self.actions.refreshes
    }

    /// Hand the ticket the environment's execution accounts, as a read does.
    pub fn set_exec_accounts(
        &mut self,
        accounts: Vec<galata_desk_core::markets::ExecAccount>,
        cx: &mut Context<Self>,
    ) {
        self.actions.exec = Some(Ok(accounts));
        cx.notify();
    }

    /// The ticket's venue, and its accounts as listed: alias, why it cannot
    /// be chosen, and whether it is the one traded from.
    pub fn ticket_account_list(&self, cx: &App) -> Option<(String, Vec<ListedForTest>)> {
        let t = self.actions.ticket.as_ref()?;
        let (listed, start) = self.ticket_accounts(t, cx)?.ok()?;
        Some((
            t.venue.clone(),
            listed
                .into_iter()
                .map(|a| {
                    let chosen = start.as_deref() == Some(a.alias.as_str());
                    (a.alias, a.reason.map(str::to_string), chosen)
                })
                .collect(),
        ))
    }

    /// Whether the ticket is open, and on which side and type.
    pub fn ticket_open(&self) -> Option<(String, bool, bool)> {
        self.actions
            .ticket
            .as_ref()
            .map(|t| (t.market.coin().to_string(), t.buy, t.at_market))
    }

    /// Whether any of what the ticket asks the venue for when it opens, its
    /// market, the account's limits in it and its mid, is still to come.
    pub fn ticket_loading(&self) -> Option<bool> {
        self.actions.ticket.as_ref().map(|t| {
            matches!(t.asset, Fetch::Loading)
                || matches!(t.active, Fetch::Loading)
                || matches!(t.mid, Fetch::Loading)
        })
    }

    /// What the ticket says now, and whether it can be sent.
    pub fn ticket_state(&self, cx: &App) -> Option<(String, bool)> {
        let Some(t) = &self.actions.ticket else {
            return None;
        };
        if let Some((text, _)) = self.ticket_account_problem(t, cx) {
            return Some((text, false));
        }
        if let Some(why) = self.ticket_unavailable() {
            return Some((explain(&why, Acting::Placing).0, false));
        }
        Some(match self.ticket_check(t, cx) {
            Ok((order, pricing)) => (
                format!(
                    "{} {} at {}",
                    if t.buy { "buy" } else { "sell" },
                    rules::wire(order.size),
                    match pricing {
                        Pricing::Market { worst } => rules::wire(worst),
                        Pricing::Limit { price } => rules::wire(price),
                    }
                ),
                true,
            ),
            Err((text, _)) => (text, false),
        })
    }

    /// The ticket's size unit.
    pub fn ticket_unit(&self) -> Option<SizeUnit> {
        self.actions.ticket.as_ref().map(|t| t.unit)
    }

    /// Fill in the ticket, as typing does.
    pub fn type_ticket(
        &mut self,
        size: &str,
        price: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = &self.actions.ticket {
            let (s, p) = (t.size.clone(), t.price.clone());
            s.update(cx, |input, cx| {
                input.set_value(size.to_string(), window, cx)
            });
            p.update(cx, |input, cx| {
                input.set_value(price.to_string(), window, cx)
            });
        }
        cx.notify();
    }

    pub fn type_ticket_tpsl(
        &mut self,
        tp: &str,
        sl: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = &self.actions.ticket {
            let (a, b) = (t.take_profit.clone(), t.stop_loss.clone());
            a.update(cx, |input, cx| input.set_value(tp.to_string(), window, cx));
            b.update(cx, |input, cx| input.set_value(sl.to_string(), window, cx));
        }
        cx.notify();
    }

    pub fn set_ticket_for_test(
        &mut self,
        buy: Option<bool>,
        at_market: Option<bool>,
        unit: Option<SizeUnit>,
        reduce_only: Option<bool>,
        with_tpsl: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        self.set_ticket(cx, |t| {
            if let Some(v) = buy {
                t.buy = v;
            }
            if let Some(v) = at_market {
                t.at_market = v;
            }
            if let Some(v) = unit {
                t.unit = v;
            }
            if let Some(v) = reduce_only {
                t.reduce_only = v;
            }
            if let Some(v) = with_tpsl {
                t.with_tpsl = v;
            }
        });
    }

    pub fn ticket_share(&mut self, pct: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_ticket_share(pct, window, cx);
    }

    /// The ticket's Quick buttons, and the most that can be traded while
    /// any of them is out of reach.
    pub fn ticket_quick_buttons(&self, cx: &App) -> Option<(Vec<QuickButton>, Option<u64>)> {
        self.actions
            .ticket
            .as_ref()
            .map(|t| self.ticket_quick(t, cx))
    }

    /// The ticket's size field, as typed.
    pub fn ticket_size_text(&self, cx: &App) -> Option<String> {
        self.actions
            .ticket
            .as_ref()
            .map(|t| t.size.read(cx).value().to_string())
    }

    /// The ticket's result line, once it has one.
    pub fn ticket_outcome(&self) -> Option<(String, Option<String>, bool)> {
        match &self.actions.ticket {
            Some(t) if t.sent => self.actions.report.as_ref().map(|r| {
                (
                    r.text.to_string(),
                    r.more.as_ref().map(|m| m.to_string()),
                    r.problem,
                )
            }),
            _ => None,
        }
    }
}

#[cfg(test)]
impl Portfolio {
    /// Close whatever dialog is open, as its Keep or Done button does.
    pub fn dismiss_dialog(&mut self, cx: &mut Context<Self>) {
        self.close_dialog(cx);
    }
}
