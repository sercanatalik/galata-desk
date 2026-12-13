//! Squawk's rules, a test per scenario of its spec. No window, no sound:
//! entries arrive, the operator acts, the player finishes, and the commands
//! to the player and each entry's state are checked. Texts are invented.

use galata_desk_core::squawk::{Command, FRESH_MS, Kept, Squawk, State, Topic};
use galata_desk_core::voice::{Clip, Entry};

const T0: u64 = 1_800_000_000_000;
const MINUTE: u64 = 60_000;

fn entry(seq: u64, topic: Topic) -> Entry {
    Entry {
        seq,
        topic,
        kind: "example".into(),
        time_ms: T0,
        text: format!("text {seq}"),
        script: format!("script {seq}"),
        speak: true,
        clip: Some(Clip { ms: 4000 }),
    }
}

fn at(mut entry: Entry, time_ms: u64) -> Entry {
    entry.time_ms = time_ms;
    entry
}

fn play(seq: u64) -> Command {
    Command::Play { seq, volume: 1.0 }
}

/// A Squawk that has read the feed once, so what arrives next is live.
fn live() -> Squawk {
    let mut s = Squawk::new(&Kept::default());
    assert!(s.arrive(vec![], T0).is_empty());
    s
}

fn state(s: &Squawk, seq: u64) -> State {
    s.item(seq).unwrap().state
}

#[test]
fn a_clip_of_a_topic_that_is_on_is_played_and_listed_as_it_goes() {
    let mut s = live();
    assert_eq!(s.arrive(vec![entry(1, Topic::Algos)], T0), vec![play(1)]);
    assert_eq!(state(&s, 1), State::Speaking);
    assert_eq!(s.speaking().unwrap().entry.script, "script 1");
    s.progress(1, 1500);
    assert_eq!(s.playing().unwrap().at_ms, 1500);
    assert!(s.finished(1).is_empty());
    assert_eq!((state(&s, 1), s.playing()), (State::Spoken, None));
}

#[test]
fn a_topic_switched_off_is_listed_and_not_played() {
    let mut s = live();
    assert!(s.set_topic(Topic::Book, false).is_empty());
    assert!(s.arrive(vec![entry(1, Topic::Book)], T0).is_empty());
    assert_eq!(state(&s, 1), State::TopicOff);
    assert_eq!(State::TopicOff.word(), "Topic off");
}

#[test]
fn the_switches_are_kept_and_restored() {
    let mut s = live();
    s.set_topic(Topic::Book, false);
    let kept = s.kept();
    assert_eq!(kept.off, vec![Topic::Book]);
    let reopened = Squawk::new(&kept);
    assert!(!reopened.is_on(Topic::Book));
    assert!(
        Topic::ALL
            .into_iter()
            .filter(|t| *t != Topic::Book)
            .all(|t| reopened.is_on(t))
    );
}

#[test]
fn mute_all_then_unmute_restores_the_switches_as_they_were() {
    let mut s = live();
    s.set_topic(Topic::Book, false);
    s.mute_all();
    assert!(s.all_muted() && Topic::ALL.into_iter().all(|t| !s.is_on(t)));
    // Closed while muted, the switches kept are the ones to restore.
    assert_eq!(s.kept().off, vec![Topic::Book]);
    s.mute_all();
    assert!(!s.all_muted() && !s.is_on(Topic::Book));
    assert!(
        Topic::ALL
            .into_iter()
            .filter(|t| *t != Topic::Book)
            .all(|t| s.is_on(t))
    );
}

#[test]
fn a_risk_alert_while_all_are_muted_is_listed_and_not_played() {
    let mut s = live();
    s.mute_all();
    assert!(s.arrive(vec![entry(1, Topic::Risk)], T0).is_empty());
    assert_eq!(state(&s, 1), State::TopicOff, "listed, not hidden");
}

#[test]
fn muting_all_stops_what_plays_and_drops_what_waits() {
    let mut s = live();
    s.arrive(vec![entry(1, Topic::Ops), entry(2, Topic::Algos)], T0);
    assert_eq!(s.mute_all(), vec![Command::Stop]);
    assert_eq!(
        (state(&s, 1), state(&s, 2), s.waiting()),
        (State::Skipped, State::TopicOff, 0)
    );
}

#[test]
fn a_liquidation_stops_a_market_update_which_does_not_resume() {
    let mut s = live();
    assert_eq!(s.arrive(vec![entry(1, Topic::Markets)], T0), vec![play(1)]);
    assert_eq!(
        s.arrive(vec![entry(2, Topic::Risk)], T0),
        vec![Command::Stop, play(2)]
    );
    assert_eq!(
        (state(&s, 1), state(&s, 2)),
        (State::Skipped, State::Speaking)
    );
    assert!(
        s.finished(2).is_empty(),
        "the market update does not resume"
    );
    assert_eq!(s.playing(), None);
}

