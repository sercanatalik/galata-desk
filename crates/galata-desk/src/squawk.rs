//! **Squawk**: the watcher's messages, spoken as they arrive.
//!
//! The voice service makes a clip of each message; this section plays them.
//! What is played, and in what order, is decided by the rules in
//! [`galata_desk_core::squawk`]; this view hands them what happens
//! (entries read, buttons pressed, a clip finished) and does what they
//! answer (fetch a clip and play it, stop, pause).
//!
//! The view lives as long as the window, so clips play whichever section
//! is showing.
//!
//! Nothing about an algo is sent to the voice service: the app reads its
//! feed and its clips, and writes one setting of Squawk's own (how many
//! movers a market update names).

use std::rc::Rc;
use std::time::Duration;

use galata_desk_core::squawk::{Command, Item, Kept, Squawk as Rules, State, Topic};
#[cfg(not(test))]
use galata_desk_core::voice::Feed;
use galata_desk_core::voice::{Client, Entry, Health, Reading, VoiceError};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Hsla, SharedString, Task, TestSupportExt, Window, div, px,
};

use crate::Core;
use crate::player::Player;
use crate::theme::{MONO, Palette};
use crate::ui;

/// How often the player is asked how far it is.
const TICK: Duration = Duration::from_millis(200);
/// How many earlier entries are asked for, to list, at launch.
const EARLIER: u64 = 200;

/// Fetches an entry's clip from the voice service.
pub type Fetcher = Rc<dyn Fn(u64, &mut App) -> Task<Result<Vec<u8>, VoiceError>>>;
/// Sets how many movers a market update names.
pub type MoversSetter = Rc<dyn Fn(u8, &mut App) -> Task<Result<u8, VoiceError>>>;

pub struct Squawk {
    rules: Rules,
    player: Box<dyn Player>,
    /// The environment's voice service, through its galata-markets; `None`
    /// in a screenshot run.
    client: Option<Client>,
    /// The environment whose clips these are, by the name it states: where
    /// Squawk left off is kept for each apart.
    environment: String,
    /// There is a voice service to read.
    connected: bool,
    /// Why the newest read failed; `None` where it worked.
    problem: Option<VoiceError>,
    health: Option<Health>,
    /// How many movers a market update names, as the service says.
    movers: Option<u8>,
    fetch: Option<Fetcher>,
    set_movers: Option<MoversSetter>,
    clock: Rc<dyn Fn() -> u64>,
    /// What the settings file last held of Squawk.
    saved: Kept,
    /// The clip being fetched: a newer command makes an older fetch moot.
    asked: u64,
    _feed: Task<()>,
    _tick: Task<()>,
    _fetch: Task<()>,
    _side: Task<()>,
}

fn now_ms() -> u64 {
    galata_desk_core::algos::feed::now_ms()
}

/// `14:05:09`, in this Mac's time.
fn clock(ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms as i64)
        .single()
        .map(|t| t.format("%H:%M:%S").to_string())
        .unwrap_or_default()
}

