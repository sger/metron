//! Scope, tree, sort, pinning, apps, closed rows and the held order.

mod common;

use std::collections::HashSet;

use common::{List, app, child, names, row};
use metron_sampler::{ProcessRow, ProcessStatus, QosClass};
use metron_view::columns::{Column, Preset};
use metron_view::list::{Arrangement, Layout, Query, RowTitle, Scope, app_row_id, is_active};

fn flat() -> Query {
    Query {
        layout: Layout::Flat,
        ..Query::default()
    }
}

fn by_pid() -> Query {
    Query {
        sort: Column::Pid,
        ascending: true,
        ..Query::default()
    }
}

fn average(avg: f64, r: ProcessRow) -> ProcessRow {
    ProcessRow {
        cpu_avg_pct: Some(avg),
        ..r
    }
}

fn with_status(status: impl Into<Option<ProcessStatus>>, r: ProcessRow) -> ProcessRow {
    ProcessRow {
        status: status.into(),
        ..r
    }
}

fn set(pids: &[i32]) -> HashSet<i32> {
    pids.iter().copied().collect()
}

/// kernel_task (0, its own parent) → launchd (1, restricted) → apps.
fn sample() -> List {
    List::of(&[
        child(0, row(0, "kernel_task", None)),
        child(0, row(1, "launchd", None)),
        child(1, row(100, "Finder", 0.0)),
        child(1, average(8.0, row(200, "Xcode", 12.0))),
        child(200, average(40.0, row(201, "swift-frontend", 90.0))),
        child(200, average(0.05, row(202, "SourceKitService", 0.0))),
        child(1, average(0.2, row(300, "zsh", 0.0))),
        child(999, row(400, "orphan", 3.0)), // parent not in the table
    ])
}

mod order {
    use super::*;

    #[test]
    fn active_means_cpu_now_or_recently() {
        assert!(is_active(&average(0.02, row(1, "", 1.0))));
        assert!(!is_active(&average(0.02, row(1, "", 0.9)))); // an idle helper woke up
        assert!(is_active(&average(0.1, row(1, "", 0.0))));
        assert!(!is_active(&average(0.09, row(1, "", 0.0))));
        assert!(!is_active(&row(1, "", None))); // restricted: no evidence
        // Paused, it would leave the list before anyone could resume it.
        assert!(is_active(&with_status(
            ProcessStatus::Stopped,
            row(1, "", 0.0)
        )));
        assert!(!is_active(&with_status(
            ProcessStatus::Stopped,
            row(1, "", None)
        )));
    }

    #[test]
    fn tree_follows_parents_and_cuts_cycles() {
        let a = sample().arrange(&by_pid());
        assert_eq!(a.roots(), [0, 400]); // kernel_task's self-parent is cut; orphan is a root
        assert_eq!(a.children(0), [1]);
        assert_eq!(a.children(1), [100, 200, 300]);
        assert_eq!(a.children(200), [201, 202]);
        assert!(a.shape.context.is_empty());
        assert_eq!(a.matched_count(), 8);
    }

    #[test]
    fn a_cycle_becomes_one_root_always_the_same() {
        let rows = [
            child(6, row(5, "", 0.0)),
            child(7, row(6, "", 0.0)),
            child(5, row(7, "", 0.0)),
            child(5, row(8, "", 0.0)),
        ];
        for _ in 0..20 {
            let a = List::of(&rows).arrange(&by_pid());
            assert_eq!(a.roots(), [5]);
            assert_eq!(a.children(5), [7, 8]);
            assert_eq!(a.matched_count(), 4);
        }
    }

    #[test]
    fn active_tree_keeps_ancestors_as_context() {
        let a = sample().arrange(&Query {
            scope: Scope::Active,
            ..by_pid()
        });
        // Active: Xcode, swift-frontend, zsh, orphan. Restricted launchd and
        // kernel_task stay as context so the tree is intact.
        assert_eq!(a.roots(), [0, 400]);
        assert_eq!(a.children(1), [200, 300]);
        assert_eq!(a.children(200), [201]);
        assert_eq!(a.shape.context, set(&[0, 1]));
        assert_eq!(a.matched_count(), 4);
    }

