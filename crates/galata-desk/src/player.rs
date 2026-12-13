//! What plays a clip.
//!
//! Squawk's rules decide what is played ([`galata_desk_core::squawk`]);
//! this only makes the sound. On macOS it is `AVAudioPlayer`, given the
//! clip's bytes from memory: no clip is ever written to disk. The headless
//! tests use a stand-in that makes none.

/// One clip at a time.
pub trait Player {
    /// Play this clip (AAC in an MPEG-4 file) from its start, at a volume
    /// from 0 to 1, in place of any other.
    fn play(&mut self, clip: &[u8], volume: f32) -> Result<(), String>;
    fn stop(&mut self);
    fn pause(&mut self);
    fn resume(&mut self);
    fn set_volume(&mut self, volume: f32);
    /// How far through the clip it is, in milliseconds, and whether it has
    /// played to its end; `None` when no clip is loaded.
    fn at(&self) -> Option<(u64, bool)>;
}

/// A player that makes no sound and never finishes: where there is no
/// audio to play with.
#[cfg(not(all(target_os = "macos", not(test), not(feature = "shot"))))]
#[derive(Default)]
pub struct Silent;

#[cfg(not(all(target_os = "macos", not(test), not(feature = "shot"))))]
impl Player for Silent {
    fn play(&mut self, _: &[u8], _: f32) -> Result<(), String> {
        Err("this build cannot play audio".into())
    }
    fn stop(&mut self) {}
    fn pause(&mut self) {}
    fn resume(&mut self) {}
    fn set_volume(&mut self, _: f32) {}
    fn at(&self) -> Option<(u64, bool)> {
        None
    }
}

#[cfg(all(target_os = "macos", not(test), not(feature = "shot")))]
pub use mac::AvPlayer;

#[cfg(all(target_os = "macos", not(test), not(feature = "shot")))]
mod mac {
    use objc2::AnyThread;
    use objc2::rc::Retained;
    use objc2_avf_audio::AVAudioPlayer;
    use objc2_foundation::NSData;

    use super::Player;

    /// `AVAudioPlayer`, used from the main thread only.
    #[derive(Default)]
    pub struct AvPlayer {
        playing: Option<Retained<AVAudioPlayer>>,
        paused: bool,
    }

    #[allow(unused_unsafe)]
    impl Player for AvPlayer {
        fn play(&mut self, clip: &[u8], volume: f32) -> Result<(), String> {
            self.stop();
            let data = NSData::with_bytes(clip);
            // SAFETY: the data is valid for the call, which copies what it keeps.
            let player =
                unsafe { AVAudioPlayer::initWithData_error(AVAudioPlayer::alloc(), &data) }
                    .map_err(|_| "the clip is not audio this Mac can play".to_string())?;
            // SAFETY: a player just made, used on this thread.
            let started = unsafe {
                player.setVolume(volume);
                player.prepareToPlay();
                player.play()
            };
            if !started {
                return Err("the Mac did not start the clip".into());
            }
            self.playing = Some(player);
            self.paused = false;
            Ok(())
        }

        fn stop(&mut self) {
            if let Some(player) = self.playing.take() {
                // SAFETY: the player is ours and used on this thread.
                unsafe { player.stop() };
            }
            self.paused = false;
        }

        fn pause(&mut self) {
            if let Some(player) = &self.playing {
                // SAFETY: as above.
                unsafe { player.pause() };
                self.paused = true;
            }
        }

        fn resume(&mut self) {
            if let Some(player) = &self.playing {
                // SAFETY: as above.
                unsafe { player.play() };
                self.paused = false;
            }
        }

        fn set_volume(&mut self, volume: f32) {
            if let Some(player) = &self.playing {
                // SAFETY: as above.
                unsafe { player.setVolume(volume) };
            }
        }

        fn at(&self) -> Option<(u64, bool)> {
            let player = self.playing.as_ref()?;
            // SAFETY: as above.
            let (seconds, playing) = unsafe { (player.currentTime(), player.isPlaying()) };
            Some(((seconds.max(0.0) * 1000.0) as u64, !playing && !self.paused))
        }
    }
}
