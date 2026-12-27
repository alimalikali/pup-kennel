//! The search box: what is typed, what fits it, and which answer is selected.

use kennel_core::Port;

use crate::{
    present::search::{Answer, Does},
    ui::Found,
};

#[derive(Debug, Default)]
pub struct SearchBox {
    typed: String,
    answers: Vec<Answer>,
    selected: usize,
    /// The port whose program is not a dev server, once Enter was pressed on it.
    asked: Option<Port>,
}

impl SearchBox {
    pub fn typed(&self) -> &str {
        &self.typed
    }

    pub fn asked(&self) -> Option<Port> {
        self.asked
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Look for something else. The first answer is selected.
    pub fn look_for(&mut self, text: &str) {
        *self = Self { typed: text.to_owned(), ..Self::default() };
    }

    /// Show these answers. The selected one stays selected, wherever it is now.
    pub fn show(&mut self, answers: Vec<Answer>) {
        let subject = self.answers.get(self.selected).map(subject);
        self.selected =
            answers.iter().position(|answer| Some(self::subject(answer)) == subject).unwrap_or_default();
        self.answers = answers;
    }

    pub fn select(&mut self, index: usize) {
        if index != self.selected && index < self.answers.len() {
            self.selected = index;
            self.asked = None;
        }
    }

    /// Select an answer further down, or up with a negative number. After the last comes the first.
    pub fn step(&mut self, by: i32) {
        let count = i32::try_from(self.answers.len()).unwrap_or(i32::MAX).max(1);
        let index = i32::try_from(self.selected).unwrap_or_default().saturating_add(by).rem_euclid(count);
        self.select(usize::try_from(index).unwrap_or_default());
    }

    /// What pressing this answer does. The question whether to go on is asked here.
    pub fn press(&mut self, index: usize) -> Does {
        self.select(index);
        let does = self.answers.get(index).map_or(Does::Nothing, |answer| answer.does.clone());
        if let Does::AskAgain(port) = does {
            self.asked = Some(port);
        }
        does
    }

    pub fn answer(&self, index: usize) -> Option<&Answer> {
        self.answers.get(index)
    }

    /// The answers for the window.
    pub fn found(&self) -> Vec<Found> {
        let found = |answer: &Answer| Found {
            title: answer.title.as_str().into(),
            detail: answer.detail.as_str().into(),
            acts: answer.does != Does::Nothing,
            asks: matches!(answer.does, Does::Close { sure: true, .. }),
            project: answer.project.clone().unwrap_or_default(),
        };
        self.answers.iter().map(found).collect()
    }
}

/// What an answer is about, which stays the same when its words change.
fn subject(answer: &Answer) -> String {
    match &answer.does {
        Does::Close { port, .. } | Does::AskAgain(port) => port.to_string(),
        Does::Act(id, _) => id.as_str().to_owned(),
        _ => answer.title.clone(),
    }
}

#[cfg(test)]
mod tests {
    use kennel_core::testing::port;

    use super::*;

    fn answer(title: &str, does: Does) -> Answer {
        Answer { title: title.into(), detail: String::new(), does, project: None }
    }

    fn with(titles: &[&str]) -> SearchBox {
        let mut search = SearchBox::default();
        search.show(titles.iter().map(|title| answer(title, Does::Nothing)).collect());
        search
    }

    #[test]
    fn steps_through_the_answers_and_around_the_end() {
        let mut search = with(&["a", "b", "c"]);
        search.step(1);
        assert_eq!(search.selected(), 1);
        search.step(-2);
        assert_eq!(search.selected(), 2);
        search.step(1);
        assert_eq!(search.selected(), 0);
        with(&[]).step(1);
    }

    #[test]
    fn the_selected_answer_stays_selected_when_others_come_and_go() {
        let mut search = with(&["a", "b", "c"]);
        search.select(1);
        search.show(["x", "a", "b"].map(|title| answer(title, Does::Nothing)).into());
        assert_eq!(search.selected(), 2);
        search.show(vec![answer("x", Does::Nothing)]);
        assert_eq!(search.selected(), 0);
    }

    #[test]
    fn a_question_ends_when_another_answer_is_selected_or_something_else_is_typed() {
        let mut search = SearchBox::default();
        search.look_for("6463");
        let answers = vec![answer("Close port 6463", Does::AskAgain(port(6463))), answer("x", Does::Nothing)];
        search.show(answers.clone());
        assert_eq!(search.press(0), Does::AskAgain(port(6463)));
        assert_eq!(search.asked(), Some(port(6463)));

        let sure = Does::Close { port: port(6463), sure: true };
        search.show(vec![answer("Press Enter again to stop Discord", sure.clone()), answers[1].clone()]);
        assert_eq!((search.selected(), search.asked()), (0, Some(port(6463))));
        assert!(search.found()[0].asks);
        assert_eq!(search.press(0), sure);

        search.step(1);
        assert_eq!(search.asked(), None);
        search.press(0);
        search.look_for("64");
        assert_eq!(search.asked(), None);
    }
}