    #[test]
    fn filtered_tree_keeps_ancestors_as_context() {
        let a = sample().arrange(&Query {
            filter: "swift".into(),
            ..Query::default()
        });
        assert_eq!(a.roots(), [0]);
        assert_eq!(a.children(200), [201]);
        assert_eq!(a.shape.context, set(&[0, 1, 200]));
        assert!(a.is_context(200) && !a.is_context(201));
        assert_eq!(a.matched_count(), 1);
    }

    /// 0.04 and 0.01 both show as 0.0, so neither goes first.
    #[test]
    fn cpu_sorts_by_what_is_shown() {
        let rows = [
            row(1, "", 0.01),
            row(2, "", 0.04),
            row(3, "", 0.0),
            row(4, "", 0.06),
        ];
        assert_eq!(List::of(&rows).arrange(&flat()).roots(), [4, 1, 2, 3]);
    }

    #[test]
    fn keeping_the_order_still_updates_the_figures() {
        let old = [row(1, "", 9.0), row(2, "", 5.0), row(3, "gone", 1.0)];
        let old = List::of(&old).arrange(&flat());
        let new = [row(1, "", 2.0), row(2, "", 8.0), row(4, "", 50.0)];
        let new = List::of(&new).arrange(&flat());
        assert_eq!(new.roots(), [4, 2, 1]);
        let kept = new.keeping_order(&old);
        assert_eq!(kept.shape, old.shape); // 4 waits, 1 and 2 don't trade places
        assert_eq!(kept.row(1).unwrap().cpu_pct, Some(2.0));
        assert_eq!(kept.row(2).unwrap().cpu_pct, Some(8.0));
        assert_eq!(kept.row(3).unwrap().name, "gone");
        assert_eq!(*kept.exited(), set(&[3]));
        // It runs, it just isn't shown yet.
        assert!(kept.row(4).is_some() && kept.matched_count() == 3);
        // And once more, now that its last row isn't in a snapshot.
        let again = List::of(&[row(1, "", 2.0)]).arrange(&flat());
        assert_eq!(again.keeping_order(&kept).row(3).unwrap().name, "gone");
    }

    #[test]
    fn flat_list_has_no_context() {
        let a = sample().arrange(&Query {
            scope: Scope::Active,
            ..flat()
        });
        assert_eq!(a.roots(), [201, 200, 400, 300]); // CPU % descending, ties by pid
        assert!(a.shape.context.is_empty() && a.children(200).is_empty());
    }

    #[test]
    fn missing_values_sort_last_in_both_directions() {
        let list = List::of(&[
            row(1, "", None),
            row(2, "", 5.0),
            row(3, "", 50.0),
            row(4, "", None),
            row(5, "", 5.0),
        ]);
        assert_eq!(list.arrange(&flat()).roots(), [3, 2, 5, 1, 4]);
        let up = list.arrange(&Query {
            ascending: true,
            ..flat()
        });
        assert_eq!(up.roots(), [2, 5, 3, 1, 4]);
    }

    #[test]
    fn names_sort_case_insensitively_and_numerically() {
        let rows = [
            row(1, "b", 0.0),
            row(2, "A", 0.0),
            row(3, "item10", 0.0),
            row(4, "item9", 0.0),
        ];
        let a = List::of(&rows).arrange(&Query {
            sort: Column::Name,
            ascending: true,
            ..flat()
        });
        assert_eq!(a.roots(), [2, 1, 4, 3]);
    }