/// `0:07`.
fn length(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// When the local day that `now` falls in began, in milliseconds.
fn day_start(now: u64) -> u64 {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(now as i64)
        .single()
        .and_then(|t| t.date_naive().and_hms_opt(0, 0, 0))
        .and_then(|midnight| chrono::Local.from_local_datetime(&midnight).earliest())
        .map(|t| t.timestamp_millis().max(0) as u64)
        .unwrap_or_else(|| now.saturating_sub(24 * 60 * 60 * 1000))
}

/// The panel's four switches: id, name, and the voice service's topics it
/// turns on or off together. What each speaks is said by its topics' rules.
const SWITCHES: [(&str, &str, &[Topic]); 4] = [
    ("topic-markets", "Market updates", &[Topic::Markets]),
    ("topic-algos", "Algo trades", &[Topic::Algos]),
    (
        "topic-book-risk",
        "Book and risk alerts",
        &[Topic::Book, Topic::Risk],
    ),
    ("topic-ops", "Ops messages", &[Topic::Ops]),
];

fn topic_colour(topic: Topic) -> Hsla {
    match topic {
        Topic::Risk => Palette::rose(),
        Topic::Markets | Topic::Book => Palette::mint(),
        Topic::Ops | Topic::Algos => Palette::amber(),
    }
}

fn state_colour(state: State) -> Hsla {
    match state {
        State::Speaking | State::Replaying => Palette::mint(),
        State::Next => Palette::amber(),
        State::Spoken => Palette::text(),
        State::Missed | State::NoClip => Palette::rose(),
        State::Replaced | State::Skipped | State::Unspoken | State::TopicOff => Palette::muted(),
    }
}

impl Squawk {
    pub fn new(
        player: Box<dyn Player>,
        markets: Option<galata_desk_core::markets::Client>,
        environment: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = Core::get(cx).store.settings();
        // The switches and the volume are the user's on this Mac; the last
        // entry handled is this environment's own.
        // The switches are this environment's (`redesign-desk-watcher`
        // D4), or where it has none yet the last ones used.
        let saved = Kept {
            last_entry: settings.squawk_last.get(&environment).copied().unwrap_or(0),
            off: settings
                .squawk_off
                .get(&environment)
                .cloned()
                .unwrap_or_else(|| settings.squawk.off.clone()),
            ..settings.squawk
        };
        let mut this = Self {
            rules: Rules::new(&saved),
            player,
            client: markets.map(Client::new),
            environment,
            connected: false,
            problem: None,
            health: None,
            movers: None,
            fetch: None,
            set_movers: None,
            clock: Rc::new(now_ms),
            saved,
            asked: 0,
            _feed: Task::ready(()),
            _tick: Task::ready(()),
            _fetch: Task::ready(()),
            _side: Task::ready(()),
        };
        this.reconnect(cx);
        this
    }

    /// Read the environment's voice service from where Squawk left off: a
    /// new reader. What was listed is kept.
    pub fn reconnect(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.connected = client.is_some();
        self.problem = None;
        self.health = None;
        self.movers = None;
        // The headless tests hand the view its readings and its clips.
        #[cfg(not(test))]
        {
            self.fetch = None;
            self.set_movers = None;
            self._feed = Task::ready(());
            self._side = Task::ready(());
            if let Some(client) = client {
                let runtime = Core::get(cx).runtime.clone();
                let after = self.rules.last_entry();
                let mut feed = {
                    let _io = runtime.enter();
                    Feed::start(client.clone(), after)
                };
                self._feed = cx.spawn(async move |this, cx| {
                    while let Some(reading) = feed.next().await {
                        if this
                            .update(cx, |this: &mut Self, cx| this.reading(reading, cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                });
                // Once: what was handled in an earlier launch, to list, and
                // the number of movers.
                let (tx, rx) = tokio::sync::oneshot::channel();
                let asked = client.clone();
                runtime.spawn(async move {
                    let earlier = asked.feed(after.saturating_sub(EARLIER)).await.ok();
                    let movers = asked.movers().await.ok();
                    let _ = tx.send((earlier, movers));
                });
                self._side = cx.spawn(async move |this, cx| {
                    if let Ok((earlier, movers)) = rx.await {
                        let _ = this.update(cx, |this: &mut Self, cx| {
                            if let Some(entries) = earlier {
                                this.rules.earlier(entries);
                            }
                            this.movers = movers;
                            cx.notify();
                        });
                    }
                });
                let fetcher = client.clone();
                let io = runtime.clone();
                self.fetch = Some(Rc::new(move |seq, cx| {
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    let client = fetcher.clone();
                    io.spawn(async move {
                        let _ = tx.send(client.clip(seq).await);
                    });
                    cx.background_spawn(
                        async move { rx.await.unwrap_or(Err(VoiceError::Unreachable)) },
                    )
                }));
                let io = runtime.clone();
                self.set_movers = Some(Rc::new(move |movers, cx| {
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    let client = client.clone();
                    io.spawn(async move {
                        let _ = tx.send(client.set_movers(movers).await);
                    });
                    cx.background_spawn(
                        async move { rx.await.unwrap_or(Err(VoiceError::Unreachable)) },
                    )
                }));
            }
            self._tick = cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(TICK).await;
                    if this
                        .update(cx, |this: &mut Self, cx| this.tick(cx))
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
        #[cfg(test)]
        let _ = (client, EARLIER, TICK);
        cx.notify();
    }

    // ---- what happens -----------------------------------------------------------

    /// The feed was read, or could not be.
    pub fn reading(&mut self, reading: Reading, cx: &mut Context<Self>) {
        match reading.problem {
            Some(problem) => {
                self.problem = Some(problem);
                self.rules.unreachable();
            }
            None => {
                self.problem = None;
                if reading.health.is_some() {
                    self.health = reading.health;
                }
                let commands = self.rules.arrive(reading.entries, (self.clock)());
                self.run(commands, cx);
            }
        }
        self.keep(cx);
        cx.notify();
    }

    /// Ask the player how far it is; a clip that has ended is finished.
    pub fn tick(&mut self, cx: &mut Context<Self>) {
        let Some(playing) = self.rules.playing() else {
            return;
        };
        let Some((at_ms, ended)) = self.player.at() else {
            return;
        };
        if ended {
            self.player.stop();
            let commands = self.rules.finished(playing.seq);
            self.run(commands, cx);
        } else if at_ms != playing.at_ms {
            self.rules.progress(playing.seq, at_ms);
        } else {
            return;
        }
        cx.notify();
    }

    /// Do what the rules answered.
    fn run(&mut self, commands: Vec<Command>, cx: &mut Context<Self>) {
        for command in commands {
            match command {
                Command::Stop => {
                    self.asked += 1;
                    self._fetch = Task::ready(());
                    self.player.stop();
                }
                Command::Pause => self.player.pause(),
                Command::Resume => self.player.resume(),
                Command::Volume(volume) => self.player.set_volume(volume),
                Command::Play { seq, volume } => self.play(seq, volume, cx),
            }
        }
    }

    /// Fetch an entry's clip, then play it; say so when it cannot be had.
    fn play(&mut self, seq: u64, volume: f32, cx: &mut Context<Self>) {
        self.asked += 1;
        let asked = self.asked;
        let Some(fetch) = self.fetch.clone() else {
            let commands = self.rules.failed(seq, false);
            return self.run(commands, cx);
        };
        let clip = fetch(seq, cx);
        self._fetch = cx.spawn(async move |this, cx| {
            let clip = clip.await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                // Stopped, or another clip asked for, while this one came.
                if this.asked != asked || this.rules.playing().map(|p| p.seq) != Some(seq) {
                    return;
                }
                let played = match clip {
                    Ok(bytes) => this.player.play(&bytes, volume).map_err(|_| false),
                    Err(e) => Err(e == VoiceError::Gone),
                };
                if let Err(gone) = played {
                    let commands = this.rules.failed(seq, gone);
                    this.run(commands, cx);
                } else if this.rules.playing().is_some_and(|p| p.paused) {
                    this.player.pause();
                }
                cx.notify();
            });
        });
    }

    /// Write the switches, the volume and the last entry handled to the
    /// settings file, when any of them changed.
    fn keep(&mut self, cx: &mut Context<Self>) {
        let kept = self.rules.kept();
        if kept == self.saved {
            return;
        }
        let store = &Core::get(cx).store;
        let mut settings = store.settings();
        settings.squawk = Kept {
            last_entry: 0,
            ..kept.clone()
        };
        settings
            .squawk_last
            .insert(self.environment.clone(), kept.last_entry);
        settings
            .squawk_off
            .insert(self.environment.clone(), kept.off.clone());
        // Not remembered is not a reason to stop playing.
        if store.save_settings(&settings).is_ok() {
            self.saved = kept;
        }
    }

    /// The environment is being left: stop what plays at once. The queue
    /// goes with this view, which is dropped next.
    pub fn leave(&mut self) {
        self.player.stop();
        self._feed = Task::ready(());
        self._fetch = Task::ready(());
    }

    /// The operator did something: do what the rules answer, and remember.
    fn act(&mut self, commands: Vec<Command>, cx: &mut Context<Self>) {
        self.run(commands, cx);
        self.keep(cx);
        cx.notify();
    }

    /// Choose three movers or five, at the voice service.
    pub fn choose_movers(&mut self, movers: u8, cx: &mut Context<Self>) {
        let Some(set) = self.set_movers.clone() else {
            return;
        };
        let answer = set(movers, cx);
        self._side = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                if let Ok(movers) = answer {
                    this.movers = Some(movers);
                }
                cx.notify();
            });
        });
    }

    #[cfg(test)]
    pub fn movers(&self) -> Option<u8> {
        self.movers
    }

    // ---- what the footer says ----------------------------------------------------

    /// The voice service's connection, in a few words, apart from
    /// galata-markets'.
    #[cfg(test)]
    pub fn status(&self) -> String {
        match (&self.problem, self.connected) {
            (_, false) => "voice not set".into(),
            (Some(VoiceError::NotAdmitted), _) => "voice not admitted".into(),
            (Some(_), _) => "voice not answering".into(),
            (None, _) if self.rules.read_ms().is_some() => "voice live".into(),
            (None, _) => "voice\u{2026}".into(),
        }
    }

    /// Whether Squawk is muted: its sound, or every topic.
    pub fn muted(&self) -> bool {
        self.rules.sound_muted() || self.rules.all_muted()
    }

    /// The last clip spoken, as the footer names it (its kind in words),
    /// and when its event happened, in milliseconds.
    pub fn last_spoken(&self) -> Option<(String, u64)> {
        self.rules
            .items()
            .filter(|item| {
                matches!(
                    item.state,
                    State::Spoken | State::Speaking | State::Replaying
                )
            })
            .max_by_key(|item| item.entry.seq)
            .map(|item| (item.entry.kind.replace('_', " "), item.entry.time_ms))
    }

    /// The number of the last clip spoken, which Replay last plays again.
    pub fn last_spoken_seq(&self) -> Option<u64> {
        self.rules
            .items()
            .filter(|item| {
                matches!(
                    item.state,
                    State::Spoken | State::Speaking | State::Replaying
                )
            })
            .map(|item| item.entry.seq)
            .max()
    }

    /// The voice service, as the footer states it: `None` while it is
    /// unknown.
    pub fn voice_answers(&self) -> Option<bool> {
        match (&self.problem, self.connected) {
            (_, false) => None,
            (Some(_), _) => Some(false),
            (None, _) if self.rules.read_ms().is_some() => Some(true),
            (None, _) => None,
        }
    }

    // ---- the panels --------------------------------------------------------------

    fn topics_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        // Four switches (`redesign-desk-watcher` D4): book and risk alerts
        // share one, over the voice service's five topics.
        let rows = SWITCHES.into_iter().map(|(id, name, topics)| {
            let topic = topics[0];
            let rule = match topics {
                [only] => only.rule().to_string(),
                _ => topics
                    .iter()
                    .map(|t| format!("{}: {}", t.name(), t.rule().to_lowercase()))
                    .collect::<Vec<_>>()
                    .join("; "),
            };
            let on = topics.iter().any(|t| self.rules.is_on(*t));
            let switch = Button::new(id)
                .small()
                .label(if on { "On" } else { "Off" })
                .on_click(cx.listener(move |this, _, _, cx| {
                    let on = !topics.iter().any(|t| this.rules.is_on(*t));
                    let mut commands = Vec::new();
                    for t in topics {
                        commands.extend(this.rules.set_topic(*t, on));
                    }
                    this.act(commands, cx);
                }));
            let switch = if on { switch.primary() } else { switch };
            h_flex()
                .gap_3()
                .py(px(6.))
                .child(div().size(px(8.)).rounded_full().bg(topic_colour(topic)))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(gpui_kit::FontWeight::MEDIUM).child(name))
                        .child(ui::label(rule)),
                )
                .child(switch)
        });
        ui::panel()
            .px_4()
            .py_3()
            .gap_1()
            .child(
                h_flex()
                    .child(ui::heading("TOPICS"))
                    .child(div().flex_1())
                    .child(
                        Button::new("mute-all")
                            .small()
                            .label(if self.rules.all_muted() {
                                "Unmute all"
                            } else {
                                "Mute all"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                let commands = this.rules.mute_all();
                                this.act(commands, cx);
                            })),
                    ),
            )
            .children(rows)
            .into_any_element()
    }

    fn service_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let line = |label: &'static str, value: String, colour: Hsla| {
            h_flex()
                .gap_3()
                .py(px(3.))
                .child(div().w(px(120.)).flex_shrink_0().child(ui::label(label)))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.5))
                        .text_color(colour)
                        .child(value),
                )
        };
        let panel = ui::panel()
            .id("voice-service")
            .px_4()
            .py_3()
            .gap_1()
            .child(ui::heading("VOICE SERVICE"));
        if !self.connected {
            return panel
                .child(
                    div()
                        .id("voice-not-set")
                        .text_size(px(13.))
                        .child("This environment has no voice service, so there are no clips.")
                        .test_support(),
                )
                .child(ui::label(
                    "The environment's galata-markets names it. Algos works without it.",
                ))
                .test_support()
                .into_any_element();
        }
        let now = (self.clock)();
        let feed = match (&self.problem, self.rules.read_ms()) {
            (Some(VoiceError::NotAdmitted), _) => (
                "galata-markets did not admit this Mac's Tailscale login.".to_string(),
                Palette::rose(),
            ),
            (Some(_), _) => (
                "The voice service cannot be reached. Retrying; the list is as last read."
                    .to_string(),
                Palette::amber_text(),
            ),
            (None, Some(read)) => (
                format!("Read {}s ago", now.saturating_sub(read) / 1000),
                Palette::text(),
            ),
            (None, None) => ("Reading\u{2026}".to_string(), Palette::muted()),
        };
        let mut panel = panel.child(line("Feed", feed.0, feed.1));
        if let Some(health) = &self.health {
            let voice = match health.voice_model.state.as_str() {
                "ready" => ("Ready".to_string(), Palette::text()),
                "missing" => (
                    "Its files are missing: no clips are made".to_string(),
                    Palette::rose(),
                ),
                _ => (
                    "Not answering: no clips are made".to_string(),
                    Palette::rose(),
                ),
            };
            let words = match health.language_model.state.as_str() {
                "ready" => ("Ready".to_string(), Palette::text()),
                "off" => (
                    "Off: summaries use stored phrases".to_string(),
                    Palette::muted(),
                ),
                _ => (
                    "Not ready: summaries use stored phrases. Clips still play.".to_string(),
                    Palette::amber_text(),
                ),
            };
            panel = panel
                .child(line("Voice model", voice.0, voice.1))
                .child(line("Language model", words.0, words.1))
                .child(line(
                    "Stored phrases",
                    format!("{} of today's summaries", health.today.fallbacks),
                    Palette::text(),
                ));
            if health.today.unrecognised > 0 {
                let n = health.today.unrecognised;
                panel = panel.child(
                    div()
                        .id("voice-unread")
                        .py(px(3.))
                        .text_size(px(12.5))
                        .text_color(Palette::amber_text())
                        .child(format!(
                            "{n} {} today could not be read out.",
                            if n == 1 { "message" } else { "messages" }
                        ))
                        .test_support(),
                );
            }
        }
        if let Some(movers) = self.movers {
            let choice = |n: u8, id: &'static str, label: &'static str| {
                let button = Button::new(id)
                    .small()
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_movers(n, cx)));
                if movers == n {
                    button.primary()
                } else {
                    button
                }
            };
            panel = panel.child(
                h_flex()
                    .pt_2()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            // Without this the text keeps its width and
                            // pushes the choice out of the panel.
                            .min_w_0()
                            .child("Movers in a market update")
                            .child(ui::label(
                                "The biggest moves over 24 hours, of at least 1%. Applies \
                                 from the next update.",
                            )),
                    )
                    .child(div().flex_shrink_0().child(choice(3, "movers-3", "Three")))
                    .child(div().flex_shrink_0().child(choice(5, "movers-5", "Five"))),
            );
        }
        panel.test_support().into_any_element()
    }

    fn speaking_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let playing = self.rules.playing();
        let item = self.rules.speaking().cloned();
        let body: AnyElement = match (&item, playing) {
            (Some(item), Some(playing)) => {
                let total = item.entry.clip.as_ref().map_or(0, |c| c.ms).max(1);
                let done = (playing.at_ms.min(total) as f32) / total as f32;
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                div()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(topic_colour(item.entry.topic))
                                    .child(item.entry.topic.name()),
                            )
                            .child(
                                ui::figure(clock(item.entry.time_ms), px(12.5))
                                    .text_color(Palette::muted()),
                            )
                            .children(playing.replay.then(|| {
                                div()
                                    .id("sq-replaying")
                                    .text_size(px(12.5))
                                    .text_color(Palette::amber_text())
                                    .child(
                                        "Replaying an earlier clip. New clips wait, except risk.",
                                    )
                                    .test_support()
                            }))
                            .children(playing.paused.then(|| ui::label("Paused"))),
                    )
                    .child(ui::label("As written"))
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(px(12.5))
                            .child(item.entry.text.clone()),
                    )
                    .child(ui::label("As spoken"))
                    .child(div().text_size(px(15.)).child(item.entry.script.clone()))
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(4.))
                                    .rounded(px(2.))
                                    .bg(Palette::line())
                                    .child(
                                        div()
                                            .h(px(4.))
                                            .rounded(px(2.))
                                            .bg(Palette::mint())
                                            .w(gpui_kit::relative(done)),
                                    ),
                            )
                            .child(
                                ui::figure(
                                    format!("{} / {}", length(playing.at_ms), length(total)),
                                    px(12.),
                                )
                                .text_color(Palette::muted()),
                            ),
                    )
                    .into_any_element()
            }
            _ => div()
                .py_3()
                .text_color(Palette::muted())
                .child(if self.rules.waiting() > 0 {
                    "Fetching the next clip\u{2026}"
                } else {
                    "Nothing is speaking."
                })
                .into_any_element(),
        };
        let paused = playing.is_some_and(|p| p.paused);
        let button = |id: &'static str, label: &'static str| Button::new(id).small().label(label);
        let controls = h_flex()
            .flex_wrap()
            .gap_2()
            .child(
                button("sq-previous", "Previous").on_click(cx.listener(|this, _, _, cx| {
                    let commands = this.rules.previous();
                    this.act(commands, cx);
                })),
            )
            .child(
                button("sq-pause", if paused { "Resume" } else { "Pause" }).on_click(cx.listener(
                    |this, _, _, cx| {
                        let commands = if this.rules.playing().is_some_and(|p| p.paused) {
                            this.rules.resume()
                        } else {
                            this.rules.pause()
                        };
                        this.act(commands, cx);
                    },
                )),
            )
            .child(
                button("sq-skip", "Skip").on_click(cx.listener(|this, _, _, cx| {
                    let commands = this.rules.skip();
                    this.act(commands, cx);
                })),
            )
            .child(
                button("sq-clear", "Clear queue").on_click(cx.listener(|this, _, _, cx| {
                    this.rules.clear();
                    this.act(Vec::new(), cx);
                })),
            )
            .children(self.rules.replaying().then(|| {
                button("sq-live", "Back to live")
                    .primary()
                    .on_click(cx.listener(|this, _, _, cx| {
                        let commands = this.rules.back_to_live();
                        this.act(commands, cx);
                    }))
            }))
            .child(div().flex_1())
            // Replay the last clip spoken (`redesign-desk-watcher`).
            .children(self.last_spoken_seq().map(|seq| {
                button("sq-replay-last", "Replay last").on_click(cx.listener(
                    move |this, _, _, cx| {
                        let commands = this.rules.choose(seq);
                        this.act(commands, cx);
                    },
                ))
            }))
            .child(
                button(
                    "sq-mute",
                    if self.rules.sound_muted() {
                        "Unmute"
                    } else {
                        "Mute"
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let muted = !this.rules.sound_muted();
                    let commands = this.rules.set_sound_muted(muted);
                    this.act(commands, cx);
                })),
            )
            // The volume stays together where the row wraps.
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .child(button("sq-volume-down", "\u{2212}").on_click(cx.listener(
                        |this, _, _, cx| {
                            let commands = this
                                .rules
                                .set_volume(this.rules.volume().saturating_sub(10));
                            this.act(commands, cx);
                        },
                    )))
                    .child(
                        ui::figure(format!("Volume {}", self.rules.volume()), px(12.))
                            .text_color(Palette::muted()),
                    )
                    .child(
                        button("sq-volume-up", "+").on_click(cx.listener(|this, _, _, cx| {
                            let commands = this
                                .rules
                                .set_volume(this.rules.volume().saturating_add(10));
                            this.act(commands, cx);
                        })),
                    ),
            );
        ui::panel()
            .id("sq-speaking")
            .px_4()
            .py_3()
            .gap_3()
            .child(
                h_flex()
                    .child(ui::heading("SPEAKING"))
                    .child(div().flex_1())
                    .child(ui::label(format!("{} waiting", self.rules.waiting()))),
            )
            .child(body)
            .children(self.rules.message().map(|said| {
                div()
                    .id("sq-message")
                    .text_size(px(12.5))
                    .text_color(Palette::amber_text())
                    .child(said.to_string())
                    .test_support()
            }))
            .child(controls)
            .test_support()
            .into_any_element()
    }

    fn notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let notice = self.rules.notice()?;
        let counts: Vec<String> = Topic::ALL
            .into_iter()
            .zip(notice.missed)
            .filter(|(_, n)| *n > 0)
            .map(|(topic, n)| format!("{n} on {}", topic.name()))
            .collect();
        let minutes = notice.to_ms.saturating_sub(notice.from_ms) / 60_000;
        let span = if minutes >= 1 {
            format!("{minutes} min")
        } else {
            "under a minute".to_string()
        };
        let text = format!(
            "Away from {} to {} ({span}). Missed: {}. They are listed, not replayed; only risk under ten minutes old was spoken.",
            &clock(notice.from_ms)[..5],
            &clock(notice.to_ms)[..5],
            counts.join(", "),
        );
        Some(
            h_flex()
                .id("sq-notice")
                .px_3()
                .py_2()
                .gap_3()
                .bg(Palette::amber_ground())
                .border_1()
                .border_color(Palette::amber_line())
                .rounded(px(8.))
                .text_size(px(13.))
                .text_color(Palette::amber_text())
                // The text wraps; the button keeps its place.
                .child(div().flex_1().min_w_0().child(text))
                .child(
                    div().flex_shrink_0().child(
                        Button::new("sq-notice-dismiss")
                            .small()
                            .label("Dismiss")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.rules.dismiss_notice();
                                cx.notify();
                            })),
                    ),
                )
                .test_support()
                .into_any_element(),
        )
    }

    fn today(&self, cx: &mut Context<Self>) -> AnyElement {
        let from = day_start((self.clock)());
        let stale = self.rules.stale();
        let rows: Vec<AnyElement> = self
            .rules
            .items()
            .filter(|item| item.entry.time_ms >= from)
            .map(|item| self.row(item, cx))
            .collect();
        let empty = rows.is_empty();
        ui::panel()
            .flex_shrink_0()
            .child(
                h_flex()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .child(ui::heading("TODAY"))
                    .children(stale.then(|| {
                        div()
                            .id("sq-stale")
                            .text_size(px(12.))
                            .text_color(Palette::amber_text())
                            .child("As last read")
                            .test_support()
                    }))
                    .child(div().flex_1())
                    .child(ui::label("Choose an entry to hear it again")),
            )
            .child(
                div()
                    .id("sq-today")
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .children(rows)
                    .children(empty.then(|| {
                        div()
                            .px_4()
                            .py_3()
                            .text_color(Palette::muted())
                            .child("No messages yet today.")
                    })),
            )
            .into_any_element()
    }

    fn row(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let Entry {
            seq,
            topic,
            time_ms,
            text,
            clip,
            ..
        } = item.entry.clone();
        let state = item.state;
        let first_line = text.lines().next().unwrap_or_default().to_string();
        h_flex()
            .id(SharedString::from(format!("entry-{seq}")))
            .px_4()
            .py(px(7.))
            .gap_3()
            .border_t_1()
            .border_color(Palette::line())
            .text_size(px(12.5))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                let commands = this.rules.choose(seq);
                this.act(commands, cx);
            }))
            .child(ui::figure(clock(time_ms), px(12.)).text_color(Palette::muted()))
            .child(
                div()
                    .w(px(58.))
                    .flex_shrink_0()
                    .text_color(topic_colour(topic))
                    .child(topic.name()),
            )
            .child(div().flex_1().min_w_0().truncate().child(first_line))
            .child(
                ui::figure(clip.map(|c| length(c.ms)).unwrap_or_default(), px(12.))
                    .text_color(Palette::muted()),
            )
            // A shape and a word, as well as a colour.
            .child(
                h_flex()
                    .w(px(96.))
                    .flex_shrink_0()
                    .gap(px(6.))
                    .text_color(state_colour(state))
                    .child(div().w(px(14.)).child(state.shape()))
                    .child(state.word()),
            )
            .test_support()
            .into_any_element()
    }
}

