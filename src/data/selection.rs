//! Booking-selection logic, ported from the former
//! `src/composables/useBookingSelection.ts` plus the `secToHMS`/`secToHM`
//! helpers of `src/helpers/helper.ts`.
//!
//! This module is pure (no GPUI, no I/O): it derives the selectable activity
//! list and the validity of a project/activity pair from the already-loaded
//! options, exactly as the old reactive composables did. The GPUI view layer
//! owns the loaded options and selected ids and calls these functions to render.

use super::timesheets::{Activity, Connection, Project};

/// Builds the connection key used to detect when the loaded options belong to a
/// different Kimai backend than the one currently configured. Mirrors
/// `connectionKey()` in `useBookingSelection.ts`.
pub fn connection_key(conn: &Connection) -> String {
    serde_json::json!([conn.api_url.trim_end_matches('/'), conn.api_token]).to_string()
}

/// The activities available for a selected project, mirroring `availableActivities`
/// in `useBookingSelection.ts`: activities that belong to the selected project,
/// plus global activities (`project == None`) when the project does not opt out
/// via `global_activities == false`.
pub fn available_activities(
    activities: &[Activity],
    selected_project: Option<&Project>,
) -> Vec<Activity> {
    let Some(project) = selected_project else {
        return Vec::new();
    };
    activities
        .iter()
        .filter(|activity| {
            activity.project == Some(project.id)
                || (activity.project.is_none() && project.global_activities != Some(false))
        })
        .cloned()
        .collect()
}

/// Returns the selected project by id, mirroring the `selectedProject` computed.
pub fn find_project(projects: &[Project], selected_project_id: i64) -> Option<&Project> {
    projects
        .iter()
        .find(|project| project.id == selected_project_id)
}

/// Returns `true` when the loaded options belong to the current connection and the
/// selected project/activity pair is a valid choice, mirroring `validSelection`.
pub fn valid_selection(
    loaded_connection_key: &str,
    conn: &Connection,
    projects: &[Project],
    activities: &[Activity],
    selected_project_id: i64,
    selected_activity_id: i64,
) -> bool {
    loaded_connection_key == connection_key(conn)
        && find_project(projects, selected_project_id).is_some()
        && available_activities(activities, find_project(projects, selected_project_id))
            .iter()
            .any(|activity| activity.id == selected_activity_id)
}

/// Whether selecting a different project invalidated the current activity, mirroring
/// `changeProject()`: the activity id is cleared (`0`) when it is no longer in the
/// available list. Returns the activity id that should be selected afterwards.
pub fn effective_activity_id(
    activities: &[Activity],
    selected_project: Option<&Project>,
    selected_activity_id: i64,
) -> i64 {
    if available_activities(activities, selected_project)
        .iter()
        .any(|activity| activity.id == selected_activity_id)
    {
        selected_activity_id
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        Connection {
            api_url: "https://kimai.example.com".into(),
            api_token: "token".into(),
        }
    }

    fn project(id: i64, global: Option<bool>) -> Project {
        Project {
            id,
            name: format!("project-{id}"),
            parent_title: None,
            global_activities: global,
        }
    }

    fn activity(id: i64, project: Option<i64>) -> Activity {
        Activity {
            id,
            name: format!("activity-{id}"),
            project,
        }
    }

    #[test]
    fn available_activities_includes_project_and_global() {
        let activities = vec![
            activity(1, Some(10)),
            activity(2, Some(10)),
            activity(3, Some(20)),
            activity(4, None), // global
        ];
        // Global activities allowed (global_activities not false).
        let available = available_activities(&activities, Some(&project(10, None)));
        assert_eq!(
            available.iter().map(|a| a.id).collect::<Vec<_>>(),
            vec![1, 2, 4]
        );
    }

    #[test]
    fn available_activities_excludes_global_when_opted_out() {
        let activities = vec![activity(1, Some(10)), activity(4, None)];
        let available = available_activities(&activities, Some(&project(10, Some(false))));
        assert_eq!(available.iter().map(|a| a.id).collect::<Vec<_>>(), vec![1]);
    }

    #[test]
    fn valid_selection_requires_matching_connection_and_pair() {
        let c = conn();
        let key = connection_key(&c);
        let projects = vec![project(10, None)];
        let activities = vec![activity(1, Some(10))];
        assert!(valid_selection(&key, &c, &projects, &activities, 10, 1));
        // Wrong connection key invalidates.
        assert!(!valid_selection("stale", &c, &projects, &activities, 10, 1));
        // Unknown activity id is invalid.
        assert!(!valid_selection(&key, &c, &projects, &activities, 10, 99));
        // Unknown project id is invalid.
        assert!(!valid_selection(&key, &c, &projects, &activities, 20, 1));
    }

    #[test]
    fn effective_activity_id_clears_when_unavailable() {
        let activities = vec![activity(1, Some(10)), activity(2, Some(20))];
        assert_eq!(
            effective_activity_id(&activities, Some(&project(10, None)), 1),
            1
        );
        assert_eq!(
            effective_activity_id(&activities, Some(&project(20, None)), 1),
            0
        );
    }
}