#[test]
fn a_second_risk_alert_waits_for_the_first() {
    let mut s = live();
    assert_eq!(s.arrive(vec![entry(1, Topic::Risk)], T0), vec![play(1)]);
    assert!(s.arrive(vec![entry(2, Topic::Risk)], T0).is_empty());
    assert_eq!(state(&s, 2), State::Next);
    assert_eq!(s.finished(1), vec![play(2)]);
}

#[test]
fn risk_goes_ahead_of_what_waits() {
    let mut s = live();
    s.arrive(vec![entry(1, Topic::Risk), entry(2, Topic::Algos)], T0);
    assert!(s.arrive(vec![entry(3, Topic::Risk)], T0).is_empty());
    assert_eq!(s.finished(1), vec![play(3)]);
    assert_eq!(s.finished(3), vec![play(2)]);
}

#[test]
fn three_algo_trades_play_in_order_of_arrival() {
    let mut s = live();
    s.arrive(vec![entry(1, Topic::Ops)], T0);
    assert!(
        s.arrive(
            vec![
                entry(2, Topic::Algos),
                entry(3, Topic::Algos),
                entry(4, Topic::Algos)
            ],
            T0
        )
        .is_empty()
    );
    assert_eq!(s.waiting(), 3);
    assert_eq!(s.finished(1), vec![play(2)]);
    assert_eq!(s.finished(2), vec![play(3)]);
    assert_eq!(s.finished(3), vec![play(4)]);
}

#[test]
fn a_newer_market_update_replaces_one_still_waiting() {
    let mut s = live();
    s.arrive(
        vec![
            entry(1, Topic::Ops),
            entry(2, Topic::Markets),
            entry(3, Topic::Book),
        ],
        T0,
    );
    assert!(s.arrive(vec![entry(4, Topic::Markets)], T0).is_empty());
    assert_eq!((state(&s, 2), state(&s, 4)), (State::Replaced, State::Next));
    assert_eq!(
        state(&s, 3),
        State::Next,
        "the book's clip is another topic's"
    );
    assert_eq!(s.finished(1), vec![play(3)]);
    assert_eq!(s.finished(3), vec![play(4)]);
    // One that is already playing is not replaced.
    assert!(s.arrive(vec![entry(5, Topic::Markets)], T0).is_empty());
    assert_eq!((state(&s, 4), state(&s, 5)), (State::Speaking, State::Next));
}

#[test]
fn an_unspoken_entry_and_one_without_a_clip_are_listed_and_not_played() {
    let mut s = live();
    let mut unspoken = entry(1, Topic::Markets);
    unspoken.speak = false;
    unspoken.clip = None;
    let mut clipless = entry(2, Topic::Risk);
    clipless.clip = None;
    assert!(s.arrive(vec![unspoken, clipless], T0).is_empty());
    assert_eq!(
        (state(&s, 1), state(&s, 2)),
        (State::Unspoken, State::NoClip)
    );
    assert_eq!(s.item(1).unwrap().entry.text, "text 1");
}

#[test]
fn pause_and_resume() {
    let mut s = live();
    s.arrive(vec![entry(1, Topic::Ops)], T0);
    assert_eq!(s.pause(), vec![Command::Pause]);
    assert!(s.pause().is_empty());
    assert!(s.playing().unwrap().paused);
    // What arrives while paused waits.
    assert!(s.arrive(vec![entry(2, Topic::Algos)], T0).is_empty());
    assert_eq!(s.resume(), vec![Command::Resume]);
    assert!(s.resume().is_empty());
}

#[test]
fn skip_stops_the_playing_clip_and_plays_the_waiting_one() {
    let mut s = live();
    s.arrive(vec![entry(1, Topic::Ops), entry(2, Topic::Algos)], T0);
    assert_eq!(s.skip(), vec![Command::Stop, play(2)]);
    assert_eq!(
        (state(&s, 1), state(&s, 2)),
        (State::Skipped, State::Speaking)
    );
    assert_eq!(s.skip(), vec![Command::Stop]);
    assert!(s.skip().is_empty());
}

