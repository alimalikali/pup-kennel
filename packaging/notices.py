#!/usr/bin/env python3
"""Write the licences of everything inside the two programs to one file.

    packaging/notices.py <file to write>

It asks cargo which crates end up in `kennel` and `pup-kennel`, and takes the licence texts from the folders
of those crates, each text once. It fails when a crate has no licence that a program under the MIT licence
can live with.
"""

import json
import re
import subprocess
import sys
import textwrap
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROGRAMS = ["kennel-cli", "kennel-app"]
TARGET = "x86_64-unknown-linux-gnu"

ALLOWED = {
    "0BSD",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "ISC",
    "MIT",
    "MIT-0",
    "MPL-2.0",
    "OFL-1.1",
    "Ubuntu-font-1.0",
    "Unicode-3.0",
    "Unicode-DFS-2016",
    "Unlicense",
    "Zlib",
    "LicenseRef-Slint-Royalty-free-2.0",
}

LICENCE_FILE = re.compile(r"(licen[cs]e|copying|copyright|notice|unlicense)", re.IGNORECASE)
LINE = "=" * 100

INTRODUCTION = """\
Pup Kennel contains the work of many people. This file names it, with the licences it came with.

The window is made with Slint, https://slint.dev, under the Slint Royalty-free Desktop, Mobile, and Web
Applications License 2.0.
The letters are Barlow by Jeremy Tribby, https://github.com/jpt/barlow, under the SIL Open Font License 1.1.
The Rust standard library is Copyright (c) The Rust Project Contributors, under MIT OR Apache-2.0.

These crates are part of the programs:
"""

# For crates that name a licence and come without its text.
MIT = "MIT License\n\nCopyright (c) the authors\n\n" + (ROOT / "LICENSE").read_text().split("\n\n", 2)[2].strip()
APACHE = Path("/usr/share/common-licenses/Apache-2.0").read_text().strip()


def cargo(*arguments):
    command = ["cargo", *arguments, "--locked"]
    return subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout


def crates_inside():
    """The crates in the two programs, without the ones that only run while they are built."""
    lines = cargo(
        "tree", *(f"--package={program}" for program in PROGRAMS),
        f"--target={TARGET}", "--edges=normal,no-proc-macro", "--prefix=none", "--format={p}",
    ).splitlines()
    names = {tuple(line.split()[:2]) for line in lines if line}
    metadata = json.loads(cargo("metadata", "--format-version=1", f"--filter-platform={TARGET}"))
    ours = set(metadata["workspace_members"])
    return sorted(
        (
            crate for crate in metadata["packages"]
            if (crate["name"], f"v{crate['version']}") in names and crate["id"] not in ours
        ),
        key=lambda crate: (crate["name"], crate["version"]),
    )


def is_allowed(expression):
    """Whether an SPDX expression such as `(MIT OR GPL-3.0-only) AND ISC` leaves a choice from the list."""
    # Older crates write `MIT/Apache-2.0`.
    words = re.findall(r"[()]|[^\s()]+", expression.replace("/", " OR "))

    def either():
        result = both()
        while words and words[0] == "OR":
            words.pop(0)
            result = both() or result
        return result

    def both():
        result = one()
        while words and words[0] == "AND":
            words.pop(0)
            result = one() and result
        return result

    def one():
        word = words.pop(0)
        if word == "(":
            result = either()
            words.pop(0)
            return result
        if words and words[0] == "WITH":
            word = f"{word} WITH {words[1]}"
            del words[:2]
        return word in ALLOWED

    return either()


def licence_texts(crate):
    """The texts that come with a crate, except those of licences that it offers but Kennel does not use."""
    folder = Path(crate["manifest_path"]).parent
    files = {file for file in folder.iterdir() if LICENCE_FILE.match(file.name)}
    files |= {file for file in folder.glob("LICENSES/*") if is_allowed(file.stem)}
    if crate["license_file"]:
        files.add(folder / crate["license_file"])
    texts = [file.read_text(encoding="utf-8", errors="replace").strip() for file in sorted(files) if file.is_file()]
    if texts:
        return texts
    if "MIT" in crate["license"]:
        return [MIT]
    if "Apache-2.0" in crate["license"]:
        return [APACHE]
    sys.exit(f"{crate['name']} {crate['version']} ({crate['license']}) comes without the text of its licence")


def listed(crate):
    home = crate["repository"] or crate["homepage"] or f"https://crates.io/crates/{crate['name']}"
    return f"{crate['name']} {crate['version']}, {crate['license']}, {home}"


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    crates = crates_inside()
    refused = [
        f"{crate['name']} {crate['version']}: {crate['license'] or 'names no licence'}"
        for crate in crates
        if not is_allowed(crate["license"] or "none")
    ]
    if refused:
        sys.exit("These crates have a licence that is not on the list in packaging/notices.py:\n" + "\n".join(refused))

    # Copies of the same text often differ in their line breaks only.
    texts, users = {}, defaultdict(list)
    for crate in crates:
        for text in licence_texts(crate):
            words = " ".join(text.split())
            texts.setdefault(words, text)
            users[words].append(f"{crate['name']} {crate['version']}")
    standard = " ".join(MIT.split())
    texts.setdefault(standard, MIT)
    users[standard].append("the Rust standard library")

    parts = [INTRODUCTION, *map(listed, crates)]
    for words, text in texts.items():
        parts += ["", LINE, *textwrap.wrap("For " + ", ".join(users[words]) + ":", 100, break_on_hyphens=False), "", text]
    parts += ["", LINE, "For the Barlow fonts:", "", (ROOT / "assets/fonts/OFL.txt").read_text(encoding="utf-8").strip()]
    Path(sys.argv[1]).write_text("\n".join(parts) + "\n", encoding="utf-8")
    print(f"{sys.argv[1]}: {len(crates)} crates, {len(texts) + 1} licence texts")


if __name__ == "__main__":
    main()
