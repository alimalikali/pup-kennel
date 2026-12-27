use crate::Port;

/// Put the port that people visit first, and the others behind it, lowest first.
///
/// It is the saved one, else the one that the command names, else the lowest that Linux did not hand out
/// by chance. A command names the port of its debugger too, and that one comes first only when it is saved.
pub fn main_first(ports: &mut Vec<Port>, saved: Option<Port>, command: &str) {
    ports.sort_unstable();
    ports.dedup();
    let find =
        |fits: &dyn Fn(u16) -> bool| ports.iter().position(|&port| !is_debugger(port) && fits(port.get()));
    let named = || numbers(command).find_map(|number| find(&|port| port == number));
    let usual = || find(&|port| port <= 32_767).or_else(|| find(&|_| true));
    let main =
        saved.and_then(|saved| ports.iter().position(|&port| port == saved)).or_else(named).or_else(usual);
    if let Some(main) = main {
        ports[..=main].rotate_right(1);
    }
}

/// Whether an open port says that a project can be visited. Node.js opens the port for its debugger long
/// before the server is there.
pub fn is_for_visitors(port: Port, saved: Option<Port>) -> bool {
    saved == Some(port) || !is_debugger(port)
}

fn is_debugger(port: Port) -> bool {
    (9229..=9240).contains(&port.get())
}

fn numbers(text: &str) -> impl Iterator<Item = u16> + '_ {
    text.split(|character: char| !character.is_ascii_digit()).filter_map(|digits| digits.parse().ok())
}
