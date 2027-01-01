# Contributing

Thank you for helping. Bug reports, ideas, better wording and code are all welcome.

## Report a bug or suggest something

Open an [issue](https://github.com/alimalikali/pup-kennel/issues/new/choose). For a bug, the output of `kennel doctor`
helps most. Read it before you paste it, and remove what is private. For a security problem, follow
[SECURITY.md](SECURITY.md) instead.

Before you write a larger change, open an issue first. That saves you work when the idea does not fit.

## Change the code

You need Linux with systemd, and Rust from <https://rustup.rs>. rustup picks the right version by itself.

```bash
sudo apt install build-essential libfontconfig-dev python3-venv
git clone https://github.com/alimalikali/pup-kennel
cd pup-kennel
cargo run -p kennel-app                              # the window, with your own laptop
cargo run -p kennel-app --features demo -- --demo    # the window, with a pretend laptop
cargo run -p kennel-cli -- list                      # the command
```

In the demo nothing real is stopped, so it is the safe place to try buttons. It also draws pictures without a screen:

```bash
cargo run -p kennel-app --features demo -- --demo --screenshot /tmp/ports.png --show ports
```

[docs/DESIGN.md](docs/DESIGN.md) explains the parts and the decisions. Three of them matter for every change:

- `crates/core` holds the rules and knows nothing about Linux APIs. The window and the command only put parts together.
- Whatever can lose work asks first and says what would happen. Nothing of the system is ever stopped.
- No root, no network calls, no `unsafe` code.

## Send it

1. Fork the repository and make a branch.
2. Add a test that fails without your change.
3. Run what GitHub will run:

   ```bash
   cargo fmt --all
   cargo clippy --workspace --all-targets --all-features -- -D warnings
   cargo test --workspace --all-features
   ```

4. If people will notice the change, add a line to [CHANGELOG.md](CHANGELOG.md).
5. Open a pull request. Say what changes for people, and add a picture when the window looks different.

Your work is published under the [MIT licence](LICENSE), like the rest. Please follow the
[code of conduct](CODE_OF_CONDUCT.md).

## Make a release

For maintainers:

1. Set the version in `Cargo.toml`, run `cargo check` so that `Cargo.lock` follows, and give the version a date in
   `CHANGELOG.md`.
2. Push that to `main` and wait until CI is green.
3. Push a tag with the same version, such as `git tag v0.2.0 && git push origin v0.2.0`.
4. GitHub builds the package and makes a draft. Try its package, then press Publish on the
   [releases page](https://github.com/alimalikali/pup-kennel/releases). From then on `install.sh` installs it.
