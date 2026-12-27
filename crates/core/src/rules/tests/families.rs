use crate::{ProcessKey, rules::with_descendants, testing::FakeLinux};

fn family(linux: &FakeLinux, top: u32) -> Vec<u32> {
    let state = linux.state();
    let top = state.snapshot.process(top).map_or(ProcessKey { pid: top, start_ticks: 1 }, |top| top.key);
    with_descendants(&state.snapshot, top).iter().map(|key| key.pid).collect()
}

#[test]
fn a_family_is_everything_below_a_process_with_parents_first() {
    let linux = FakeLinux::new();
    for (pid, parent) in [(2000, 900), (2001, 2000), (2002, 2000), (2003, 2001), (2004, 2003), (3000, 900)] {
        linux.process(pid, parent, "node");
    }
    assert_eq!(family(&linux, 2000), [2000, 2001, 2002, 2003, 2004]);
    assert_eq!(family(&linux, 2002), [2002]);
    assert_eq!(family(&linux, 4000), [0; 0], "it has ended");
}

#[test]
fn a_number_that_was_used_again_does_not_make_a_stranger_the_parent() {
    let linux = FakeLinux::new();
    linux.process(2000, 2001, "node");
    linux.process(2001, 2000, "node");
    assert_eq!(family(&linux, 2000), [2000, 2001]);
    assert_eq!(family(&linux, 2001), [2001], "its child started before it");
}
