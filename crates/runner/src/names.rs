//! The names under which systemd knows Kennel's projects.

use kennel_core::ProjectId;

/// The group that holds every project and the watcher.
pub const SLICE: &str = "app-pupkennel.slice";

/// The service that wakes sleeping projects. Its name does not start like a project's, so no project
/// can take it.
pub const WATCHER: &str = "pup-kennel-watch.service";

/// Matches every project, and nothing else.
pub const PROJECTS: &str = "kennel-*.service";

/// The unit of a project.
pub fn unit_of(project: &ProjectId) -> String {
    format!("kennel-{project}.service")
}

/// The project of a unit, or `None` when the unit is not one of Kennel's projects.
pub fn project_of(unit: &str) -> Option<ProjectId> {
    unit.strip_prefix("kennel-")?.strip_suffix(".service")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_project_of_a_unit() {
        let id: ProjectId = "ledgerly-api".parse().unwrap();
        assert_eq!(unit_of(&id), "kennel-ledgerly-api.service");
        assert_eq!(project_of("kennel-ledgerly-api.service"), Some(id));
    }

    #[test]
    fn leaves_other_units_alone() {
        for unit in
            [WATCHER, "kennel-.service", "kennel-A.service", "kennel-a.scope", "a.service", "kennel-a"]
        {
            assert_eq!(project_of(unit), None, "{unit}");
        }
    }
}