#[test]
fn clear_queue_drops_every_waiting_clip_as_skipped() {
    let mut s = live();
    s.arrive(vec![entry(1, Topic::Ops)], T0);
    s.arrive(
        vec![
            entry(2, Topic::Algos),
            entry(3, Topic::Risk),
            entry(4, Topic::Book),
        ],
        T0,
    );
    // Risk interrupted entry 1 and is playing; 2 and 4 wait. One more:
    s.arrive(vec![entry(5, Topic::Ops)], T0);
    assert_eq!(s.waiting(), 3);
    s.clear();
    assert_eq!(
        (state(&s, 2), state(&s, 4), state(&s, 5)),
        (State::Skipped, State::Skipped, State::Skipped)
    );
    assert_eq!(state(&s, 3), State::Speaking, "what is playing plays on");
    assert!(s.finished(3).is_empty());
}

#[test]
fn with_the_sound_muted_a_clip_passes_as_if_heard() {
    let mut s = live();
    assert!(s.set_sound_muted(true).is_empty());
    assert!(s.arrive(vec![entry(1, Topic::Algos)], T0).is_empty());
    assert_eq!(state(&s, 1), State::Spoken);
    // Muted while a clip plays: it goes silent and finishes, and what
    // waited has passed.
    let mut s = live();
    s.arrive(vec![entry(1, Topic::Ops), entry(2, Topic::Algos)], T0);
    assert_eq!(s.set_sound_muted(true), vec![Command::Volume(0.0)]);
    assert_eq!(state(&s, 2), State::Spoken);
    assert!(s.finished(1).is_empty());
    assert_eq!(s.set_sound_muted(false), vec![]);
    assert_eq!(s.arrive(vec![entry(3, Topic::Algos)], T0), vec![play(3)]);
}

#[test]
fn the_volume_is_adjustable_and_kept() {
    let mut s = live();
    assert!(s.set_volume(40).is_empty());
    assert_eq!(
        s.arrive(vec![entry(1, Topic::Ops)], T0),
        vec![Command::Play {
            seq: 1,
            volume: 0.4
        }]
    );
    assert_eq!(s.set_volume(70), vec![Command::Volume(0.7)]);
    assert_eq!(s.kept().volume, 70);
    assert_eq!(Squawk::new(&s.kept()).volume(), 70);
    s.set_volume(250);
    assert_eq!(s.volume(), 100);
}

#[test]
fn every_state_has_its_own_word_and_shape() {
    let all = [
        State::Speaking,
        State::Next,
        State::Spoken,
        State::Replaying,
        State::Replaced,
        State::Skipped,
        State::Unspoken,
        State::TopicOff,
        State::Missed,
        State::NoClip,
    ];
    let words: std::collections::HashSet<_> = all.iter().map(|s| s.word()).collect();
    let shapes: std::collections::HashSet<_> = all.iter().map(|s| s.shape()).collect();
    assert_eq!(
        (words.len(), shapes.len()),
        (10, 10),
        "told apart without colour"
    );
    assert_ne!(State::Speaking.shape(), State::Spoken.shape());
}

#[test]
fn the_list_is_newest_first() {
    let mut s = live();
    s.arrive(
        vec![
            entry(1, Topic::Ops),
            entry(2, Topic::Algos),
            entry(3, Topic::Risk),
        ],
        T0,
    );
    assert_eq!(
        s.items().map(|i| i.entry.seq).collect::<Vec<_>>(),
        vec![3, 2, 1]
    );
}

#[test]
fn choosing_a_spoken_entry_replays_it() {
    let mut s = live();
    s.arrive(vec![entry(1, Topic::Ops)], T0);
    s.finished(1);
    assert_eq!(s.choose(1), vec![play(1)]);
    assert!(s.replaying());
    assert_eq!(state(&s, 1), State::Replaying);
    assert!(s.finished(1).is_empty());
    assert_eq!(
        (state(&s, 1), s.replaying()),
        (State::Spoken, false),
        "back to what it was"
    );
}

#[test]
fn previous_twice_plays_the_clip_two_entries_back() {
    let mut s = live();
    for seq in 1..=3 {
        s.arrive(vec![entry(seq, Topic::Ops)], T0);
        s.finished(seq);
    }
    // The newest clip, 3, is showing.
    assert_eq!(s.previous(), vec![play(2)]);
    assert_eq!(s.previous(), vec![Command::Stop, play(1)]);
    assert_eq!(state(&s, 2), State::Spoken);
    assert!(s.previous().is_empty(), "nothing earlier");
}

#[test]
fn previous_steps_over_an_entry_without_a_clip() {
    let mut s = live();
    let mut unspoken = entry(2, Topic::Markets);
    unspoken.speak = false;
    unspoken.clip = None;
    s.arrive(vec![entry(1, Topic::Ops)], T0);
    s.finished(1);
    s.arrive(vec![unspoken, entry(3, Topic::Ops)], T0);
    s.finished(3);
    assert_eq!(s.previous(), vec![play(1)]);
}

