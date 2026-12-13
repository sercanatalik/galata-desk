//! **The reading of galata-markets**, off the window's thread.
//!
//! While the Algos section is shown, one task reads every [`EVERY`]: the
//! algo list with each status, and for the algo chosen its figures for the
//! four periods, what it holds, its newest fills, its counts and its changes.
//! A write pokes it, so the section shows the result at once.
//!
//! **A read that fails keeps what was read last**, marked with the problem,
//! and the task keeps trying: figures that are minutes old are shown as old,
//! never as now.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

use crate::markets::{
    Activity, Algo, Change, Client, Fill, Holding, MarketsError, PERIODS, PeriodFigures,
};

pub use crate::markets::EVERY;

/// What the section shows of the algo chosen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Detail {
    /// The algo it is of.
    pub name: String,
    /// The earlier epoch asked for; `None` for the current one.
    pub asked_epoch: Option<u32>,
    /// Its figures for each of [`PERIODS`], in that order.
    pub figures: Vec<PeriodFigures>,
    /// What it holds now.
    pub holdings: Vec<Holding>,
    /// Its fills, newest first.
    pub fills: Vec<Fill>,
    /// Its counts; `None` from a galata-markets that keeps none.
    pub activity: Option<Activity>,
    /// Its record's changes, newest first.
    pub changes: Vec<Change>,
    /// Its resting orders on its account (`redesign-desk-algos` D3): on a
    /// real account those whose client id bears the algo's number, on a
    /// paper account all of them. `None` where the account cannot be read.
    pub orders: Option<Vec<crate::model::OrderRow>>,
    /// Its execution account, for a real algo: halted or trading, and its
    /// guard. `None` for a paper algo, or where it cannot be read.
    pub account: Option<crate::markets::ExecAccount>,
}

/// The algo's own orders among its account's: on a paper account all of
/// them; on a real account those whose client id bears its number, none
/// where its record states no number.
pub fn own_orders(algo: &Algo, rows: Vec<crate::model::OrderRow>) -> Vec<crate::model::OrderRow> {
    if algo.on_paper() {
        return rows;
    }
    rows.into_iter()
        .filter(|o| {
            algo.number.is_some()
                && o.client_id
                    .as_deref()
                    .and_then(crate::markets::hand::algo_number)
                    == algo.number
        })
        .collect()
}

/// Everything read, as of the last read that worked.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    /// A read has been answered or has failed at least once.
    pub asked: bool,
    pub algos: Vec<Algo>,
    pub detail: Option<Detail>,
    /// Why the newest read failed; `None` where it worked.
    pub problem: Option<MarketsError>,
    /// When galata-markets last answered, in milliseconds.
    pub reached_ms: Option<u64>,
}

/// Which algo's detail is read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chosen {
    pub name: Option<String>,
    /// An earlier epoch, for a paper account; `None` for the current one.
    pub epoch: Option<u32>,
}

/// One algo's detail, read whole: any failure fails it, so a detail is never
/// half of one moment and half of another.
pub async fn detail(
    client: &Client,
    algo: &Algo,
    epoch: Option<u32>,
) -> Result<Detail, MarketsError> {
    let mut figures = Vec::with_capacity(PERIODS.len());
    for (period, _, _) in PERIODS {
        // An earlier epoch is shown whole: a rolling period is of now.
        if epoch.is_some() && period != "all" {
            figures.push(PeriodFigures::default());
            continue;
        }
        figures.push(client.figures(algo, period, epoch).await?);
    }
    Ok(Detail {
        name: algo.name.clone(),
        asked_epoch: epoch,
        figures,
        holdings: client.holdings(algo).await?,
        fills: client.fills(algo, epoch).await?,
        activity: client.activity(&algo.name, epoch).await?,
        changes: client.changes(&algo.name).await?,
        // Read beside the detail: an account that cannot be read leaves
        // these unknown and the rest of the detail standing.
        orders: match client.account_now_value(&algo.venue, &algo.alias).await {
            Ok(now) => {
                let account = crate::model::AccountRef::new(&algo.venue, &algo.alias);
                let (_, rows, _) =
                    crate::book::account_rows(&account, &now, &crate::paper::PaperIds::default());
                Some(own_orders(algo, rows))
            }
            Err(_) => None,
        },
        account: match algo.on_paper() {
            true => None,
            false => client.exec_accounts().await.ok().and_then(|all| {
                all.into_iter()
                    .find(|a| a.venue == algo.venue && a.alias == algo.alias)
            }),
        },
    })
}

/// One read: the list, then the chosen algo's detail.
pub async fn read(client: &Client, chosen: &Chosen, last: &Snapshot) -> Snapshot {
    let mut next = last.clone();
    next.asked = true;
    let algos = match client.algos().await {
        Ok(algos) => algos,
        Err(e) => {
            next.problem = Some(e);
            return next;
        }
    };
    next.algos = algos;
    next.reached_ms = Some(now_ms());
    next.problem = None;
    let Some(algo) = chosen
        .name
        .as_ref()
        .and_then(|name| next.algos.iter().find(|a| &a.name == name))
        .cloned()
    else {
        next.detail = None;
        return next;
    };
    match detail(client, &algo, chosen.epoch).await {
        Ok(detail) => next.detail = Some(detail),
        Err(e) => {
            // Another algo's detail is not this one's, however old.
            if next
                .detail
                .as_ref()
                .is_some_and(|d| d.name != algo.name || d.asked_epoch != chosen.epoch)
            {
                next.detail = None;
            }
            next.problem = Some(e);
        }
    }
    next
}

/// A running reader. Dropping it stops the reading.
pub struct Feed {
    snapshots: watch::Receiver<Snapshot>,
    chosen: watch::Sender<Chosen>,
    poke: Arc<Notify>,
    task: JoinHandle<()>,
}

impl Feed {
    /// Read every [`EVERY`] on the current Tokio runtime, the first time at
    /// once.
    pub fn start(client: Client) -> Self {
        Self::start_every(client, EVERY)
    }

    /// The same, at another interval (for tests).
    pub fn start_every(client: Client, every: Duration) -> Self {
        let (tx, snapshots) = watch::channel(Snapshot::default());
        let (chosen, mut choice) = watch::channel(Chosen::default());
        let poke = Arc::new(Notify::new());
        let poked = poke.clone();
        let task = tokio::spawn(async move {
            let mut ticks = tokio::time::interval(every);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = ticks.tick() => {}
                    _ = poked.notified() => {}
                    changed = choice.changed() => {
                        if changed.is_err() {
                            break;
                        }
                    }
                }
                let now = choice.borrow_and_update().clone();
                let last = tx.borrow().clone();
                let next = read(&client, &now, &last).await;
                if tx.send(next).is_err() {
                    break;
                }
            }
        });
        Self {
            snapshots,
            chosen,
            poke,
            task,
        }
    }

    /// A receiver that always holds the latest snapshot.
    pub fn snapshots(&self) -> watch::Receiver<Snapshot> {
        self.snapshots.clone()
    }

    /// Read this algo's detail from now on, at once.
    pub fn choose(&self, chosen: Chosen) {
        self.chosen.send_if_modified(|now| {
            let changed = *now != chosen;
            *now = chosen;
            changed
        });
    }

    /// Read at once: after a write.
    pub fn poke(&self) {
        self.poke.notify_one();
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Now, in milliseconds since the epoch.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}