    #[test]
    fn notable_statuses_sort_first_either_way() {
        let list = List::of(&[
            row(1, "", 0.0),
            with_status(ProcessStatus::Zombie, row(2, "", 0.0)),
            with_status(ProcessStatus::Sleeping, row(3, "", 0.0)),
            with_status(ProcessStatus::Stopped, row(4, "", 0.0)),
            with_status(None, row(5, "", 0.0)),
        ]);
        let sorted = |ascending| {
            let query = Query {
                sort: Column::Status,
                ascending,
                ..flat()
            };
            list.arrange(&query).roots().to_vec()
        };
        assert_eq!(sorted(true), [4, 2, 1, 3, 5]);
        assert_eq!(sorted(false), [2, 4, 1, 3, 5]);
    }

    #[test]
    fn shape_ignores_numbers_that_dont_reorder() {
        let mut later = sample();
        later.rows[3].cpu_pct = Some(30.0);
        let (a, b) = (sample().arrange(&by_pid()), later.arrange(&by_pid()));
        assert_eq!(a.shape, b.shape);
    }

    #[test]
    fn qos_sorts_by_urgency_with_unknown_last() {
        let qos = |pid, qos| ProcessRow {
            qos,
            ..row(pid, "", 0.0)
        };
        let rows = [
            qos(1, Some(QosClass::Background)),
            qos(2, None),
            qos(3, Some(QosClass::UserInteractive)),
            qos(4, Some(QosClass::Unspecified)),
            qos(5, Some(QosClass::Utility)),
        ];
        let a = List::of(&rows).arrange(&Query {
            sort: Column::Qos,
            ascending: true,
            ..flat()
        });
        assert_eq!(a.roots(), [3, 5, 1, 4, 2]);
    }
}

mod pinning {
    use super::*;

    fn pinned(names_: &[&str], query: Query) -> Query {
        Query {
            pinned: names(names_),
            ..query
        }
    }

    #[test]
    fn flat_puts_pinned_first_in_sort_order() {
        let rows = [
            row(1, "a", 50.0),
            row(2, "cargo", 1.0),
            row(3, "cargo", 9.0),
            row(4, "b", 30.0),
        ];
        let a = List::of(&rows).arrange(&pinned(&["cargo"], flat()));
        assert_eq!(a.roots(), [3, 2, 1, 4]);
        assert_eq!(*a.pinned(), set(&[2, 3]));
    }

    #[test]
    fn pinned_rows_ignore_scope_and_filter() {
        let list = List::of(&[row(1, "idle", 0.0), row(2, "busy", 5.0)]);
        let active = list.arrange(&pinned(
            &["idle"],
            Query {
                scope: Scope::Active,
                ..flat()
            },
        ));
        assert_eq!(active.roots(), [1, 2]);
        let filtered = list.arrange(&pinned(
            &["idle"],
            Query {
                filter: "busy".into(),
                ..flat()
            },
        ));
        assert_eq!(filtered.roots(), [1, 2]);
        assert_eq!(filtered.matched_count(), 2);
    }

    #[test]
    fn tree_lifts_pinned_row_with_its_subtree() {
        // Xcode (200) is pinned: it leaves launchd and its children follow.
        let a = sample().arrange(&pinned(&["Xcode"], by_pid()));
        assert_eq!(a.roots(), [200, 0, 400]);
        assert_eq!(a.children(200), [201, 202]);
        assert_eq!(a.children(1), [100, 300]);
        assert_eq!(*a.pinned(), set(&[200]));
    }

    #[test]
    fn pinned_row_inside_context_leaves_it_behind() {
        // zsh (300) is active, Finder (100) is not but pinned.
        let a = sample().arrange(&pinned(
            &["Finder"],
            Query {
                scope: Scope::Active,
                ..by_pid()
            },
        ));
        assert_eq!(a.roots(), [100, 0, 400]);
        assert!(a.children(100).is_empty());
        assert_eq!(a.children(1), [200, 300]); // launchd stays as context for the rest
        assert_eq!(a.shape.context, set(&[0, 1]));
    }

