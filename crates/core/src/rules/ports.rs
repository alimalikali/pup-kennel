use crate::Port;

/// Put the port that people visit first, and the others behind it, lowest first.
///
/// It is the saved one, else the one that the command names, else the lowest that is neither for a
/// debugger nor one that Linux handed out by chance.
pub fn main_first(ports: &mut Vec<Port>, saved: Option<Port>, command: &str) {
    ports.sort_unstable();
    ports.dedup();
    let named = || numbers(command).find_map(|number| ports.iter().position(|port| port.get() == number));
    let usual = || {
        let is_debugger = |port: &Port| (9229..=9240).contains(&port.get());
        let is_random = |port: &Port| port.get() > 32_767;
        ports
            .iter()
            .position(|port| !is_debugger(port) && !is_random(port))
            .or_else(|| ports.iter().position(|port| !is_debugger(port)))
    };
    let main =
        saved.and_then(|saved| ports.iter().position(|&port| port == saved)).or_else(named).or_else(usual);
    if let Some(main) = main {
        ports[..=main].rotate_right(1);
    }
}

fn numbers(text: &str) -> impl Iterator<Item = u16> + '_ {
    text.split(|character: char| !character.is_ascii_digit()).filter_map(|digits| digits.parse().ok())
}
