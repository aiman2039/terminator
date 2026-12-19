//! Property-based checks of the flow step graph: every accepted acyclic
//! graph gets a run order that is a permutation, respects every `needs`
//! edge, assigns each depth as its longest chain of needs, and lists steps
//! one depth at a time. Cycles, unknown needs and duplicate IDs are refused.
use super::*;
use crate::flow::DraftStep;
use proptest::prelude::*;

fn draft_step(id: &str, needs: &[String]) -> DraftStep {
    DraftStep {
        id: id.to_owned(),
        needs: needs.to_vec(),
        command: Some("true".to_owned()),
        ..DraftStep::default()
    }
}

/// A random DAG in file order: step `i` needs only steps before it.
fn dag() -> impl Strategy<Value = Vec<Vec<usize>>> {
    proptest::collection::vec(0usize..12, 1..24).prop_flat_map(|counts| {
        let len = counts.len();
        proptest::collection::vec(prop::collection::vec(0usize..len, 0..=3), len).prop_map(
            move |needs| {
                needs
                    .into_iter()
                    .enumerate()
                    .map(|(index, mut list)| {
                        list.retain(|need| *need < index);
                        list.sort_unstable();
                        list.dedup();
                        list
                    })
                    .collect()
            },
        )
    })
}

fn longest_depths(steps: &[Vec<usize>]) -> Vec<usize> {
    let mut depths: Vec<usize> = Vec::with_capacity(steps.len());
    for needs in steps {
        let depth = needs
            .iter()
            .filter_map(|need| depths.get(*need))
            .map(|depth| depth.saturating_add(1))
            .max()
            .unwrap_or(0);
        depths.push(depth);
    }
    depths
}

proptest! {
    #[test]
    fn acyclic_graphs_get_a_sound_run_order(graph in dag()) {
        let steps: Vec<DraftStep> = graph
            .iter()
            .enumerate()
            .map(|(index, needs)| {
                let id = format!("s{index}");
                let needs: Vec<String> = needs.iter().map(|need| format!("s{need}")).collect();
                draft_step(&id, &needs)
            })
            .collect();
        let draft = Draft::new("p", steps);
        let flow = draft.check().unwrap();
        let order = flow.run_order();
        prop_assert_eq!(order.len(), graph.len());

        let mut seen = vec![false; graph.len()];
        let mut previous_depth = 0_usize;
        let expected = longest_depths(&graph);
        for entry in &order {
            prop_assert!(entry.index < graph.len());
            prop_assert!(!seen[entry.index]);
            seen[entry.index] = true;
            prop_assert!(entry.depth.is_some());
            prop_assert_eq!(entry.depth, Some(expected[entry.index]));
            let depth = entry.depth.unwrap_or(0);
            prop_assert!(depth >= previous_depth);
            previous_depth = depth;
            for need in &graph[entry.index] {
                prop_assert!(seen[*need], "need {need} must come before {}", entry.index);
                prop_assert!(expected[*need].saturating_add(1) <= depth);
            }
        }
        prop_assert!(seen.into_iter().all(|placed| placed));
    }

    #[test]
    fn duplicate_ids_are_refused(
        steps in proptest::collection::vec("[a-z]{1,4}", 2..8),
    ) {
        let has_duplicate = {
            let mut sorted = steps.clone();
            sorted.sort();
            sorted.windows(2).any(|pair| pair.first() == pair.last())
        };
        let draft = Draft::new(
            "p",
            steps
                .iter()
                .map(|id| draft_step(id, &[]))
                .collect(),
        );
        prop_assert_eq!(draft.check().is_err(), has_duplicate);
    }

    #[test]
    fn unknown_needs_are_refused(
        count in 1usize..6,
        index in any::<prop::sample::Index>(),
        missing in "[a-z]{1,5}",
    ) {
        let steps: Vec<DraftStep> = (0..count)
            .map(|i| draft_step(&format!("s{i}"), &[]))
            .collect();
        let mut draft = Draft::new("p", steps);
        let target = index.index(count);
        let missing = if draft.steps.iter().any(|step| step.id == missing) {
            format!("{missing}x")
        } else {
            missing
        };
        if let Some(step) = draft.steps.get_mut(target) {
            step.needs = vec![missing.clone()];
        }
        let result = draft.check();
        prop_assert!(
            matches!(result, Err(FlowError::UnknownNeed { ref needs, .. }) if needs == &missing),
            "{result:?}"
        );
    }

    #[test]
    fn cycles_are_refused_back_edges(
        count in 2usize..8,
        index in any::<prop::sample::Index>(),
    ) {
        let i = index.index(count);
        let steps: Vec<DraftStep> = (0..count)
            .map(|n| draft_step(&format!("s{n}"), &[]))
            .collect();
        let mut draft = Draft::new("p", steps);
        if let Some(step) = draft.steps.get_mut(i) {
            step.needs = vec![format!("s{i}")];
        }
        prop_assert!(matches!(draft.check(), Err(FlowError::Cycle(_))));
    }
}
