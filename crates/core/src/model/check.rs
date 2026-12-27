/// One answer of `kennel doctor`: something Kennel needs from the laptop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// What was looked at, such as `Sleep`.
    pub what: &'static str,
    /// Whether it is there.
    pub verdict: Verdict,
    /// What was found and, if something is missing, what to do.
    pub note: String,
}

/// The result of a [`Check`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    /// It works.
    Good,
    /// Kennel works, but without this feature or slower.
    Limited,
    /// Kennel can't work without it.
    Missing,
}
