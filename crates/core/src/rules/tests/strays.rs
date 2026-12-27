use super::{laptops, look, numbers, pids};
use crate::Origin;

#[test]
fn npm_run_dev_in_a_terminal_is_one_dev_server_with_all_its_helpers() {
    let overview = look(&laptops::npm_in_a_terminal(), &[]);
    let [stray] = overview.strays.as_slice() else { panic!("{:?}", overview.strays) };
    assert_eq!(
        (stray.key.pid, stray.name.as_str(), stray.command.as_str()),
        (3000, "ledgerly", "npm run dev")
    );
    assert_eq!(pids(stray), [3000, 3001, 3002, 3003, 3004]);
    assert_eq!((numbers(&stray.ports), &stray.origin), (vec![3000], &Origin::Terminal));
    assert!(!stray.left_running, "its terminal is open");
}