    #[test]
    fn pinned_under_pinned_stays_nested() {
        let rows = [
            row(1, "cargo", 1.0),
            child(1, row(2, "cargo", 2.0)),
            child(2, row(3, "rustc", 3.0)),
        ];
        let a = List::of(&rows).arrange(&pinned(&["cargo"], Query::default()));
        assert_eq!(a.roots(), [1]);
        assert_eq!(a.children(1), [2]);
        assert_eq!(a.children(2), [3]);
    }

    #[test]
    fn unknown_pinned_name_changes_nothing() {
        let plain = sample().arrange(&Query::default());
        let nope = sample().arrange(&pinned(&["nope"], Query::default()));
        assert_eq!(plain.shape, nope.shape);
        assert!(nope.pinned().is_empty());
    }
}

/// Rows of processes that have ended.
mod exited {
    use super::*;

    fn rows() -> List {
        List::of(&[row(1, "launchd", 0.0), child(1, row(2, "shell", 5.0))])
    }

    #[test]
    fn tree_keeps_them_under_their_parent_but_does_not_count_them() {
        let list = rows().exited(&[child(2, row(3, "make", 9.0))]);
        let a = list.arrange(&Query::default());
        assert_eq!(a.roots(), [1]);
        assert_eq!(a.children(2), [3]);
        assert!(a.is_exited(3) && a.exited().len() == 1);
        assert_eq!(a.matched_count(), 2);
    }

    #[test]
    fn they_follow_filter_scope_and_sort() {
        let list = rows().exited(&[row(3, "make", 9.0), row(4, "idle", 0.0)]);
        let mut query = Query {
            scope: Scope::Active,
            ..flat()
        };
        let a = list.arrange(&query);
        assert_eq!(a.roots(), [3, 2]);
        assert_eq!(a.matched_count(), 1);
        query.filter = "shell".into();
        let a = list.arrange(&query);
        assert_eq!(a.roots(), [2]);
        assert_eq!(a.matched_count(), 1);
    }

    #[test]
    fn pinned_ones_stay_on_top() {
        let list = rows().exited(&[row(3, "make", 9.0)]);
        let a = list.arrange(&Query {
            filter: "zzz".into(),
            pinned: names(&["make"]),
            ..flat()
        });
        assert_eq!(a.roots(), [3]);
        assert_eq!(*a.pinned(), set(&[3]));
        assert_eq!(a.matched_count(), 0);
    }

    #[test]
    fn a_running_process_with_the_same_pid_wins() {
        let a = rows()
            .exited(&[row(2, "ghost", 0.0)])
            .arrange(&Query::default());
        assert_eq!(a.row(2).unwrap().name, "shell");
        assert!(a.exited().is_empty());
    }

    /// An exited parent outside the filter is context, and still marked.
    #[test]
    fn an_exited_ancestor_is_context() {
        let gone = [
            child(1, row(3, "outer", 0.0)),
            child(3, row(4, "match", 0.0)),
        ];
        let a = rows().exited(&gone).arrange(&Query {
            filter: "match".into(),
            ..Query::default()
        });
        assert_eq!(a.children(3), [4]);
        assert_eq!(a.shape.context, set(&[1, 3]));
        assert_eq!(*a.exited(), set(&[3, 4]));
        assert_eq!(a.matched_count(), 0);
    }
}

/// The Apps layout, totals of closed rows and the held order.
mod apps {
    use super::*;

    fn part(id: u64, memory: u64, r: ProcessRow) -> ProcessRow {
        ProcessRow {
            app_id: Some(id),
            footprint_bytes: Some(memory),
            ..r
        }
    }

    fn gpu(pct: f64, r: ProcessRow) -> ProcessRow {
        ProcessRow {
            gpu_pct: Some(pct),
            ..r
        }
    }

    /// Orbit has three processes, Quill one, launchd belongs to no app.
    fn rows() -> Vec<ProcessRow> {
        vec![
            row(1, "launchd", None),
            child(1, gpu(1.0, part(50, 100, row(10, "Orbit", 5.0)))),
            child(10, gpu(2.0, part(50, 200, row(11, "Orbit Helper", 40.0)))),
            child(10, part(50, 7, row(12, "crashpad", 0.0))),
            child(1, part(60, 50, row(20, "Quill", 20.0))),
        ]
    }

