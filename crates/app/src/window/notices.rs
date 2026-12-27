//! The bars at the bottom: what was done, and what did not work.

use kennel_core::words::one_line;

use crate::{
    messages::{Offer, Outcome, Task},
    present::{log::last_lines, sentence::sentence},
    ui::Trouble,
};

/// Lines of output that help to see what went wrong.
const MOST_LINES: usize = 6;

/// Something that did not work.
#[derive(Clone, Debug, PartialEq)]
struct Failure {
    about: About,
    message: String,
    output: String,
    offer: Option<Offer>,
}

/// What did not work.
#[derive(Clone, Debug, PartialEq)]
enum About {
    /// Something that somebody asked for.
    Task(Task),
    /// Reading the laptop.
    Look,
    /// The file of the saved projects.
    File,
    Other,
}

#[derive(Debug, Default)]
pub struct Notices {
    /// What was done. It goes away by itself.
    done: String,
    /// Counts what was done, so that every text gets its full time.
    count: i32,
    /// What did not work, the newest last. Each stays until somebody closes it.
    failures: Vec<Failure>,
}

impl Notices {
    /// Say for a few seconds what was done.
    pub fn say(&mut self, text: &str) {
        self.done = sentence(text);
        self.count += 1;
    }

    /// Those seconds are over.
    pub fn is_said(&mut self) {
        self.done.clear();
    }

    pub fn done(&self) -> (&str, i32) {
        (&self.done, self.count)
    }

    /// Somebody tries something again, so what went wrong before is out of date.
    pub fn began(&mut self, task: &Task) {
        self.failures.retain(|failure| match &failure.about {
            About::Task(other) => {
                other != task && (other.project().is_none() || other.project() != task.project())
            }
            About::Look | About::File | About::Other => true,
        });
    }

    pub fn ended(&mut self, task: &Task, outcome: &Outcome) {
        match outcome {
            Outcome::Done(None) => {}
            Outcome::Done(Some(text)) => self.say(text),
            Outcome::Failed { message, last_lines: lines, offer } => {
                self.began(task);
                self.failures.push(Failure {
                    about: About::Task(task.clone()),
                    message: sentence(message),
                    output: last_lines(lines, MOST_LINES),
                    offer: offer.clone(),
                });
            }
        }
    }

    /// Tell about something that nobody asked for. It stays until somebody closes it.
    pub fn warn(&mut self, message: &str) {
        self.failures.push(Failure {
            about: About::Other,
            message: sentence(message),
            output: String::new(),
            offer: None,
        });
    }

    /// The laptop could be read again, or not.
    pub fn looked(&mut self, problem: Option<&str>) {
        self.lasts(About::Look, problem);
    }

    /// The file of the saved projects has a mistake, or no longer.
    pub fn mistaken(&mut self, mistake: Option<&str>) {
        self.lasts(About::File, mistake);
    }

    /// Something doesn't work until it goes away by itself.
    fn lasts(&mut self, about: About, problem: Option<&str>) {
        self.failures.retain(|failure| failure.about != about);
        if let Some(problem) = problem {
            let failure = Failure { about, message: sentence(problem), output: String::new(), offer: None };
            self.failures.push(failure);
        }
    }

    /// Somebody read the newest failure and closed it. Returns whether there was one.
    pub fn close(&mut self) -> bool {
        self.failures.pop().is_some()
    }

    /// The way out that the newest failure offers.
    pub fn offer(&self) -> Option<&Offer> {
        self.failures.last()?.offer.as_ref()
    }

    /// The newest failure for the window.
    pub fn trouble(&self) -> Trouble {
        let Some(failure) = self.failures.last() else { return Trouble::default() };
        Trouble {
            message: failure.message.as_str().into(),
            output: failure.output.as_str().into(),
            offer: match &failure.offer {
                Some(Offer::Instead(name, _)) => one_line(name).into(),
                Some(Offer::Copy(command)) => format!("Copy: {}", one_line(command)).into(),
                None => "".into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use kennel_core::{ProjectId, traits::Stop};

    use super::*;

    fn start(name: &str) -> Task {
        Task::Start { id: ProjectId::from_name(name), take_port: false }
    }

    fn failed(message: &str) -> Outcome {
        Outcome::Failed { message: message.into(), last_lines: vec!["  a".into(); 9], offer: None }
    }

    #[test]
    fn says_what_was_done_and_gives_every_text_its_time() {
        let mut notices = Notices::default();
        notices.ended(&start("a"), &Outcome::Done(None));
        assert_eq!(notices.done(), ("", 0));
        notices.ended(&start("a"), &Outcome::Done(Some("Ledgerly listens on port 3000".into())));
        assert_eq!(notices.done(), ("Ledgerly listens on port 3000", 1));
        notices.say("Copied");
        assert_eq!(notices.done(), ("Copied", 2));
        notices.is_said();
        assert_eq!(notices.done(), ("", 2));
    }

    #[test]
    fn a_failure_stays_until_it_is_closed_or_tried_again() {
        let mut notices = Notices::default();
        notices.ended(&start("a"), &failed("a\nfailed"));
        notices.ended(&start("b"), &failed("b failed"));
        notices.ended(&start("c"), &Outcome::Done(Some("c runs".into())));
        assert_eq!(notices.trouble().message, "b failed");
        assert_eq!(notices.trouble().output, ["  a"; MOST_LINES].join("\n"));
        assert!(notices.close());
        assert_eq!(notices.trouble().message, "a failed");
        notices.began(&Task::Stop { id: ProjectId::from_name("a"), how: Stop::Gently });
        assert_eq!(notices.trouble(), Trouble::default());
        assert!(!notices.close());
    }

    #[test]
    fn the_same_failure_is_there_only_once() {
        let mut notices = Notices::default();
        let task = Task::StopStrays(Vec::new());
        notices.ended(&task, &failed("no"));
        notices.ended(&task, &failed("no"));
        notices.close();
        assert_eq!(notices.trouble().message, "");
    }

    #[test]
    fn an_unreadable_laptop_is_told_until_it_can_be_read_again() {
        let mut notices = Notices::default();
        notices.ended(&start("a"), &failed("a failed"));
        notices.looked(Some("Can't read /proc"));
        notices.looked(Some("Can't read /proc"));
        assert_eq!(notices.trouble().message, "Can't read /proc");
        notices.looked(None);
        assert_eq!(notices.trouble().message, "a failed");
    }

    #[test]
    fn a_name_in_urdu_does_not_turn_the_sentence_around() {
        let mut notices = Notices::default();
        notices.say("میرا منصوبہ listens on port 3000");
        assert_eq!(notices.done().0, "\u{200e}میرا منصوبہ listens on port 3000");
        notices.ended(&start("a"), &failed("\"میرا منصوبہ\" is not running"));
        assert_eq!(notices.trouble().message, "\u{200e}\"میرا منصوبہ\" is not running");
        notices.say("Ledgerly listens on port 3000");
        assert_eq!(notices.done().0, "Ledgerly listens on port 3000");
    }

    #[test]
    fn names_the_way_out() {
        let mut notices = Notices::default();
        let offer =
            |offer| Outcome::Failed { message: "x".into(), last_lines: Vec::new(), offer: Some(offer) };
        notices.ended(&start("a"), &offer(Offer::Instead("Stop b and start".into(), start("a"))));
        assert_eq!(notices.trouble().offer, "Stop b and start");
        notices.ended(&start("a"), &offer(Offer::Copy("sudo systemctl stop cups".into())));
        assert_eq!(notices.trouble().offer, "Copy: sudo systemctl stop cups");
    }
}
