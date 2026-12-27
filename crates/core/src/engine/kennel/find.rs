use super::FindError;
use crate::{Project, words};

/// Find the one project that somebody means: by its id, its name in any case, or the beginning of
/// either.
pub fn find(projects: Vec<Project>, typed: &str) -> Result<Project, FindError> {
    let typed = words::one_line(typed);
    let wanted = typed.to_lowercase();
    let is_id = |project: &Project| project.id.as_str() == wanted;
    let is_name = |project: &Project| project.name.to_lowercase() == wanted;
    let begins = |project: &Project| {
        !wanted.is_empty()
            && (project.id.as_str().starts_with(&wanted) || project.name.to_lowercase().starts_with(&wanted))
    };
    for fits in [&is_id as &dyn Fn(&Project) -> bool, &is_name, &begins] {
        let mut found: Vec<&Project> = projects.iter().filter(|project| fits(project)).collect();
        match (found.pop(), found.is_empty()) {
            (None, _) => {}
            (Some(project), true) => return Ok(project.clone()),
            (Some(last), false) => {
                let names = found.into_iter().chain([last]).map(|project| project.name.clone()).collect();
                return Err(FindError::Several { typed, names });
            }
        }
    }
    let suggestion = closest(&projects, &wanted);
    Err(FindError::Unknown { typed, suggestion })
}

/// The name of the project that was probably meant.
fn closest(projects: &[Project], wanted: &str) -> Option<String> {
    let length = wanted.chars().count();
    // Two letters may be wrong, or a third of a long name, but never all of them.
    let limit = (length / 3).max(2).min(length.saturating_sub(1));
    let distance = |project: &Project| {
        distance(project.id.as_str(), wanted).min(distance(&project.name.to_lowercase(), wanted))
    };
    let (distance, project) =
        projects.iter().map(|project| (distance(project), project)).min_by_key(|(distance, _)| *distance)?;
    (distance <= limit).then(|| project.name.clone())
}

/// How many letters must be added, left out or changed to turn one text into the other.
fn distance(from: &str, to: &str) -> usize {
    // The distances from the letters of `from` seen so far to every beginning of `to`.
    let mut row: Vec<usize> = (1..=to.chars().count()).collect();
    let mut whole = row.len();
    for (seen, letter) in from.chars().enumerate() {
        let (mut corner, mut left) = (seen, seen + 1);
        for (cell, other) in row.iter_mut().zip(to.chars()) {
            let changed = corner + usize::from(letter != other);
            corner = *cell;
            left = changed.min(corner + 1).min(left + 1);
            *cell = left;
        }
        whole = left;
    }
    whole
}