    fn list(rows: &[ProcessRow]) -> List {
        List {
            apps: vec![app(50, "Orbit"), app(60, "Quill")],
            ..List::of(rows)
        }
    }

    fn by_app() -> Query {
        Query {
            layout: Layout::Apps,
            ..Query::default()
        }
    }

    fn filtered(filter: &str) -> Arrangement {
        list(&rows()).arrange(&Query {
            filter: filter.into(),
            ..by_app()
        })
    }

    fn title(name: &str, badge: Option<&str>, spoken: &str) -> RowTitle {
        RowTitle {
            name: name.into(),
            badge: badge.map(Into::into),
            spoken: spoken.into(),
            ..RowTitle::default()
        }
    }

    #[test]
    fn one_row_per_app() {
        let orbit = app_row_id(50);
        let a = list(&rows()).arrange(&by_app());
        // By the app's total; Quill's only process stands for itself.
        assert_eq!(a.roots(), [orbit, 20, 1]);
        assert_eq!(a.children(orbit), [11, 10, 12]);
        let total = a.shown(orbit).unwrap();
        assert_eq!(total.cpu_pct, Some(45.0));
        assert_eq!(total.footprint_bytes, Some(307));
        assert_eq!(total.gpu_pct, Some(3.0));
        assert_eq!(total.user.as_deref(), Some("dev"));
        assert_eq!(total.path.as_deref(), Some("/Applications/Orbit.app"));
        assert!(!total.restricted && total.net_in_per_s.is_none());
        assert_eq!(
            a.title(orbit),
            title("Orbit", Some("3"), "Orbit, 3 processes")
        );
        assert_eq!(a.title(11), title("Orbit Helper", None, "Orbit Helper"));
        assert!(a.totals_note(orbit).unwrap().contains("3 processes"));
        assert_eq!(a.matched_count(), 5); // processes, not rows
    }

    #[test]
    fn hidden_processes_still_count() {
        let orbit = app_row_id(50);
        let a = list(&rows()).arrange(&Query {
            scope: Scope::Active,
            ..by_app()
        });
        assert_eq!(a.roots(), [orbit, 20]);
        assert_eq!(a.children(orbit), [11, 10]);
        assert_eq!(a.title(orbit).badge.as_deref(), Some("3"));
        assert_eq!(a.shown(orbit).unwrap().footprint_bytes, Some(307));
        assert!(!a.group(orbit).unwrap().is_whole);
    }

    #[test]
    fn searching_for_an_app_lists_it_whole() {
        let orbit = app_row_id(50);
        let app = filtered("orbit");
        assert_eq!(app.roots(), [orbit]);
        assert_eq!(app.children(orbit).len(), 3);
        assert!(app.group(orbit).unwrap().is_whole && app.is_filtered());
        let helper = filtered("helper");
        assert_eq!(helper.children(orbit), [11]);
        assert!(!helper.group(orbit).unwrap().is_whole);
        let found = helper.matched().unwrap();
        assert!(found.count == 1 && found.cpu_pct == Some(40.0));
        assert!(filtered("").matched().is_none());
    }

    #[test]
    fn pinning() {
        let orbit = app_row_id(50);
        // The app by its name, though a process has that name too.
        let app = list(&rows()).arrange(&Query {
            filter: "quill".into(),
            pinned: names(&["Orbit"]),
            ..by_app()
        });
        assert_eq!(app.roots(), [orbit, 20]);
        // One of its processes moves out, and still counts for the app.
        let one = list(&rows()).arrange(&Query {
            pinned: names(&["crashpad"]),
            ..by_app()
        });
        assert_eq!(one.roots(), [12, orbit, 20, 1]);
        assert_eq!(one.children(orbit), [11, 10]);
        assert_eq!(one.title(orbit).badge.as_deref(), Some("3"));
    }

