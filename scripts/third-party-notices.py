#!/usr/bin/env python3
"""Print the third-party notices for some of this workspace's programs.

    scripts/third-party-notices.py [--json] <target> <crate>...

The release workflow packs the text next to each binary. The docs site shows the JSON.

The licenses of the crates built into a binary ask for their copyright and license notices to
travel with it. This prints every crate in the program's dependency tree, then the license files
those crates ship, each text once.

It reads the files out of the crates instead of asking a tool for the text of the declared
license, because the notices that matter are often nested: QuickJS, libwebp and AWS-LC each keep
theirs beside the C sources a Rust crate wraps.

A crate that ships no license file gets the standard text of its license with its authors named.
If there is no standard text for that license here, the script fails: add one to STANDARD.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RULE = "=" * 80

LICENSE_FILE = re.compile(r"(un)?licen[cs]e|copying|copyright|notice|patents", re.IGNORECASE)
NOT_BUILT_IN = {".github", "benches", "docs", "examples", "resources", "target", "test", "tests"}
CODE = {".c", ".h", ".rs", ".yml", ".yaml", ".toml", ".py"}

# Standard texts for crates that declare a license but ship no file. A license expression uses
# the first of these that it names.
STANDARD = {
    "MIT": ROOT / "LICENSE-MIT",
    "Apache-2.0": ROOT / "LICENSE-APACHE",
    "BSD-3-Clause": ROOT / "scripts/licenses/BSD-3-Clause.txt",
    "MPL-2.0": ROOT / "scripts/licenses/MPL-2.0.txt",
}

IJG = "This software is based in part on the work of the Independent JPEG Group."


def cargo(*args):
    return subprocess.run(
        ["cargo", *args], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout


def tree(crate, target):
    """The (name, version) of everything built into `crate`, itself excluded."""
    lines = cargo(
        "tree", "--locked", "-p", crate, "--target", target,
        "-e", "normal", "--prefix", "none", "--format", "{p}",
    ).splitlines()
    found = {tuple(line.split()[:2]) for line in lines if line.strip()}
    return sorted((name, version[1:]) for name, version in found if name != crate)


def license_files(package):
    base = Path(package["manifest_path"]).parent
    # tauler's own crates are covered by the license files packed beside this one. Only what
    # they vendor needs a notice, and that lives in `src`.
    ours = package["source"] is None
    for path in sorted((base / "src" if ours else base).rglob("*")):
        inside = path.relative_to(base)
        if not path.is_file() or path.suffix.lower() in CODE:
            continue
        if NOT_BUILT_IN.intersection(inside.parts[:-1]):
            continue
        if "LICENSES" not in inside.parts and not LICENSE_FILE.match(path.name):
            continue
        # A crate offered under the GPL or something permissive is used under the latter.
        if "GPL" in path.name and " OR " in (package["license"] or ""):
            continue
        yield path


def standard_text(package):
    declared = package["license"] or ""
    for name, path in STANDARD.items():
        if re.search(rf"(?<![\w.-]){re.escape(name)}(?![\w.-])", declared):
            text = path.read_text()
            if name in ("MIT", "BSD-3-Clause"):
                names = [re.sub(r"\s*<.*>", "", author) for author in package["authors"]]
                authors = ", ".join(filter(None, names)) or f"the {package['name']} authors"
                text = re.sub(r"(?m)^Copyright .*$", lambda _: f"Copyright (c) {authors}", text)
            return text
    sys.exit(f"{package['name']}: no license file, and no standard text for {declared!r}")


def notices(target, crates):
    """Every crate built into `crates`, and each distinct license text with the crates using it."""
    packages = {
        (p["name"], p["version"]): p
        for p in json.loads(cargo("metadata", "--locked", "--format-version", "1"))["packages"]
    }
    used = [packages[key] for key in sorted({key for crate in crates for key in tree(crate, target)})]

    texts = {}
    for package in used:
        found = [path.read_text(errors="replace") for path in license_files(package)]
        if not found and package["source"] is not None:
            found = [standard_text(package)]
        for text in found:
            entry = texts.setdefault(" ".join(text.split()), {"text": text.strip(), "users": []})
            label = f"{package['name']} {package['version']}"
            if label not in entry["users"]:
                entry["users"].append(label)

    listed = [
        {
            "name": p["name"],
            "version": p["version"],
            "license": p["license"] or "see its license file",
            "url": f"https://crates.io/crates/{p['name']}/{p['version']}",
        }
        for p in used
        if p["source"] is not None
    ]
    return {"crates": listed, "texts": list(texts.values())}


def print_text(crates, found):
    names = ", ".join(crates)
    print(f"Third-party notices for {names}\n")
    print("The crates below are built in. Their license texts follow the list.")
    print("The source code of each crate is available at its address.")
    print("The Rust standard library's notices are in COPYRIGHT-library.html.\n")
    if any("IJG" in c["license"] for c in found["crates"]):
        print(f"{IJG}\n")
    for c in found["crates"]:
        print(f"{c['name']} {c['version']} ({c['license']})\n  {c['url']}")
    for entry in found["texts"]:
        print(f"\n{RULE}\n{', '.join(entry['users'])}\n{RULE}\n\n{entry['text']}")


if __name__ == "__main__":
    arguments = sys.argv[1:]
    as_json = arguments[:1] == ["--json"]
    target, *crates = arguments[as_json:] or [None]
    if not crates:
        sys.exit(__doc__)
    found = notices(target, crates)
    if as_json:
        json.dump(found, sys.stdout)
    else:
        print_text(crates, found)
