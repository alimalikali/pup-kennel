# Security

Please do not write about a security problem in a public issue. Use
[Report a vulnerability](https://github.com/alimalikali/pup-kennel/security/advisories/new) instead. Only the maintainer
sees it. Say which version you have (`kennel --version`), what somebody could do, and how to see it happen.

Fixes go into the newest release. Older ones get none.

## What to expect of Pup Kennel

- It runs as you, never as root, and never asks for your password.
- It makes no network calls.
- It runs the commands that you saved, as your terminal would. Whoever can write to
  `~/.config/pup-kennel/projects.toml` can therefore run commands as you.
- Logs of projects can hold secrets, so only you can read them.

Anything that breaks one of these is a security problem.
