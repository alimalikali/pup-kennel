use std::{fs::File, hint::black_box, io, os::unix::fs::FileExt};

use kennel_core::Agent;

/// Larger than nearly every environment, so that one read is enough.
const USUAL: usize = 32 * 1024;
/// Linux allows an environment of a few MB. Nobody sane has one.
const MOST: usize = 8 << 20;

const MARKS: [(&[u8], Agent); 5] = [
    (b"CLAUDECODE", Agent::ClaudeCode),
    (b"CODEX_THREAD_ID", Agent::Codex),
    (b"CODEX_SANDBOX", Agent::Codex),
    (b"CURSOR_AGENT", Agent::Cursor),
    (b"GEMINI_CLI", Agent::GeminiCli),
];

/// Look for the mark of an AI tool in an environment, such as `/proc/<pid>/environ`.
///
/// Environments hold secrets. The only thing that leaves this function is which tool it was, and what
/// was read is overwritten. That is also why the buffer never grows: growing would leave a copy behind.
pub fn agent_in(environment: &File) -> Option<Agent> {
    let mut size = USUAL;
    loop {
        let mut buffer = vec![0; size];
        let length = fill(environment, &mut buffer);
        let agent = buffer.get(..length).and_then(find_mark);
        buffer.fill(0);
        // Without this the compiler may leave the line above out, because nobody reads the buffer again.
        black_box(&buffer);
        if length < size || size >= MOST {
            return agent;
        }
        size *= 4;
    }
}

/// Read until the end of the file or of the buffer. Whatever stops it early, what was read counts.
fn fill(file: &File, buffer: &mut [u8]) -> usize {
    let mut filled = 0;
    while let Some(rest) = buffer.get_mut(filled..).filter(|rest| !rest.is_empty()) {
        match file.read_at(rest, filled as u64) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    filled
}

fn find_mark(environment: &[u8]) -> Option<Agent> {
    let value = |name: &[u8]| {
        environment
            .split(|&byte| byte == 0)
            .find_map(|entry| entry.strip_prefix(name)?.strip_prefix(b"="))
            .filter(|value| !matches!(*value, b"" | b"0"))
    };
    MARKS
        .iter()
        .find_map(|&(name, agent)| value(name).map(|_| agent))
        .or_else(|| value(b"AI_AGENT").map(from_shared_mark))
}

/// The shared mark starts with the name of the tool, as in `claude-code_2-1-358_agent`, `codex/0.80` or
/// `gemini-cli`. Its first word is enough to know the tool.
fn from_shared_mark(value: &[u8]) -> Agent {
    let word = value.split(|byte| matches!(byte, b'_' | b'/' | b'-')).next().unwrap_or_default();
    match word.to_ascii_lowercase().as_slice() {
        b"claude" | b"claudecode" => Agent::ClaudeCode,
        b"codex" => Agent::Codex,
        b"cursor" => Agent::Cursor,
        b"gemini" => Agent::GeminiCli,
        _ => Agent::Other,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn agent(entries: &[&str]) -> Option<Agent> {
        let mut file = tempfile::tempfile().unwrap();
        for entry in entries {
            file.write_all(entry.as_bytes()).unwrap();
            file.write_all(b"\0").unwrap();
        }
        agent_in(&file)
    }

    #[test]
    fn knows_the_tools_by_their_marks() {
        for (mark, expected) in [
            ("CLAUDECODE=1", Agent::ClaudeCode),
            ("CODEX_THREAD_ID=0199-ab", Agent::Codex),
            ("CODEX_SANDBOX=seatbelt", Agent::Codex),
            ("CURSOR_AGENT=1", Agent::Cursor),
            ("GEMINI_CLI=1", Agent::GeminiCli),
            ("AI_AGENT=claude-code_2-1-358_agent", Agent::ClaudeCode),
            ("AI_AGENT=claude-code/2.1.0", Agent::ClaudeCode),
            ("AI_AGENT=codex", Agent::Codex),
            ("AI_AGENT=cursor-agent", Agent::Cursor),
            ("AI_AGENT=gemini-cli/0.9", Agent::GeminiCli),
            ("AI_AGENT=aider_0.90", Agent::Other),
        ] {
            assert_eq!(agent(&["HOME=/home/ali", mark, "PATH=/usr/bin"]), Some(expected), "{mark}");
        }
        assert_eq!(
            agent(&["AI_AGENT=other", "CODEX_SANDBOX=1"]),
            Some(Agent::Codex),
            "a tool's own mark wins"
        );
    }

    #[test]
    fn a_mark_that_is_off_or_only_looks_alike_does_not_count() {
        for entry in [
            "CLAUDECODE=",
            "CLAUDECODE=0",
            "CLAUDECODE",
            "MY_CLAUDECODE=1",
            "CLAUDECODE_X=1",
            "X=CLAUDECODE=1",
            "AI_AGENT=",
        ] {
            assert_eq!(agent(&["A=b", entry]), None, "{entry}");
        }
        assert_eq!(agent(&[]), None);
    }

    #[test]
    fn finds_a_mark_at_the_end_of_a_huge_environment() {
        let filler = format!("FILLER={}", "x".repeat(200_000));
        assert_eq!(agent(&[&filler, "GEMINI_CLI=1"]), Some(Agent::GeminiCli));
    }
}