    #[test]
    fn an_app_that_quits() {
        let orbit = app_row_id(50);
        let all = rows();
        let left = [all[0].clone(), all[4].clone()];
        let a = list(&left).exited(&all[1..=3]).arrange(&by_app());
        assert!(a.group(orbit).is_none());
        let roots: HashSet<i32> = a.roots().iter().copied().collect();
        assert_eq!(roots, set(&[1, 10, 11, 12, 20]));
        // Only one left: no group, but its row is there for the tick that
        // still shows the old order.
        let left = [all[0].clone(), all[1].clone(), all[4].clone()];
        let one = list(&left).exited(&all[2..=2]).arrange(&by_app());
        assert!(!one.roots().contains(&orbit) && one.row(orbit).is_some());
        let old = list(&all).arrange(&by_app());
        assert!(!one.keeping_order(&old).is_exited(orbit));
    }

    #[test]
    fn row_ids_are_never_real_pids() {
        let max = i32::MAX as u64;
        for id in [0, 1, 50, max - 1, max, u64::MAX] {
            assert!(app_row_id(id) < 0);
        }
        assert_ne!(app_row_id(1), app_row_id(2));
    }

    #[test]
    fn closed_rows_add_up() {
        let open = List::of(&rows()).arrange(&Query::default());
        assert_eq!(open.children(1), [20, 10]);
        let closed = List {
            collapsed: vec![10, 20, 999],
            ..List::of(&rows())
        };
        let closed = closed.arrange(&Query::default());
        // 45 % with its helpers, so it now comes before Quill.
        assert_eq!(closed.children(1), [10, 20]);
        assert_eq!(closed.shown(10).unwrap().cpu_pct, Some(45.0));
        assert_eq!(closed.row(10).unwrap().cpu_pct, Some(5.0));
        assert_eq!(
            closed.title(10),
            title("Orbit", Some("Σ 2"), "Orbit, and 2 processes below it")
        );
        assert_eq!(closed.processes(10).len(), 3);
        assert_eq!(closed.processes(10)[0].pid, 10);
        // Nothing is below it.
        assert_eq!(closed.processes(20).len(), 1);
        assert!(closed.totals_note(20).is_none());
        // The whole subtree, and what the scope hides.
        let root = List {
            collapsed: vec![1],
            ..List::of(&rows())
        };
        let root = root.arrange(&Query {
            scope: Scope::Active,
            ..Query::default()
        });
        assert_eq!(root.shown(1).unwrap().cpu_pct, Some(65.0));
        assert_eq!(root.title(1).badge.as_deref(), Some("Σ 4"));
    }

    #[test]
    fn searching_opens_everything() {
        let list = List {
            collapsed: vec![10],
            ..List::of(&rows())
        };
        let a = list.arrange(&Query {
            filter: "helper".into(),
            ..Query::default()
        });
        assert!(a.totals_note(10).is_none());
    }

    #[test]
    fn held_rows_keep_their_place() {
        let old = [row(1, "", 9.0), row(2, "", 5.0), row(3, "", 1.0)];
        let old = List::of(&old).arrange(&flat());
        assert_eq!(old.roots(), [1, 2, 3]);
        // 3 is now busiest, 2 ended, and 4 and 5 started.
        let now = [
            row(1, "", 0.0),
            row(3, "", 99.0),
            row(4, "", 50.0),
            row(5, "", 60.0),
        ];
        let held = List::of(&now).arrange(&flat()).holding_order(&old);
        assert_eq!(held.roots(), [1, 3, 5, 4]);
        assert_eq!(held.row(3).unwrap().cpu_pct, Some(99.0));
        let later = [
            row(1, "", 0.0),
            row(3, "", 0.0),
            row(4, "", 7.0),
            row(5, "", 0.0),
        ];
        let later = List::of(&later).arrange(&flat()).holding_order(&held);
        assert_eq!(later.roots(), [1, 3, 5, 4]);
    }

