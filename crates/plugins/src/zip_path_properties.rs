//! Property-based safety checks for zip entry paths: an accepted path is
//! relative, has only normal components, stays under the destination, and
//! every absolute, parent, backslash, NUL or drive-like name is refused.
use super::*;
use proptest::prelude::*;

const DEST: &str = "/tmp/terminator-plugin-dest";

proptest! {
    #[test]
    fn accepted_entry_paths_stay_below_destination(name in ".{0,120}") {
        if let Ok(rel) = entry_path(&name) {
            prop_assert!(!rel.as_os_str().is_empty());
            prop_assert!(rel.is_relative());
            prop_assert!(!name.contains(['\\', '\0', ':']));
            let mut depth = 0_usize;
            for component in rel.components() {
                match component {
                    Component::Normal(_) => depth = depth.saturating_add(1),
                    Component::CurDir => {}
                    _ => return Err(TestCaseError::fail("unsafe component")),
                }
            }
            prop_assert!(depth >= 1);
            prop_assert!(depth <= MAX_DEPTH.saturating_add(1));
            let joined = Path::new(DEST).join(&rel);
            prop_assert!(joined.starts_with(DEST));
            prop_assert!(joined != Path::new(DEST));
        }
    }

    #[test]
    fn parent_absolute_and_windows_paths_are_refused(
        prefix in "[a-zA-Z0-9_./\\\\:-]{0,20}",
        suffix in "[a-zA-Z0-9_./]{0,20}",
    ) {
        for name in [
            format!("{prefix}/../{suffix}"),
            format!("{prefix}\\..\\{suffix}"),
            format!("/{prefix}/{suffix}"),
            format!("\\{prefix}/{suffix}"),
            format!("C:/{prefix}/{suffix}"),
            format!("{prefix}\0{suffix}"),
            format!("{prefix}\\{suffix}"),
        ] {
            prop_assert!(entry_path(&name).is_err(), "accepted unsafe name {name:?}");
        }
    }

    #[test]
    fn normal_component_chains_are_accepted_up_to_the_depth_limit(
        segments in proptest::collection::vec("[a-zA-Z0-9_-]{1,10}", 0..8),
    ) {
        let name = segments.join("/");
        let depth = segments.len();
        let result = entry_path(&name);
        if depth == 0 {
            prop_assert!(result.is_err());
        } else if depth <= MAX_DEPTH.saturating_add(1) {
            let rel = result.unwrap();
            prop_assert_eq!(rel.components().count(), depth);
            prop_assert!(Path::new(DEST).join(rel).starts_with(DEST));
        } else {
            prop_assert!(matches!(result, Err(InstallError::TooLarge)));
        }
    }
}
