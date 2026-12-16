#!/usr/bin/env python3
"""Fail when one crate here names a sibling at a version.

These crates are not published to crates.io; consumers take them by git ref, and
inside the workspace a `path` dependency outranks any `version` beside it. So a
version requirement is never exercised here — it is exercised in the consumer,
after a release, where a stale one breaks the published tag outright:

    error: failed to select a version for the requirement `kotor-formats = "^0.1.0"`
    candidate versions found which didn't match: 0.2.0

That happened, and no test caught it, because no test could. This is the check
that would have: intra-repository dependencies carry a path and nothing else.
"""

import json
import subprocess
import sys
import tomllib
from pathlib import Path


def main() -> int:
    meta = json.loads(
        subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--no-deps"],
            capture_output=True,
            text=True,
            check=True,
        ).stdout
    )

    for package in meta["packages"]:
        manifest_path = Path(package["manifest_path"])
        with manifest_path.open("rb") as manifest_file:
            manifest = tomllib.load(manifest_file)
        if not isinstance(manifest["package"].get("version"), str):
            print(
                f"{package['name']} must declare a literal [package] version "
                "for Release Please's Cargo workspace plugin.",
                file=sys.stderr,
            )
            return 1

    canonical = json.loads(Path(".release-please-manifest.json").read_text())["."]
    compatibility = next(
        package["version"] for package in meta["packages"] if package["name"] == "kotor-formats"
    )
    if canonical != compatibility or canonical != Path("VERSION").read_text().strip():
        print("Workspace release, VERSION, and kotor-formats versions differ.", file=sys.stderr)
        return 1

    siblings = {package["name"] for package in meta["packages"]}
    offences = []

    for package in meta["packages"]:
        for dependency in package["dependencies"]:
            if dependency["name"] not in siblings:
                continue
            requirement = dependency.get("req", "*")
            if requirement != "*":
                offences.append(
                    f"  {package['name']} names {dependency['name']} at "
                    f'"{requirement}", but {dependency["name"]} is at '
                    f"{next(p['version'] for p in meta['packages'] if p['name'] == dependency['name'])}"
                )

    if offences:
        print("Intra-repository dependencies must name a path and no version.\n")
        print("\n".join(offences))
        print(
            "\nDrop the version field. Nothing here is published, so it buys "
            "nothing\nand goes stale the moment one crate is released without "
            "the other."
        )
        return 1

    print(f"ok: {len(siblings)} crates, no intra-repository version requirements")
    return 0


if __name__ == "__main__":
    sys.exit(main())