    #[test]
    fn held_tree_keeps_each_level() {
        let old = List::of(&rows()).arrange(&Query::default());
        let mut changed = rows();
        changed[3].cpu_pct = Some(90.0);
        changed.push(child(10, row(13, "new", 95.0)));
        let held = List::of(&changed)
            .arrange(&Query::default())
            .holding_order(&old);
        assert_eq!(held.children(1), [20, 10]);
        assert_eq!(held.children(10), [11, 12, 13]);
    }

    #[test]
    fn titles() {
        let python = ProcessRow {
            script: Some("train.py".into()),
            ..row(7, "python3", 0.0)
        };
        let a = List::of(std::slice::from_ref(&python)).arrange(&Query::default());
        let mut expected = title("python3", None, "python3, train.py");
        expected.detail = Some("train.py".into());
        assert_eq!(a.title(7), expected);
        assert!(a.totals_note(7).is_none() && a.title(8).name.is_empty());

        let paused = with_status(ProcessStatus::Stopped, python);
        let a = List::of(std::slice::from_ref(&paused)).arrange(&Query::default());
        expected.detail = Some("Paused · train.py".into());
        expected.is_paused = true;
        expected.spoken += ", paused";
        assert_eq!(a.title(7), expected);
        let gone = List::default().exited(&[paused]).arrange(&Query::default());
        assert!(!gone.title(7).is_paused);
    }

    /// An app is paused when everything of its bundle is; what was only
    /// started from it doesn't count.
    #[test]
    fn paused_apps() {
        let orbit = app_row_id(50);
        let mut rows = rows();
        rows[1].path = Some("/Applications/Orbit.app/Contents/MacOS/Orbit".into());
        rows[2].path = Some("/Applications/Orbit.app/Contents/Helpers/Orbit Helper".into());
        rows[3].path = Some("/usr/local/bin/build".into());
        let title = |rows: &[ProcessRow]| list(rows).arrange(&by_app()).title(orbit);
        assert!(!title(&rows).is_paused);
        rows[1].status = Some(ProcessStatus::Stopped);
        assert!(!title(&rows).is_paused);
        rows[2].status = Some(ProcessStatus::Stopped);
        let paused = title(&rows);
        assert!(paused.is_paused);
        assert_eq!(paused.detail.as_deref(), Some("Paused"));
        assert_eq!(paused.spoken, "Orbit, 3 processes, paused");
        // Only the other program stands still.
        rows[1].status = Some(ProcessStatus::Running);
        rows[2].status = Some(ProcessStatus::Running);
        rows[3].status = Some(ProcessStatus::Stopped);
        assert!(!title(&rows).is_paused);
    }

    #[test]
    fn an_apps_row_means_its_busiest_names() {
        let rows = [
            part(1, 0, row(10, "Safari", 5.0)),
            part(1, 0, row(11, "WebContent", 40.0)),
            part(1, 0, row(12, "WebContent", 1.0)),
            row(20, "zsh", 90.0),
        ];
        let list = List {
            apps: vec![app(1, "Safari")],
            ..List::of(&rows)
        };
        let all = list.arrange(&by_app());
        assert_eq!(all.history_names(app_row_id(1)), ["WebContent", "Safari"]);
        assert_eq!(all.history_names(20), ["zsh"]);
        assert!(all.history_names(999).is_empty());
    }
}

#[test]
fn presets() {
    for preset in Preset::ALL {
        let columns = preset.columns();
        assert!(columns.contains(&Column::Name) && columns.contains(&Column::Cpu));
        assert!(columns.is_sorted(), "{preset:?} isn't in the default order");
    }
    assert_eq!(Preset::Everything.columns().len(), Column::ALL.len());
    assert_eq!(Preset::Essential.columns().len(), 8);
}

#[test]
fn an_empty_arrangement_has_nothing() {
    let a = Arrangement::default();
    assert!(a.roots().is_empty() && a.children(1).is_empty() && a.row(1).is_none());
    assert_eq!(a.title(1), RowTitle::default());
}
