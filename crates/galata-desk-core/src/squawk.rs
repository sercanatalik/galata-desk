//! **What Squawk plays, and in what order**: the rules, with no window, no
//! sound and no clock of their own.
//!
//! Entries arrive from the voice service's feed; the operator presses
//! things; the player says a clip has finished. Each of those is a method
//! here, and each answers with what the player must now do ([`Command`]).
//! Everything shown in the section is read from this state.
//!
//! The rules:
//!
//! - **risk interrupts**: its clip plays at once, stopping any other, a
//!   replay included. What it stopped does not resume. A second risk clip
//!   waits for the first.
//! - **ops and algos wait their turn**, in order of arrival.
//! - **markets and book speak only the latest**: a newer one replaces an
//!   older one still waiting.
//! - an entry the service marked unspoken, or one with no clip, is listed
//!   and never played by itself; so is one of a topic switched off.
//! - **after a gap** (the Mac slept, the app was closed, the service could
//!   not be reached) only risk clips under ten minutes old are played; the
//!   rest are listed as missed, and a notice says how many.
//! - a replay holds arrivals back, except risk.
//! - with the sound muted, clips pass through as if heard.

use std::collections::VecDeque;

use serde::Deserialize;

use crate::voice::Entry;

/// A risk clip older than this at catch-up is not played.
pub const FRESH_MS: u64 = 10 * 60 * 1000;
/// Longer than this between two readings of the feed is a gap.
pub const GAP_MS: u64 = 30 * 1000;
/// Entries older than this leave the list.
const LISTED_MS: u64 = 36 * 60 * 60 * 1000;

/// The five topics, in the order the section lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    Risk,
    Markets,
    Book,
    Ops,
    Algos,
}

impl Topic {
    pub const ALL: [Topic; 5] = [
        Topic::Risk,
        Topic::Markets,
        Topic::Book,
        Topic::Ops,
        Topic::Algos,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Topic::Risk => "risk",
            Topic::Markets => "markets",
            Topic::Book => "book",
            Topic::Ops => "ops",
            Topic::Algos => "algos",
        }
    }

    /// How the topic is played, in the section's words.
    pub fn rule(self) -> &'static str {
        match self {
            Topic::Risk => "Plays at once, over anything else",
            Topic::Markets | Topic::Book => "Only the latest is spoken",
            Topic::Ops | Topic::Algos => "Each in turn",
        }
    }

    fn index(self) -> usize {
        Topic::ALL.iter().position(|t| *t == self).expect("listed")
    }

    /// Whether only the latest waiting clip of the topic is spoken.
    fn latest_only(self) -> bool {
        matches!(self, Topic::Markets | Topic::Book)
    }
}

/// How one listed entry stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Speaking,
    Next,
    Spoken,
    Replaying,
    Replaced,
    Skipped,
    Unspoken,
    TopicOff,
    Missed,
    NoClip,
}

impl State {
    /// The word shown beside the entry.
    pub fn word(self) -> &'static str {
        match self {
            State::Speaking => "Speaking",
            State::Next => "Next",
            State::Spoken => "Spoken",
            State::Replaying => "Replaying",
            State::Replaced => "Replaced",
            State::Skipped => "Skipped",
            State::Unspoken => "Unspoken",
            State::TopicOff => "Topic off",
            State::Missed => "Missed",
            State::NoClip => "No clip",
        }
    }

    /// The shape shown beside the word, so no state is told by colour alone.
    pub fn shape(self) -> &'static str {
        match self {
            State::Speaking => "▶",
            State::Next => "◷",
            State::Spoken => "✓",
            State::Replaying => "↺",
            State::Replaced => "⇥",
            State::Skipped => "»",
            State::Unspoken => "–",
            State::TopicOff => "○",
            State::Missed => "!",
            State::NoClip => "×",
        }
    }
}

/// A listed entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub entry: Entry,
    pub state: State,
}

/// What the player must do.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Fetch this entry's clip and play it at this volume (0 to 1).
    Play {
        seq: u64,
        volume: f32,
    },
    /// Stop the clip that is playing.
    Stop,
    Pause,
    Resume,
    /// Change the playing clip's volume (0 to 1).
    Volume(f32),
}

/// What is playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Playing {
    pub seq: u64,
    /// An earlier clip the operator chose, not a live one.
    pub replay: bool,
    pub paused: bool,
    /// How far through, in milliseconds, as the player last reported.
    pub at_ms: u64,
}

