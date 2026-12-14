use std::collections::BTreeSet;

use crate::component::Component;
use crate::error::{SdkError, SdkResult};
use crate::identity::PlayerId;
use crate::pdc::NamespacedKey;
use crate::spatial::Location;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum SoundCategory {
    Master,
    Music,
    Records,
    Weather,
    Blocks,
    Hostile,
    Neutral,
    Players,
    Ambient,
    Voice,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Sound {
    pub key: NamespacedKey,
    pub category: SoundCategory,
    pub volume: f32,
    pub pitch: f32,
}

impl Sound {
    pub fn new(
        key: NamespacedKey,
        category: SoundCategory,
        volume: f32,
        pitch: f32,
    ) -> SdkResult<Self> {
        if !volume.is_finite() || volume < 0.0 {
            return Err(SdkError::InvalidArgument(format!(
                "invalid sound volume: {volume}"
            )));
        }
        if !pitch.is_finite() || pitch < 0.0 {
            return Err(SdkError::InvalidArgument(format!(
                "invalid sound pitch: {pitch}"
            )));
        }
        Ok(Self {
            key,
            category,
            volume,
            pitch,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Particle {
    pub key: NamespacedKey,
    pub count: u32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub offset_z: f32,
    pub speed: f32,
}

impl Particle {
    pub fn new(
        key: NamespacedKey,
        count: u32,
        offset_x: f32,
        offset_y: f32,
        offset_z: f32,
        speed: f32,
    ) -> Self {
        Self {
            key,
            count,
            offset_x,
            offset_y,
            offset_z,
            speed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Title {
    pub title: Component,
    pub subtitle: Component,
    pub fade_in_ticks: u32,
    pub stay_ticks: u32,
    pub fade_out_ticks: u32,
}

impl Title {
    pub fn new(
        title: Component,
        subtitle: Component,
        fade_in_ticks: u32,
        stay_ticks: u32,
        fade_out_ticks: u32,
    ) -> Self {
        Self {
            title,
            subtitle,
            fade_in_ticks,
            stay_ticks,
            fade_out_ticks,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum BossBarColor {
    Pink,
    Blue,
    Red,
    Green,
    Yellow,
    Purple,
    White,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum BossBarStyle {
    Progress,
    Notched6,
    Notched10,
    Notched12,
    Notched20,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum BossBarFlag {
    DarkenScreen,
    PlayBossMusic,
    CreateWorldFog,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RawBossBar"))]
pub struct BossBar {
    title: Component,
    color: BossBarColor,
    style: BossBarStyle,
    progress: f32,
    #[cfg_attr(feature = "serde", serde(default))]
    flags: BTreeSet<BossBarFlag>,
}

fn validate_progress(progress: f32) -> SdkResult<()> {
    if progress.is_finite() && (0.0..=1.0).contains(&progress) {
        Ok(())
    } else {
        Err(SdkError::InvalidProgress(progress.to_string()))
    }
}

impl BossBar {
    pub fn new(
        title: Component,
        color: BossBarColor,
        style: BossBarStyle,
        progress: f32,
    ) -> SdkResult<Self> {
        validate_progress(progress)?;
        Ok(Self {
            title,
            color,
            style,
            progress,
            flags: BTreeSet::new(),
        })
    }

    pub fn title(&self) -> &Component {
        &self.title
    }

    pub fn set_title(&mut self, title: Component) {
        self.title = title;
    }

    pub fn color(&self) -> BossBarColor {
        self.color
    }

    pub fn set_color(&mut self, color: BossBarColor) {
        self.color = color;
    }

    pub fn style(&self) -> BossBarStyle {
        self.style
    }

    pub fn set_style(&mut self, style: BossBarStyle) {
        self.style = style;
    }

    pub fn progress(&self) -> f32 {
        self.progress
    }

    pub fn set_progress(&mut self, progress: f32) -> SdkResult<()> {
        validate_progress(progress)?;
        self.progress = progress;
        Ok(())
    }

    pub fn add_flag(&mut self, flag: BossBarFlag) -> bool {
        self.flags.insert(flag)
    }

    pub fn remove_flag(&mut self, flag: BossBarFlag) -> bool {
        self.flags.remove(&flag)
    }

    pub fn has_flag(&self, flag: BossBarFlag) -> bool {
        self.flags.contains(&flag)
    }

    pub fn flags(&self) -> &BTreeSet<BossBarFlag> {
        &self.flags
    }
}

pub trait FeedbackSink {
    fn send_action_bar(&mut self, player: PlayerId, text: &Component);
    fn send_title(&mut self, player: PlayerId, title: &Title);
    fn play_sound(&mut self, player: PlayerId, sound: &Sound);
    fn spawn_particle(&mut self, location: &Location, particle: &Particle);
    fn show_boss_bar(&mut self, player: PlayerId, bar: &BossBar);
}

/// The two chat delivery paths a plugin actually uses: one player, or everyone.
///
/// [`Player::send_component`](crate::player::Player::send_component) and
/// [`ServerContext::broadcast`](crate::server::ServerContext::broadcast) already
/// exist on their live views; this trait is the capability symbol that names
/// both together, so a host can expose one object that answers "who receives a
/// chat message" and a mock can record the same traffic.
pub trait MessageDelivery {
    /// Sends `message` to one online player.
    fn send_component(&mut self, player: PlayerId, message: &Component);

    /// Sends `message` to every online player.
    fn broadcast(&mut self, message: &Component);
}

/// A [`MessageDelivery`] that records instead of sending.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordingMessageDelivery {
    direct: Vec<(PlayerId, Component)>,
    broadcasts: Vec<Component>,
}

impl RecordingMessageDelivery {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn direct(&self) -> &[(PlayerId, Component)] {
        &self.direct
    }

    pub fn broadcasts(&self) -> &[Component] {
        &self.broadcasts
    }

    pub fn clear(&mut self) {
        self.direct.clear();
        self.broadcasts.clear();
    }

    pub fn len(&self) -> usize {
        self.direct.len() + self.broadcasts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.direct.is_empty() && self.broadcasts.is_empty()
    }
}

impl MessageDelivery for RecordingMessageDelivery {
    fn send_component(&mut self, player: PlayerId, message: &Component) {
        self.direct.push((player, message.clone()));
    }

    fn broadcast(&mut self, message: &Component) {
        self.broadcasts.push(message.clone());
    }
}

#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum FeedbackEvent {
    ActionBar {
        player: PlayerId,
        text: Component,
    },
    Title {
        player: PlayerId,
        title: Title,
    },
    Sound {
        player: PlayerId,
        sound: Sound,
    },
    Particle {
        location: Location,
        particle: Particle,
    },
    BossBar {
        player: PlayerId,
        bar: BossBar,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordingFeedbackSink {
    events: Vec<FeedbackEvent>,
}

impl RecordingFeedbackSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn events(&self) -> &[FeedbackEvent] {
        &self.events
    }

    pub fn take_events(&mut self) -> Vec<FeedbackEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn clear(&mut self) {
        self.events.clear();
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

impl FeedbackSink for RecordingFeedbackSink {
    fn send_action_bar(&mut self, player: PlayerId, text: &Component) {
        self.events.push(FeedbackEvent::ActionBar {
            player,
            text: text.clone(),
        });
    }

    fn send_title(&mut self, player: PlayerId, title: &Title) {
        self.events.push(FeedbackEvent::Title {
            player,
            title: title.clone(),
        });
    }

    fn play_sound(&mut self, player: PlayerId, sound: &Sound) {
        self.events.push(FeedbackEvent::Sound {
            player,
            sound: sound.clone(),
        });
    }

    fn spawn_particle(&mut self, location: &Location, particle: &Particle) {
        self.events.push(FeedbackEvent::Particle {
            location: location.clone(),
            particle: particle.clone(),
        });
    }

    fn show_boss_bar(&mut self, player: PlayerId, bar: &BossBar) {
        self.events.push(FeedbackEvent::BossBar {
            player,
            bar: bar.clone(),
        });
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
struct RawBossBar {
    title: Component,
    color: BossBarColor,
    style: BossBarStyle,
    progress: f32,
    #[serde(default)]
    flags: BTreeSet<BossBarFlag>,
}

#[cfg(feature = "serde")]
impl TryFrom<RawBossBar> for BossBar {
    type Error = SdkError;

    fn try_from(raw: RawBossBar) -> Result<Self, Self::Error> {
        let mut bar = Self::new(raw.title, raw.color, raw.style, raw.progress)?;
        bar.flags = raw.flags;
        Ok(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::WorldId;

    #[test]
    fn boss_bar_valid_progress_oracle_cases() {
        for value in [0.0_f32, 0.5_f32, 1.0_f32] {
            let bar = BossBar::new(
                Component::text("Boss"),
                BossBarColor::Red,
                BossBarStyle::Progress,
                value,
            );
            assert!(bar.is_ok(), "expected valid progress for {value}");
            if let Ok(mut b) = bar {
                assert_eq!(b.progress(), value);
                assert!(b.set_progress(value).is_ok());
            }
        }
    }

    #[test]
    fn boss_bar_invalid_progress_oracle_cases() {
        let invalid_values = [
            -0.001_f32,
            -0.01_f32,
            1.001_f32,
            1.01_f32,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ];

        for value in invalid_values {
            let err = BossBar::new(
                Component::text("Boss"),
                BossBarColor::Purple,
                BossBarStyle::Notched10,
                value,
            );
            assert!(
                matches!(err, Err(SdkError::InvalidProgress(_))),
                "expected InvalidProgress for {value}"
            );
        }

        let bar = BossBar::new(
            Component::text("Boss"),
            BossBarColor::Blue,
            BossBarStyle::Notched6,
            0.5,
        );
        assert!(bar.is_ok());
        if let Ok(mut b) = bar {
            for value in invalid_values {
                let res = b.set_progress(value);
                assert!(
                    matches!(res, Err(SdkError::InvalidProgress(_))),
                    "expected set_progress InvalidProgress for {value}"
                );
                assert_eq!(b.progress(), 0.5);
            }
        }
    }

    #[test]
    fn boss_bar_mutators() {
        let bar = BossBar::new(
            Component::text("Phase 1"),
            BossBarColor::Green,
            BossBarStyle::Notched12,
            0.25,
        );
        assert!(bar.is_ok());
        if let Ok(mut b) = bar {
            b.set_title(Component::text("Phase 2"));
            b.set_color(BossBarColor::Yellow);
            b.set_style(BossBarStyle::Notched20);
            assert!(b.set_progress(0.75).is_ok());

            assert_eq!(b.title(), &Component::text("Phase 2"));
            assert_eq!(b.color(), BossBarColor::Yellow);
            assert_eq!(b.style(), BossBarStyle::Notched20);
            assert_eq!(b.progress(), 0.75);
        }
    }

    #[test]
    fn sound_validation() {
        let key = match NamespacedKey::minecraft("entity.experience_orb.pickup") {
            Ok(k) => k,
            Err(e) => panic!("unexpected key error: {e}"),
        };

        let ok = Sound::new(key.clone(), SoundCategory::Players, 1.0, 1.0);
        assert!(ok.is_ok());
        let zero = Sound::new(key.clone(), SoundCategory::Master, 0.0, 0.0);
        assert!(zero.is_ok());

        for bad in [-0.1_f32, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let err_vol = Sound::new(key.clone(), SoundCategory::Ambient, bad, 1.0);
            assert!(matches!(err_vol, Err(SdkError::InvalidArgument(_))));

            let err_pitch = Sound::new(key.clone(), SoundCategory::Ambient, 1.0, bad);
            assert!(matches!(err_pitch, Err(SdkError::InvalidArgument(_))));
        }
    }

    #[test]
    fn recording_feedback_sink_records_all_events() {
        let player = PlayerId(42);
        let world = match WorldId::new("world") {
            Ok(w) => w,
            Err(e) => panic!("unexpected world id error: {e}"),
        };
        let location = Location::new(world, 1.0, 64.0, -2.5, 90.0, 0.0);

        let sound_key = match NamespacedKey::minecraft("block.note_block.pling") {
            Ok(k) => k,
            Err(e) => panic!("unexpected key error: {e}"),
        };
        let sound = match Sound::new(sound_key, SoundCategory::Records, 0.8, 1.2) {
            Ok(s) => s,
            Err(e) => panic!("unexpected sound error: {e}"),
        };

        let particle_key = match NamespacedKey::minecraft("flame") {
            Ok(k) => k,
            Err(e) => panic!("unexpected key error: {e}"),
        };
        let particle = Particle::new(particle_key, 10, 0.2, 0.3, 0.2, 0.05);

        let title = Title::new(
            Component::text("Welcome"),
            Component::text("Sunrise"),
            10,
            70,
            20,
        );

        let bar = match BossBar::new(
            Component::text("Dragon"),
            BossBarColor::Pink,
            BossBarStyle::Progress,
            1.0,
        ) {
            Ok(b) => b,
            Err(e) => panic!("unexpected boss bar error: {e}"),
        };

        let mut sink = RecordingFeedbackSink::new();
        assert!(sink.is_empty());

        sink.send_action_bar(player, &Component::text("Action"));
        sink.send_title(player, &title);
        sink.play_sound(player, &sound);
        sink.spawn_particle(&location, &particle);
        sink.show_boss_bar(player, &bar);

        assert_eq!(sink.len(), 5);
        assert_eq!(
            sink.events(),
            &[
                FeedbackEvent::ActionBar {
                    player,
                    text: Component::text("Action"),
                },
                FeedbackEvent::Title { player, title },
                FeedbackEvent::Sound { player, sound },
                FeedbackEvent::Particle { location, particle },
                FeedbackEvent::BossBar { player, bar },
            ]
        );

        let taken = sink.take_events();
        assert_eq!(taken.len(), 5);
        assert!(sink.is_empty());
    }

    #[test]
    fn recording_message_delivery_records_direct_and_broadcast() {
        let mut delivery = RecordingMessageDelivery::new();
        assert!(delivery.is_empty());

        let alice = PlayerId(1);
        let bob = PlayerId(2);
        delivery.send_component(alice, &Component::text("hello"));
        delivery.send_component(bob, &Component::text("hi"));
        delivery.broadcast(&Component::text("server restart"));

        assert_eq!(delivery.len(), 3);
        assert_eq!(
            delivery.direct(),
            &[
                (alice, Component::text("hello")),
                (bob, Component::text("hi")),
            ]
        );
        assert_eq!(delivery.broadcasts(), &[Component::text("server restart")]);

        delivery.clear();
        assert!(delivery.is_empty());
        assert!(delivery.direct().is_empty());
        assert!(delivery.broadcasts().is_empty());
    }

    #[test]
    fn boss_bar_flags() {
        let Ok(mut bar) = BossBar::new(
            Component::text("Wither"),
            BossBarColor::Purple,
            BossBarStyle::Progress,
            1.0,
        ) else {
            panic!("expected valid boss bar");
        };
        assert!(bar.flags().is_empty());
        assert!(bar.add_flag(BossBarFlag::DarkenScreen));
        assert!(!bar.add_flag(BossBarFlag::DarkenScreen));
        assert!(bar.add_flag(BossBarFlag::PlayBossMusic));
        assert!(bar.has_flag(BossBarFlag::DarkenScreen));
        assert!(!bar.has_flag(BossBarFlag::CreateWorldFog));
        assert_eq!(bar.flags().len(), 2);
        assert!(bar.remove_flag(BossBarFlag::DarkenScreen));
        assert!(!bar.has_flag(BossBarFlag::DarkenScreen));
    }
}
