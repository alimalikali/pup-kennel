//! The one thread that looks at the laptop.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant, SystemTime},
};

use kennel_core::{
    Mood, Overview, ProjectId, Stray,
    engine::{Kennel, Monitor},
    store::{Fingerprint, Settings},
};

use super::{desktop::Desktop, lock, shorten, warner::Warner};
use crate::{
    messages::{Event, Outcome, Pace},
    window::Emit,
};

/// How often to see whether a followed project printed something.
const LOG_PACE: Duration = Duration::from_millis(300);

/// How often to look for trouble while the window is hidden, if somebody wants to hear of it.
const GUARD_PACE: Duration = Duration::from_secs(30);

/// How many of its last lines the window shows.
const LOG_LINES: usize = 12;

/// What the thread hears.
pub enum News {
    Pace(Pace),
    Follow(Option<ProjectId>),
    SetSettings(Settings),
    /// A task did its work. The window hears this after a fresh look.
    Ended(Box<Event>),
    /// The window is closed.
    End,
}

pub struct Looker {
    kennel: Arc<Kennel>,
    monitor: Monitor,
    home: PathBuf,
    strays: Arc<Mutex<Vec<Stray>>>,
    emit: Emit,
    pace: Pace,
    looked_at: Instant,
    /// Why the last look failed. It is told only once.
    problem: Option<String>,
    /// The mistake in the projects file. It is told only once, too.
    mistake: Option<String>,
    settings: Settings,
    settings_seen: Option<Fingerprint>,
    followed: Option<Followed>,
    desktop: Arc<dyn Desktop>,
    warner: Warner,
}

/// A project whose output somebody reads.
struct Followed {
    id: ProjectId,
    file: PathBuf,
    /// Size and last change of the file when it was read.
    seen: Option<(u64, SystemTime)>,
    checked_at: Instant,
}

impl Looker {
    pub fn new(
        kennel: Arc<Kennel>,
        monitor: Monitor,
        home: PathBuf,
        strays: Arc<Mutex<Vec<Stray>>>,
        emit: Emit,
        desktop: Arc<dyn Desktop>,
    ) -> Self {
        Self {
            kennel,
            monitor,
            home,
            strays,
            emit,
            pace: Pace::Watching,
            looked_at: Instant::now(),
            problem: None,
            mistake: None,
            settings: Settings::default(),
            settings_seen: None,
            followed: None,
            desktop,
            warner: Warner::default(),
        }
    }