/// What was missed across a gap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The gap: from the last reading before it to the one after.
    pub from_ms: u64,
    pub to_ms: u64,
    /// How many were missed on each topic, in [`Topic::ALL`]'s order.
    pub missed: [u32; 5],
}

impl Notice {
    pub fn total(&self) -> u32 {
        self.missed.iter().sum()
    }
}

/// What is kept across launches: the switches, the volume and a number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// The topics switched off.
    pub off: Vec<Topic>,
    /// 0 to 100.
    pub volume: u8,
    /// The number of the last entry handled.
    pub last_entry: u64,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            off: Vec::new(),
            volume: 100,
            last_entry: 0,
        }
    }
}

/// Squawk's whole state.
#[derive(Debug, Clone)]
pub struct Squawk {
    /// Every listed entry, oldest first.
    items: Vec<Item>,
    playing: Option<Playing>,
    /// The state the replayed entry returns to.
    replayed_from: Option<State>,
    /// Risk clips waiting, then the others, each in order of arrival.
    risk: VecDeque<u64>,
    waiting: VecDeque<u64>,
    on: [bool; 5],
    /// The switches as they were before Mute all.
    before_mute: Option<[bool; 5]>,
    sound_muted: bool,
    volume: u8,
    last_entry: u64,
    /// When the feed was last read, and whether it has been since launch.
    read_ms: Option<u64>,
    /// The feed could not be read at the last try.
    lost: bool,
    notice: Option<Notice>,
    /// Said once, about the last thing asked: a clip that is gone.
    message: Option<String>,
    /// Where Previous steps back from.
    cursor: Option<u64>,
}

impl Squawk {
    /// As it was left: the switches, the volume and the last entry handled.
    pub fn new(kept: &Kept) -> Self {
        let mut on = [true; 5];
        for topic in &kept.off {
            on[topic.index()] = false;
        }
        Self {
            items: Vec::new(),
            playing: None,
            replayed_from: None,
            risk: VecDeque::new(),
            waiting: VecDeque::new(),
            on,
            before_mute: None,
            sound_muted: false,
            volume: kept.volume.min(100),
            last_entry: kept.last_entry,
            read_ms: None,
            lost: false,
            notice: None,
            message: None,
            cursor: None,
        }
    }

    /// What to keep on disk.
    pub fn kept(&self) -> Kept {
        // While all are muted, the switches kept are the ones to restore.
        let on = self.before_mute.unwrap_or(self.on);
        Kept {
            off: Topic::ALL.into_iter().filter(|t| !on[t.index()]).collect(),
            volume: self.volume,
            last_entry: self.last_entry,
        }
    }

    // ---- what the section shows ----

