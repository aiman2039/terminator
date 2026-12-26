//! Names of the Git worktrees that a swarm runner makes for its tasks.

/// Name of the managed worktree of `task_key`: the branch is
/// `terminator/NAME` and the folder `terminator-NAME`.
#[must_use]
pub fn worktree_name(board_id: &str, task_key: &str) -> String {
    const MAX_BOARD: usize = 18;
    const MAX_TASK: usize = 32;
    let short_board: String = board_id.chars().take(MAX_BOARD).collect();
    let short_task: String = task_key.chars().take(MAX_TASK).collect();
    if board_id.chars().count() > MAX_BOARD || task_key.chars().count() > MAX_TASK {
        let suffix = fnv1a_32_hex(board_id, task_key);
        format!("swarm-{short_board}-{short_task}-{suffix}")
    } else {
        format!("swarm-{short_board}-{short_task}")
    }
}

fn fnv1a_32_hex(board_id: &str, task_key: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in board_id
        .as_bytes()
        .iter()
        .chain(std::iter::once(&0u8))
        .chain(task_key.as_bytes())
    {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let folded = u32::try_from((hash ^ (hash >> 32)) & 0xffff_ffff).unwrap_or(0);
    format!("{folded:08x}")
}

/// The board and the task in a [`worktree_name`] of a board with a default
/// ID (`swarm-SECONDS`). A long task key comes back in its short form.
#[must_use]
pub fn split_worktree_name(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("swarm-")?;
    let (seconds, task) = rest.strip_prefix("swarm-")?.split_once('-')?;
    let digits = !seconds.is_empty() && seconds.bytes().all(|b| b.is_ascii_digit());
    if !digits || task.is_empty() {
        return None;
    }
    let board = rest.strip_suffix(task)?.strip_suffix('-')?;
    Some((board, task))
}

#[cfg(test)]
mod tests {
    use super::{split_worktree_name, worktree_name};

    #[test]
    fn long_task_keys_with_same_prefix_get_distinct_slugs() {
        let prefix = "a".repeat(32);
        let key_a = format!("{prefix}-alpha01");
        let key_b = format!("{prefix}-bravo02");
        assert_eq!(key_a.len(), 40);
        assert_eq!(key_b.len(), 40);
        let slug_a = worktree_name("board-1", &key_a);
        let slug_b = worktree_name("board-1", &key_b);
        assert_ne!(slug_a, slug_b);
        assert_eq!(slug_a, worktree_name("board-1", &key_a));
        assert_eq!(worktree_name("board-1", "short"), "swarm-board-1-short");
    }

    #[test]
    fn a_default_board_name_splits_back_and_other_names_do_not() {
        let name = worktree_name("swarm-1798268932", "daemon-ops");
        assert_eq!(
            split_worktree_name(&name),
            Some(("swarm-1798268932", "daemon-ops"))
        );
        for name in ["swarm-ideas", "swarm-swarm-12", "swarm-swarm-x-y", "fix"] {
            assert_eq!(split_worktree_name(name), None, "{name}");
        }
    }
}