    pub fn run(mut self, news: &Receiver<News>) {
        // The window waits for this before it opens.
        self.look();
        self.read_settings();
        (self.emit)(Event::Settings(self.settings.clone()));
        loop {
            let news = match self.next_time() {
                Some(time) => news.recv_timeout(time.saturating_duration_since(Instant::now())),
                None => news.recv().map_err(Into::into),
            };
            match news {
                Ok(News::End) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(news) => self.hear(news),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.do_what_is_due(Instant::now());
        }
    }

    fn hear(&mut self, news: News) {
        match news {
            News::Pace(pace) => {
                let is_faster = between_looks(pace) < between_looks(self.pace);
                self.pace = pace;
                if is_faster {
                    self.look();
                }
            }
            News::Follow(id) => {
                self.followed = id.map(|id| Followed {
                    file: self.kennel.log_path(&id),
                    id,
                    seen: None,
                    checked_at: Instant::now(),
                });
                self.read_log();
            }
            News::SetSettings(settings) => {
                if let Err(problem) = self.kennel.store().set_settings(settings) {
                    (self.emit)(Event::Problem(shorten(&problem.to_string(), &self.home)));
                }
                self.read_settings();
                // Also when nothing was saved, so that the switch goes back.
                (self.emit)(Event::Settings(self.settings.clone()));
            }
            News::Ended(event) => {
                if matches!(*event, Event::Ended(_, Outcome::Failed { .. })) {
                    self.monitor.expect_failure();
                }
                self.look();
                (self.emit)(*event);
            }
            News::End => {}
        }
    }

    /// When there is something to do again, unless there is news before.
    fn next_time(&self) -> Option<Instant> {
        if self.pace == Pace::Paused {
            return self.settings.warnings.then(|| self.looked_at + GUARD_PACE);
        }
        let next_look = self.looked_at.checked_add(between_looks(self.pace))?;
        let next_check = self.followed.as_ref().map(|followed| followed.checked_at + LOG_PACE);
        Some(next_check.map_or(next_look, |next_check| next_check.min(next_look)))
    }

    fn do_what_is_due(&mut self, now: Instant) {
        if self.pace == Pace::Paused {
            if self.settings.warnings && now >= self.looked_at + GUARD_PACE {
                self.guard();
            }
            return;
        }
        if now >= self.looked_at + between_looks(self.pace) {
            self.look();
            let before = self.settings.clone();
            self.read_settings();
            if self.settings != before {
                (self.emit)(Event::Settings(self.settings.clone()));
            }
        }
        let Some(followed) = &mut self.followed else { return };
        if now >= followed.checked_at + LOG_PACE {
            followed.checked_at = now;
            if state_of(&followed.file) != followed.seen {
                self.read_log();
            }
        }
    }

    /// Look only for trouble. The window is hidden, so it hears nothing.
    fn guard(&mut self) {
        if let Ok((overview, _)) = self.monitor.look_past_mistakes() {
            self.warn(&overview);
        }
        self.looked_at = Instant::now();
        self.read_settings();
    }

    /// Show trouble on the desktop, unless somebody looks at the window, which says the same.
    fn warn(&mut self, overview: &Overview) {
        let headline = &overview.headline;
        if self.settings.warnings
            && self.pace != Pace::Watching
            && self.warner.should_tell(headline, Instant::now())
        {
            self.desktop.warn(&headline.text, headline.mood == Mood::Strained);
        }
    }

    fn look(&mut self) {
        match self.monitor.look_past_mistakes() {
            Ok((overview, mistake)) => {
                self.problem = None;
                self.warn(&overview);
                (*lock(&self.strays)).clone_from(&overview.strays);
                (self.emit)(Event::Looked(Box::new(overview)));
                let mistake = mistake.map(|mistake| shorten(&mistake.to_string(), &self.home));
                if self.mistake != mistake {
                    self.mistake.clone_from(&mistake);
                    (self.emit)(Event::Mistake(mistake));
                }
            }
            Err(problem) => {
                let problem = Some(problem.to_string());
                if self.problem != problem {
                    self.problem = problem;
                    (self.emit)(Event::LookFailed(self.problem.clone().unwrap_or_default()));
                }
            }
        }
        // From the end of this look, so that a strained laptop gets its pause.
        self.looked_at = Instant::now();
    }

    /// Somebody may change them in an editor, too. Costs one `stat` when nothing changed.
    fn read_settings(&mut self) {
        // A mistake in the file is told by the look.
        if let Ok(Some(saved)) = self.kennel.store().load_if_changed(&mut self.settings_seen) {
            self.settings = saved.settings;
        }
    }

    fn read_log(&mut self) {
        let Some(followed) = &mut self.followed else { return };
        // First its state: what is printed in between is found by the next check.
        followed.seen = state_of(&followed.file);
        // Without its output, the rest of the window still helps.
        let lines = self.kennel.log_tail(&followed.id, LOG_LINES).unwrap_or_default();
        (self.emit)(Event::Log(followed.id.clone(), lines));
    }
}

fn between_looks(pace: Pace) -> Duration {
    match pace {
        Pace::Watching => Duration::from_secs(1),
        Pace::Background => Duration::from_secs(3),
        Pace::Paused => Duration::MAX,
    }
}

fn state_of(file: &Path) -> Option<(u64, SystemTime)> {
    let file = fs::metadata(file).ok()?;
    Some((file.len(), file.modified().ok()?))
}