impl Render for Squawk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // One column: the panel beside Watcher is too narrow for two.
        v_flex()
            .id("squawk")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .gap_4()
            .children(
                self.notice(cx)
                    .map(|notice| div().flex_shrink_0().child(notice)),
            )
            .children(
                [
                    self.speaking_panel(cx),
                    self.topics_panel(cx),
                    self.today(cx),
                    self.service_panel(cx),
                ]
                // Each keeps its height; the column scrolls.
                .map(|panel| div().flex_shrink_0().child(panel)),
            )
            .test_support()
    }
}

#[cfg(any(test, feature = "shot"))]
impl Squawk {
    /// Stand in for the voice service and the clock.
    pub fn stand_in(
        &mut self,
        fetch: Fetcher,
        set_movers: MoversSetter,
        clock: Rc<dyn Fn() -> u64>,
    ) {
        self.fetch = Some(fetch);
        self.set_movers = Some(set_movers);
        self.clock = clock;
        self.connected = true;
    }

    pub fn set_health(&mut self, health: Health, movers: u8) {
        self.health = Some(health);
        self.movers = Some(movers);
    }
}

#[cfg(test)]
impl Squawk {
    pub fn set_player(&mut self, player: Box<dyn Player>) {
        self.player = player;
    }

    pub fn not_connected(&mut self) {
        self.connected = false;
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }
}

