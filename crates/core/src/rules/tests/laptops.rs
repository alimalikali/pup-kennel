//! Pretend laptops, one per situation.

use crate::{Agent, testing::FakeLinux};

pub const NODE: &str = "/home/ali/.nvm/versions/node/v22.11.0/bin/node";

/// A terminal window (2000) with a shell in it (2001).
pub fn terminal(linux: &FakeLinux) {
    linux.process(2000, 900, "gnome-terminal-").args(&["/usr/libexec/gnome-terminal-server"]);
    linux.process(2001, 2000, "bash").args(&["bash"]).exe("/usr/bin/bash").terminal(2001).cwd("/home/ali");
}

/// The four processes of `npm run dev` in a Next.js project from `first` on, and its server on `port`.
pub fn next_js(linux: &FakeLinux, first: u32, parent: u32, dir: &str, port: u16) {
    let bin = format!("{dir}/node_modules/.bin/next");
    linux.process(first, parent, "npm run dev").args(&["npm run dev"]).exe(NODE).cwd(dir);
    linux.process(first + 1, first, "sh").args(&["sh", "-c", "next dev"]).exe("/usr/bin/dash").cwd(dir);
    linux.process(first + 2, first + 1, "node").args(&["node", &bin, "dev"]).exe(NODE).cwd(dir);
    linux
        .process(first + 3, first + 2, "next-server (v1")
        .args(&["next-server (v15.1.0)"])
        .exe(NODE)
        .cwd(dir);
    linux.process(first + 4, first + 3, "node").args(&["node", "/w/postcss.js"]).exe(NODE).cwd(dir);
    linux.listen(first + 3, port);
}

/// Let everything from `first` to `last` carry the mark of an AI tool.
pub fn mark(linux: &FakeLinux, first: u32, last: u32, agent: Agent) {
    for (key, details) in &mut linux.state().details {
        if (first..=last).contains(&key.pid) {
            details.agent = Some(agent);
        }
    }
}

pub fn npm_in_a_terminal() -> FakeLinux {
    let linux = FakeLinux::new();
    terminal(&linux);
    next_js(&linux, 3000, 2001, "/home/ali/Dev/ledgerly", 3000);
    linux
}