#[test]
fn back_to_live_stops_the_replay_and_plays_what_waits() {
    let mut s = live();
    s.arrive(vec![entry(1, Topic::Ops)], T0);
    s.finished(1);
    s.choose(1);
    assert!(
        s.arrive(vec![entry(2, Topic::Algos)], T0).is_empty(),
        "arrivals wait during a replay"
    );
    assert_eq!(state(&s, 2), State::Next);
    assert_eq!(s.back_to_live(), vec![Command::Stop, play(2)]);
    assert_eq!((state(&s, 1), s.replaying()), (State::Spoken, false));
}

#[test]
fn an_algo_trade_during_a_replay_plays_after_it_ends() {
    let mut s = live();
    s.arrive(vec![entry(1, Topic::Ops)], T0);
    s.finished(1);
    s.choose(1);
    assert!(s.arrive(vec![entry(2, Topic::Algos)], T0).is_empty());
    assert_eq!(s.finished(1), vec![play(2)]);
}

#[test]
fn risk_interrupts_a_replay() {
    let mut s = live();
    s.arrive(vec![entry(1, Topic::Ops)], T0);
    s.finished(1);
    s.choose(1);
    assert_eq!(
        s.arrive(vec![entry(2, Topic::Risk)], T0),
        vec![Command::Stop, play(2)]
    );
    assert_eq!((state(&s, 1), s.replaying()), (State::Spoken, false));
}

#[test]
fn a_clip_that_is_gone_says_so_and_plays_nothing() {
    let mut s = live();
    s.arrive(vec![entry(1, Topic::Ops)], T0);
    s.finished(1);
    assert_eq!(s.choose(1), vec![play(1)]);
    // The player asks for the clip; the service no longer holds it.
    assert!(s.failed(1, true).is_empty());
    assert_eq!(s.message(), Some("That clip is no longer kept."));
    assert_eq!((s.playing(), state(&s, 1)), (None, State::NoClip));
    // Chosen again, it is not asked for again.
    assert!(s.choose(1).is_empty());
    assert!(s.message().is_some());
}

#[test]
fn a_live_clip_that_cannot_be_played_gives_way_to_the_next() {
    let mut s = live();
    s.arrive(vec![entry(1, Topic::Ops), entry(2, Topic::Algos)], T0);
    assert_eq!(s.failed(1, false), vec![play(2)]);
    assert_eq!(state(&s, 1), State::NoClip);
}

#[test]
fn waking_after_half_an_hour_lists_what_was_missed_and_plays_nothing_old() {
    let mut s = live();
    let wake = T0 + 30 * MINUTE;
    let missed = vec![
        at(entry(1, Topic::Risk), T0 + 5 * MINUTE),
        at(entry(2, Topic::Markets), T0 + 10 * MINUTE),
        at(entry(3, Topic::Markets), T0 + 15 * MINUTE),
        at(entry(4, Topic::Book), T0 + 16 * MINUTE),
        at(entry(5, Topic::Markets), T0 + 19 * MINUTE),
    ];
    assert!(
        s.arrive(missed, wake).is_empty(),
        "nothing older than ten minutes is played"
    );
    assert!((1..=5).all(|seq| state(&s, seq) == State::Missed));
    let notice = s.notice().unwrap();
    assert_eq!((notice.from_ms, notice.to_ms), (T0, wake));
    assert_eq!(
        notice.missed,
        [1, 3, 1, 0, 0],
        "risk, markets, book, ops, algos"
    );
    assert_eq!(notice.total(), 5);
    // Live again: the next arrival plays.
    assert_eq!(
        s.arrive(vec![at(entry(6, Topic::Markets), wake + 1000)], wake + 2000),
        vec![play(6)]
    );
}

#[test]
fn a_fresh_risk_alert_at_wake_is_played() {
    let mut s = live();
    let wake = T0 + 30 * MINUTE;
    let commands = s.arrive(
        vec![
            at(entry(1, Topic::Markets), wake - 3 * MINUTE),
            at(entry(2, Topic::Risk), wake - 2 * MINUTE),
            at(entry(3, Topic::Risk), wake - FRESH_MS),
            at(entry(4, Topic::Algos), wake - MINUTE),
        ],
        wake,
    );
    assert_eq!(commands, vec![play(2)]);
    assert_eq!(
        (state(&s, 1), state(&s, 3), state(&s, 4)),
        (State::Missed, State::Missed, State::Missed)
    );
    assert_eq!(s.notice().unwrap().missed, [1, 1, 0, 0, 1]);
}