/// `GALATA_DESK_SHOT_STATE=squawk=1`: the section with invented
/// entries in nine of its ten states (Speaking and Replaying never show at
/// once), a notice and a service that fell back twice. No voice service is
/// read and no sound is made.
#[cfg(feature = "shot")]
impl Squawk {
    pub fn stage_for_shot(&mut self, cx: &mut Context<Self>) {
        use galata_desk_core::voice::{Clip, Model, Today};
        let now = now_ms();
        let never: Fetcher = Rc::new(|_, cx| cx.background_spawn(std::future::pending()));
        self.stand_in(never, Rc::new(|n, _| Task::ready(Ok(n))), Rc::new(now_ms));
        let entry = |seq: u64, topic: Topic, ago_s: u64, text: &str, script: &str| Entry {
            seq,
            topic,
            kind: "example".into(),
            time_ms: now - ago_s * 1000,
            text: text.into(),
            script: script.into(),
            speak: true,
            clip: Some(Clip {
                ms: 6000 + seq * 700,
            }),
        };
        let mut unspoken = entry(5, Topic::Markets, 600, "Markets, 14:20", "");
        unspoken.speak = false;
        unspoken.clip = None;
        let mut clipless = entry(
            6,
            Topic::Ops,
            540,
            "host: Data volume 93% used",
            "host: Data volume 93% used.",
        );
        clipless.clip = None;
        self.rules = Rules::new(&Kept {
            off: vec![Topic::Book],
            ..Kept::default()
        });
        // Missed across a gap: the first reading since launch.
        self.rules.arrive(
            vec![
                entry(
                    1,
                    Topic::Markets,
                    1500,
                    "Markets, 14:00",
                    "Quick look at markets.",
                ),
                entry(
                    2,
                    Topic::Risk,
                    1400,
                    "BTC near liquidation on example",
                    "Bitcoin is near liquidation on example.",
                ),
            ],
            now,
        );
        // Then live.
        let commands = self.rules.arrive(
            vec![
                entry(
                    3,
                    Topic::Algos,
                    900,
                    "algo1 bought 15.61 HYPE at 64.04",
                    "Algo one bought 15.61 Hype at 64.04.",
                ),
                entry(
                    4,
                    Topic::Ops,
                    840,
                    "galata-markets recovered",
                    "galata-markets recovered.",
                ),
                unspoken,
                clipless,
                entry(7, Topic::Book, 500, "PnL summary, 14:25", "Book update."),
            ],
            now,
        );
        drop(commands);
        self.rules.finished(3);
        self.rules.skip();
        self.rules.arrive(
            vec![
                entry(
                    8,
                    Topic::Risk,
                    20,
                    "ETH stop-loss filled on example: sold 0.5 at 2,900",
                    "Ether stop-loss filled on example, sold 0.5 at 2,900.",
                ),
                entry(
                    9,
                    Topic::Markets,
                    15,
                    "Markets, 14:30",
                    "Quick look at markets.",
                ),
                entry(
                    10,
                    Topic::Markets,
                    5,
                    "Markets, 14:40",
                    "Quick look at markets. A M D leads, lower by 9.2 percent.",
                ),
                entry(
                    11,
                    Topic::Algos,
                    2,
                    "algo1 sold 15.61 HYPE at 64.40",
                    "Algo one sold 15.61 Hype at 64.40.",
                ),
            ],
            now,
        );
        self.rules.progress(8, 2600);
        self.set_health(
            Health {
                voice_model: Model {
                    state: "ready".into(),
                },
                language_model: Model {
                    state: "ready".into(),
                },
                today: Today {
                    fallbacks: 2,
                    unrecognised: 1,
                    failed_renders: 0,
                },
            },
            3,
        );
        cx.notify();
    }
}
