use crate::files::number;

/// The fields of `/proc/<pid>/stat` that Kennel uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat<'a> {
    /// The raw name. It can hold any byte, also spaces, brackets and line breaks.
    pub name: &'a [u8],
    pub parent: u32,
    pub group: u32,
    pub session: u32,
    pub has_terminal: bool,
    /// Processor time of all its threads.
    pub cpu_ticks: u64,
    pub start_ticks: u64,
    pub resident_pages: u64,
}

impl<'a> Stat<'a> {
    /// `None` when the line is cut off, which happens when the process ends in between.
    pub fn parse(line: &'a [u8]) -> Option<Self> {
        let open = line.iter().position(|&byte| byte == b'(')?;
        // Only the last bracket ends the name, because the name may hold brackets too.
        let close = line.iter().rposition(|&byte| byte == b')')?;
        let name = line.get(open + 1..close)?;
        let mut fields = line.get(close + 2..)?.split(|&byte| byte == b' ');
        // Behind the name come: state, parent, group, session, terminal, 6 others, user time, system
        // time, 6 others, start time, size, resident pages.
        Some(Self {
            name,
            parent: number(fields.nth(1)?) as u32,
            group: number(fields.next()?) as u32,
            session: number(fields.next()?) as u32,
            has_terminal: number(fields.next()?) != 0,
            cpu_ticks: number(fields.nth(6)?) + number(fields.next()?),
            start_ticks: number(fields.nth(6)?),
            resident_pages: number(fields.nth(1)?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REST: &str =
        "S 7 42 43 34816 42 4194304 1 0 0 0 250 50 9 9 20 0 1 0 8812 23 640 18446744073709551615";

    #[test]
    fn reads_the_fields_behind_the_name() {
        let line = format!("42 (node) {REST}\n");
        let expected = Stat {
            name: b"node",
            parent: 7,
            group: 42,
            session: 43,
            has_terminal: true,
            cpu_ticks: 300,
            start_ticks: 8812,
            resident_pages: 640,
        };
        assert_eq!(Stat::parse(line.as_bytes()), Some(expected));
    }

    #[test]
    fn a_name_can_hold_spaces_brackets_line_breaks_and_broken_text() {
        for name in [&b"Web Content"[..], b"(sd-pam)", b"a) S 1 1 (b", b"x\ny", b"", b"\xff\xfe) R"] {
            let line = [b"42 (", name, b") ", REST.as_bytes()].concat();
            let stat = Stat::parse(&line).unwrap();
            assert_eq!((stat.name, stat.parent, stat.start_ticks), (name, 7, 8812), "{name:?}");
        }
    }

    #[test]
    fn a_dying_process_has_no_group() {
        let stat = Stat::parse(b"42 (sh) Z 7 -1 -1 0 -1 4 0 0 0 0 1 2 0 0 20 0 1 0 8812 0 0").unwrap();
        assert_eq!((stat.group, stat.session, stat.has_terminal), (0, 0, false));
    }

    #[test]
    fn a_cut_line_is_no_process() {
        for line in
            ["", "42", "42 (no", "42 (node)", "42 (node) S 7 42", ")(", "42 (node) S 7 42 43 0 -1 4 0"]
        {
            assert_eq!(Stat::parse(line.as_bytes()), None, "{line:?}");
        }
    }
}
