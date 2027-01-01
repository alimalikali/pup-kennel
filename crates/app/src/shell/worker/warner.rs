//! Decides which trouble is worth a message on the desktop.

use std::time::{Duration, Instant};

use kennel_core::{Headline, Mood, Topic};

/// The same trouble is told again only after this long, unless it got worse.
const QUIET: Duration = Duration::from_secs(30 * 60);

/// Remembers what was told, so that nobody hears the same thing every few seconds.
#[derive(Debug, Default)]
pub struct Warner {
    told: Vec<(Topic, Mood, Instant)>,
}

impl Warner {
    /// Whether to tell about this now.
    // ponytail: only the headline's one topic is considered. Look at all sentences if two troubles at once
    // turn out to matter.
    pub fn should_tell(&mut self, headline: &Headline, now: Instant) -> bool {
        let matters = matches!(headline.topic, Topic::Memory | Topic::Heat | Topic::Disk | Topic::Battery);
        if headline.mood == Mood::Calm || !matters {
            return false;
        }
        let is_told = self.told.iter().any(|(topic, mood, at)| {
            *topic == headline.topic && *mood >= headline.mood && now.saturating_duration_since(*at) < QUIET
        });
        if !is_told {
            self.told.retain(|(topic, ..)| *topic != headline.topic);
            self.told.push((headline.topic, headline.mood, now));
        }
        !is_told
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headline(topic: Topic, mood: Mood) -> Headline {
        Headline { mood, topic, text: String::new() }
    }

    #[test]
    fn tells_each_trouble_once_and_again_when_it_gets_worse_or_lasts() {
        let (mut warner, start) = (Warner::default(), Instant::now());
        let mut tell = |topic, mood, minutes: u64| {
            warner.should_tell(&headline(topic, mood), start + Duration::from_secs(60 * minutes))
        };
        assert!(tell(Topic::Heat, Mood::Watch, 0));
        assert!(!tell(Topic::Heat, Mood::Watch, 1));
        assert!(tell(Topic::Battery, Mood::Watch, 2));
        assert!(!tell(Topic::Heat, Mood::Watch, 3), "another trouble in between changes nothing");
        assert!(tell(Topic::Heat, Mood::Strained, 4));
        assert!(!tell(Topic::Heat, Mood::Watch, 5));
        assert!(tell(Topic::Heat, Mood::Strained, 35));
    }

    #[test]
    fn stays_quiet_about_what_is_no_trouble() {
        let mut warner = Warner::default();
        for (topic, mood) in
            [(Topic::Memory, Mood::Calm), (Topic::Processor, Mood::Watch), (Topic::LeftRunning, Mood::Watch)]
        {
            assert!(!warner.should_tell(&headline(topic, mood), Instant::now()), "{topic:?}");
        }
    }
}