    /// Every listed entry, newest first.
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().rev()
    }

    pub fn item(&self, seq: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.entry.seq == seq)
    }

    pub fn playing(&self) -> Option<Playing> {
        self.playing
    }

    /// The entry being played.
    pub fn speaking(&self) -> Option<&Item> {
        self.playing.and_then(|p| self.item(p.seq))
    }

    pub fn replaying(&self) -> bool {
        self.playing.is_some_and(|p| p.replay)
    }

    /// How many clips wait.
    pub fn waiting(&self) -> usize {
        self.risk.len() + self.waiting.len()
    }

    pub fn is_on(&self, topic: Topic) -> bool {
        self.on[topic.index()]
    }

    /// Every topic was switched off at once, and can be switched back.
    pub fn all_muted(&self) -> bool {
        self.before_mute.is_some()
    }

    pub fn sound_muted(&self) -> bool {
        self.sound_muted
    }

    pub fn volume(&self) -> u8 {
        self.volume
    }

    pub fn last_entry(&self) -> u64 {
        self.last_entry
    }

    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// When the feed was last read.
    pub fn read_ms(&self) -> Option<u64> {
        self.read_ms
    }

    /// The feed could not be read at the last try: the list is as last read.
    pub fn stale(&self) -> bool {
        self.lost
    }

    // ---- the feed ----

    /// Entries the app already handled in an earlier launch, to list: none
    /// is played. Their states then are not kept, so each is listed by what
    /// the service says of it.
    pub fn earlier(&mut self, entries: Vec<Entry>) {
        for entry in entries {
            if entry.seq > self.last_entry || self.item(entry.seq).is_some() {
                continue;
            }
            let state = match (&entry.clip, entry.speak) {
                (_, false) => State::Unspoken,
                (None, true) => State::NoClip,
                (Some(_), true) => State::Spoken,
            };
            self.items.push(Item { entry, state });
        }
        self.items.sort_by_key(|i| i.entry.seq);
    }

    /// The feed could not be read.
    pub fn unreachable(&mut self) {
        self.lost = true;
    }

    /// The feed was read at `now_ms`, with these entries after the last one
    /// handled, oldest first.
    pub fn arrive(&mut self, entries: Vec<Entry>, now_ms: u64) -> Vec<Command> {
        // A gap: the first reading since launch, one after the service could
        // not be reached, or one long after the last (the Mac slept).
        let gap_from = match self.read_ms {
            None => Some(None),
            Some(last) if self.lost || now_ms.saturating_sub(last) > GAP_MS => Some(Some(last)),
            Some(_) => None,
        };
        self.read_ms = Some(now_ms);
        self.lost = false;
        let entries: Vec<Entry> = entries
            .into_iter()
            .filter(|e| e.seq > self.last_entry)
            .collect();
        self.items.retain(|i| {
            now_ms.saturating_sub(i.entry.time_ms) < LISTED_MS || i.state == State::Speaking
        });
        let Some(newest) = entries.last().map(|e| e.seq) else {
            return Vec::new();
        };
        self.last_entry = newest;
        let mut commands = Vec::new();
        match gap_from {
            Some(from) => {
                let mut missed = [0u32; 5];
                let first_ms = entries.iter().map(|e| e.time_ms).min().unwrap_or(now_ms);
                for entry in entries {
                    let fresh_risk = entry.topic == Topic::Risk
                        && now_ms.saturating_sub(entry.time_ms) < FRESH_MS
                        && self.playable(&entry).is_none();
                    if fresh_risk {
                        self.take_in(entry, &mut commands);
                    } else {
                        missed[entry.topic.index()] += 1;
                        self.items.push(Item {
                            entry,
                            state: State::Missed,
                        });
                    }
                }
                if missed.iter().any(|n| *n > 0) {
                    self.notice = Some(Notice {
                        from_ms: from.unwrap_or(first_ms).min(first_ms),
                        to_ms: now_ms,
                        missed,
                    });
                }
            }
            None => {
                for entry in entries {
                    self.take_in(entry, &mut commands);
                }
            }
        }
        self.advance(&mut commands);
        commands
    }

    /// Why an entry is not played by itself; `None` where it is.
    fn playable(&self, entry: &Entry) -> Option<State> {
        if !entry.speak {
            Some(State::Unspoken)
        } else if entry.clip.is_none() {
            Some(State::NoClip)
        } else if !self.on[entry.topic.index()] {
            Some(State::TopicOff)
        } else {
            None
        }
    }

    /// List one arriving entry, and queue it where it is to be played.
    fn take_in(&mut self, entry: Entry, commands: &mut Vec<Command>) {
        let (seq, topic) = (entry.seq, entry.topic);
        if let Some(state) = self.playable(&entry) {
            self.items.push(Item { entry, state });
            return;
        }
        if self.sound_muted {
            // Through the queue as if heard: Previous steps back from it.
            self.items.push(Item {
                entry,
                state: State::Spoken,
            });
            self.cursor = Some(seq);
            return;
        }
        self.items.push(Item {
            entry,
            state: State::Next,
        });
        if topic == Topic::Risk {
            self.risk.push_back(seq);
            // Risk stops whatever else is playing, a replay included.
            let stops = self
                .playing
                .is_some_and(|p| p.replay || self.topic_of(p.seq) != Some(Topic::Risk));
            if stops {
                self.end_playing(State::Skipped);
                commands.push(Command::Stop);
            }
            return;
        }
        if topic.latest_only() {
            let older: Vec<u64> = self
                .waiting
                .iter()
                .copied()
                .filter(|s| self.topic_of(*s) == Some(topic))
                .collect();
            for seq in older {
                self.waiting.retain(|s| *s != seq);
                self.set_state(seq, State::Replaced);
            }
        }
        self.waiting.push_back(seq);
    }

    fn topic_of(&self, seq: u64) -> Option<Topic> {
        self.item(seq).map(|i| i.entry.topic)
    }

    fn set_state(&mut self, seq: u64, state: State) {
        if let Some(item) = self.items.iter_mut().find(|i| i.entry.seq == seq) {
            item.state = state;
        }
    }

    /// Nothing plays any more: the live clip takes `state`; a replayed one
    /// returns to the state it had.
    fn end_playing(&mut self, state: State) {
        if let Some(playing) = self.playing.take() {
            let state = if playing.replay {
                self.replayed_from.take().unwrap_or(State::Spoken)
            } else {
                state
            };
            self.set_state(playing.seq, state);
        }
    }

    /// Start the next waiting clip where nothing is playing.
    fn advance(&mut self, commands: &mut Vec<Command>) {
        if self.playing.is_some() {
            return;
        }
        let Some(seq) = self.risk.pop_front().or_else(|| self.waiting.pop_front()) else {
            return;
        };
        self.set_state(seq, State::Speaking);
        self.playing = Some(Playing {
            seq,
            replay: false,
            paused: false,
            at_ms: 0,
        });
        self.cursor = Some(seq);
        commands.push(Command::Play {
            seq,
            volume: self.level(),
        });
    }

    fn level(&self) -> f32 {
        if self.sound_muted {
            0.0
        } else {
            f32::from(self.volume) / 100.0
        }
    }

    // ---- the player ----

    /// The player reports how far through the clip it is.
    pub fn progress(&mut self, seq: u64, at_ms: u64) {
        if let Some(playing) = self.playing.as_mut().filter(|p| p.seq == seq) {
            playing.at_ms = at_ms;
        }
    }

    /// The clip played to its end.
    pub fn finished(&mut self, seq: u64) -> Vec<Command> {
        let mut commands = Vec::new();
        if self.playing.is_some_and(|p| p.seq == seq) {
            self.end_playing(State::Spoken);
            self.advance(&mut commands);
        }
        commands
    }

    /// The clip could not be played: `gone` where the service no longer
    /// holds it.
    pub fn failed(&mut self, seq: u64, gone: bool) -> Vec<Command> {
        let mut commands = Vec::new();
        if self.playing.is_some_and(|p| p.seq == seq) {
            self.playing = None;
            self.replayed_from = None;
            self.set_state(seq, State::NoClip);
            if let Some(item) = self.items.iter_mut().find(|i| i.entry.seq == seq) {
                item.entry.clip = None;
            }
            self.message = Some(if gone {
                "That clip is no longer kept.".to_string()
            } else {
                "That clip could not be played.".to_string()
            });
            self.advance(&mut commands);
        }
        commands
    }

    // ---- the operator ----

    pub fn pause(&mut self) -> Vec<Command> {
        match self.playing.as_mut() {
            Some(playing) if !playing.paused => {
                playing.paused = true;
                vec![Command::Pause]
            }
            _ => Vec::new(),
        }
    }

    pub fn resume(&mut self) -> Vec<Command> {
        match self.playing.as_mut() {
            Some(playing) if playing.paused => {
                playing.paused = false;
                vec![Command::Resume]
            }
            _ => Vec::new(),
        }
    }

    /// Stop the playing clip and play the next waiting one.
    pub fn skip(&mut self) -> Vec<Command> {
        let mut commands = Vec::new();
        if self.playing.is_some() {
            self.end_playing(State::Skipped);
            commands.push(Command::Stop);
        }
        self.advance(&mut commands);
        commands
    }

    /// Drop every waiting clip. What is playing plays on.
    pub fn clear(&mut self) {
        let dropped: Vec<u64> = self.risk.drain(..).chain(self.waiting.drain(..)).collect();
        for seq in dropped {
            self.set_state(seq, State::Skipped);
        }
    }

    /// Switch one topic. Its waiting clips are dropped when it goes off, and
    /// its playing clip stops.
    pub fn set_topic(&mut self, topic: Topic, on: bool) -> Vec<Command> {
        // A switch used while all are muted ends the muting: what is shown is
        // then simply the switches.
        self.before_mute = None;
        self.on[topic.index()] = on;
        let mut commands = Vec::new();
        if !on {
            self.drop_topic(topic, &mut commands);
            self.advance(&mut commands);
        }
        commands
    }

    fn drop_topic(&mut self, topic: Topic, commands: &mut Vec<Command>) {
        let dropped: Vec<u64> = self
            .risk
            .iter()
            .chain(self.waiting.iter())
            .copied()
            .filter(|s| self.topic_of(*s) == Some(topic))
            .collect();
        for seq in dropped {
            self.risk.retain(|s| *s != seq);
            self.waiting.retain(|s| *s != seq);
            self.set_state(seq, State::TopicOff);
        }
        let live = self
            .playing
            .is_some_and(|p| !p.replay && self.topic_of(p.seq) == Some(topic));
        if live {
            self.end_playing(State::Skipped);
            commands.push(Command::Stop);
        }
    }

    /// Switch every topic off at once; used again, back to what they were.
    pub fn mute_all(&mut self) -> Vec<Command> {
        let mut commands = Vec::new();
        match self.before_mute.take() {
            Some(before) => self.on = before,
            None => {
                self.before_mute = Some(self.on);
                self.on = [false; 5];
                for topic in Topic::ALL {
                    self.drop_topic(topic, &mut commands);
                }
            }
        }
        commands
    }

    /// Silence the sound, or bring it back. Muted, clips pass as if heard.
    pub fn set_sound_muted(&mut self, muted: bool) -> Vec<Command> {
        self.sound_muted = muted;
        let mut commands = Vec::new();
        if muted {
            // What waits has passed, as if heard.
            let passed: Vec<u64> = self.risk.drain(..).chain(self.waiting.drain(..)).collect();
            for seq in passed {
                self.set_state(seq, State::Spoken);
            }
        }
        if self.playing.is_some() {
            commands.push(Command::Volume(self.level()));
        }
        commands
    }

    pub fn set_volume(&mut self, volume: u8) -> Vec<Command> {
        self.volume = volume.min(100);
        if self.playing.is_some() {
            vec![Command::Volume(self.level())]
        } else {
            Vec::new()
        }
    }

    /// Play a listed entry again.
    pub fn choose(&mut self, seq: u64) -> Vec<Command> {
        self.message = None;
        let Some(item) = self.item(seq) else {
            return Vec::new();
        };
        if item.entry.clip.is_none() {
            self.message = Some(if item.entry.speak {
                "That entry has no clip.".to_string()
            } else {
                "That entry was not spoken, so it has no clip.".to_string()
            });
            return Vec::new();
        }
        let mut commands = Vec::new();
        if self.playing.is_some_and(|p| p.seq == seq) {
            return commands;
        }
        if self.playing.is_some() {
            self.end_playing(State::Skipped);
            commands.push(Command::Stop);
        }
        // A waiting clip chosen is played now, as a replay; it no longer waits.
        self.risk.retain(|s| *s != seq);
        self.waiting.retain(|s| *s != seq);
        let from = match self.item(seq).map(|i| i.state) {
            Some(State::Next) | None => State::Spoken,
            Some(state) => state,
        };
        self.replayed_from = Some(from);
        self.set_state(seq, State::Replaying);
        self.playing = Some(Playing {
            seq,
            replay: true,
            paused: false,
            at_ms: 0,
        });
        self.cursor = Some(seq);
        // A replay is heard even with the sound muted: it was asked for.
        commands.push(Command::Play {
            seq,
            volume: f32::from(self.volume) / 100.0,
        });
        commands
    }

    /// Step back one entry that has a clip, and play it.
    pub fn previous(&mut self) -> Vec<Command> {
        let from = self
            .cursor
            .or_else(|| self.items.last().map(|i| i.entry.seq + 1));
        let Some(from) = from else {
            return Vec::new();
        };
        let earlier = self
            .items
            .iter()
            .rev()
            .find(|i| i.entry.seq < from && i.entry.clip.is_some())
            .map(|i| i.entry.seq);
        match earlier {
            Some(seq) => self.choose(seq),
            None => Vec::new(),
        }
    }

    /// End the replay and play what waits.
    pub fn back_to_live(&mut self) -> Vec<Command> {
        let mut commands = Vec::new();
        if self.replaying() {
            self.end_playing(State::Spoken);
            commands.push(Command::Stop);
        }
        self.cursor = None;
        self.message = None;
        self.advance(&mut commands);
        commands
    }

    /// The notice was read: it is not shown again for that gap.
    pub fn dismiss_notice(&mut self) {
        self.notice = None;
    }
}
