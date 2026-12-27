use crate::{Headline, Topic};

/// Looks in a row in which a new topic must come first before it replaces the old one.
const LOOKS: u32 = 3;
/// The same for a topic that is more serious than the old one.
const LOOKS_WHEN_SERIOUS: u32 = 2;

/// Keeps the sentence about the laptop still, so that it does not change while somebody reads it.
#[derive(Debug, Default)]
pub struct Steady {
    topic: Option<Topic>,
    /// The topic that wants to replace it, and in how many looks in a row it came first.
    rival: Option<(Topic, u32)>,
}

impl Steady {
    /// Choose one of the sentences that fit now, best first. The numbers in it are always current.
    pub fn choose(&mut self, mut fitting: Vec<Headline>) -> Option<Headline> {
        let best = fitting.first()?;
        let old = fitting.iter().position(|sentence| Some(sentence.topic) == self.topic);
        let wins = match old.and_then(|place| fitting.get(place)) {
            // The old topic is over, or it is the best one anyway.
            None => true,
            Some(old) if old.topic == best.topic => true,
            Some(old) => {
                let before =
                    self.rival.filter(|(rival, _)| *rival == best.topic).map_or(0, |(_, looks)| looks);
                self.rival = Some((best.topic, before + 1));
                before + 1 >= if best.mood > old.mood { LOOKS_WHEN_SERIOUS } else { LOOKS }
            }
        };
        if wins {
            self.rival = None;
        }
        let chosen = fitting.swap_remove(if wins { 0 } else { old? });
        self.topic = Some(chosen.topic);
        Some(chosen)
    }
}
