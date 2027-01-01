use super::*;
use crate::{engine::QuitError, traits::Stop};

/// Chrome with a helper, and Slack beside it.
fn apps(laptop: &Laptop) {
    laptop.linux.process(600, 900, "chrome").exe("/opt/google/chrome/chrome").uses(300, 0, 0.0);
    laptop.linux.process(601, 600, "chrome").exe("/opt/google/chrome/chrome").uses(300, 0, 0.0);
    laptop.linux.process(700, 900, "slack").exe("/usr/lib/slack/slack").uses(300, 0, 0.0);
}

fn quit(laptop: &Laptop, name: &str, how: Stop) -> Result<(), QuitError> {
    laptop.kennel(&[]).quit_app(name, how)
}

#[test]
fn asks_only_the_top_of_an_app_so_that_it_can_save_its_work() {
    let laptop = Laptop::new();
    apps(&laptop);
    quit(&laptop, "Chrome", Stop::Gently).unwrap();
    assert_eq!(laptop.changes(), ["ask 600"]);
    assert!(!laptop.lives(601) && laptop.lives(700));
}

#[test]
fn never_forces_an_app_that_was_only_asked() {
    let laptop = Laptop::new();
    apps(&laptop);
    laptop.linux.state().immortal.push(600);
    let problem = quit(&laptop, "Chrome", Stop::Gently).unwrap_err();
    assert!(matches!(problem, QuitError::StillOpen(_)), "{problem}");
    assert_eq!(laptop.changes(), ["ask 600"]);
    assert!(laptop.lives(600) && laptop.lives(601));
}

#[test]
fn force_ends_every_process_of_the_app_and_nothing_else() {
    let laptop = Laptop::new();
    apps(&laptop);
    quit(&laptop, "Chrome", Stop::Now).unwrap();
    assert_eq!(laptop.changes(), ["terminate 600 601 now"]);
    assert!(laptop.lives(700));
}

#[test]
fn refuses_what_kennel_runs_in_what_is_gone_and_what_is_no_app() {
    let laptop = Laptop::new();
    apps(&laptop);
    laptop.linux.process(800, 900, "cinnamon").uses(300, 0, 0.0);
    for how in [Stop::Gently, Stop::Now] {
        assert!(matches!(quit(&laptop, "Terminal", how), Err(QuitError::RunsKennel(_))));
        for name in ["Firefox", "Cinnamon", "Linux and the rest"] {
            assert!(matches!(quit(&laptop, name, how), Err(QuitError::NotOpen(_))), "{name}");
        }
    }
    assert_eq!(laptop.changes(), [""; 0]);
}