#[test]
fn a_fresh_risk_alert_of_a_topic_switched_off_is_missed_not_played() {
    let mut s = live();
    s.set_topic(Topic::Risk, false);
    let wake = T0 + 30 * MINUTE;
    assert!(
        s.arrive(vec![at(entry(1, Topic::Risk), wake - MINUTE)], wake)
            .is_empty()
    );
    assert_eq!(state(&s, 1), State::Missed);
}

#[test]
fn the_notice_is_dismissed_for_that_gap() {
    let mut s = live();
    let wake = T0 + 30 * MINUTE;
    s.arrive(vec![at(entry(1, Topic::Markets), T0 + MINUTE)], wake);
    assert!(s.notice().is_some());
    s.dismiss_notice();
    assert!(s.notice().is_none());
    // Later live arrivals do not bring it back.
    s.arrive(vec![at(entry(2, Topic::Markets), wake + 1000)], wake + 2000);
    assert!(s.notice().is_none());
    assert_eq!(
        state(&s, 1),
        State::Missed,
        "the entries stay listed as missed"
    );
}

#[test]
fn after_the_service_could_not_be_reached_what_arrived_meanwhile_is_missed() {
    let mut s = live();
    s.unreachable();
    assert!(s.stale());
    // Reached again five seconds later: short, but a gap all the same.
    let back = T0 + 5000;
    assert!(
        s.arrive(vec![at(entry(1, Topic::Algos), T0 + 2000)], back)
            .is_empty()
    );
    assert_eq!((state(&s, 1), s.stale()), (State::Missed, false));
}

#[test]
fn reopening_asks_after_the_last_entry_and_never_plays_it_again() {
    let mut s = live();
    s.arrive(vec![entry(300, Topic::Ops)], T0);
    s.finished(300);
    let kept = s.kept();
    assert_eq!(kept.last_entry, 300);
    let mut reopened = Squawk::new(&kept);
    assert_eq!(
        reopened.last_entry(),
        300,
        "the feed is asked for what follows 300"
    );
    // Even handed entry 300 again, it is neither listed twice nor played.
    assert!(
        reopened
            .arrive(vec![entry(300, Topic::Ops)], T0 + MINUTE)
            .is_empty()
    );
    assert!(reopened.item(300).is_none());
    // What arrived while the app was closed is missed, not played.
    assert!(reopened.arrive(vec![], T0 + MINUTE).is_empty());
}

#[test]
fn what_arrived_while_the_app_was_closed_is_missed_except_fresh_risk() {
    let mut s = Squawk::new(&Kept {
        last_entry: 300,
        ..Kept::default()
    });
    let open = T0 + 60 * MINUTE;
    let commands = s.arrive(
        vec![
            at(entry(301, Topic::Algos), T0),
            at(entry(302, Topic::Risk), open - MINUTE),
        ],
        open,
    );
    assert_eq!(commands, vec![play(302)]);
    assert_eq!(state(&s, 301), State::Missed);
    // No reading before the gap: it is counted from the first missed entry.
    assert_eq!(
        (s.notice().unwrap().from_ms, s.notice().unwrap().to_ms),
        (T0, open)
    );
    assert_eq!(s.kept().last_entry, 302);
}

#[test]
fn entries_handled_in_an_earlier_launch_are_listed_and_not_played() {
    let mut s = Squawk::new(&Kept {
        last_entry: 3,
        ..Kept::default()
    });
    let mut unspoken = entry(2, Topic::Markets);
    unspoken.speak = false;
    unspoken.clip = None;
    s.earlier(vec![
        entry(1, Topic::Ops),
        unspoken,
        entry(3, Topic::Risk),
        entry(4, Topic::Risk),
    ]);
    assert_eq!(
        s.items()
            .map(|i| (i.entry.seq, i.state))
            .collect::<Vec<_>>(),
        vec![(3, State::Spoken), (2, State::Unspoken), (1, State::Spoken)]
    );
    assert_eq!(s.playing(), None);
    // One of them can be played again.
    assert_eq!(s.choose(1), vec![play(1)]);
}

#[test]
fn a_topic_switched_off_drops_its_waiting_clips_and_stops_its_own() {
    let mut s = live();
    s.arrive(
        vec![
            entry(1, Topic::Algos),
            entry(2, Topic::Algos),
            entry(3, Topic::Ops),
        ],
        T0,
    );
    assert_eq!(
        s.set_topic(Topic::Algos, false),
        vec![Command::Stop, play(3)]
    );
    assert_eq!(
        (state(&s, 1), state(&s, 2)),
        (State::Skipped, State::TopicOff)
    );
}
