# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

"""Looks at what crates.io will get. README and CHANGELOG must name the version of Cargo.toml, the README must have no relative link or picture, and
the package must hold the files it needs and no others. Then the package is unpacked, and its tests of the documentation, the README among them, run from it alone."""
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tarfile

HERE = pathlib.Path(__file__).resolve().parent.parent
CARGO = os.environ.get("CARGO", "cargo")
TARGET = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", HERE / "target")).resolve()
NEEDED = ["Cargo.toml", "README.md", "CHANGELOG.md", "LICENSE", "LICENSES/Apache-2.0.txt", "NOTICE.md", "include/dspr.h", "include/module.modulemap", "docs/how-it-works.md",
          "docs/c-api.md", "src/lib.rs", "src/ears_table.rs", "examples/engine.rs", "examples/c_player.c", "tests/every_machine.rs"]
ALLOWED = re.compile(r"(src/(block/)?\w+\.rs|tests/(\w+/)?\w+\.rs|benches/times\.rs|examples/(wav/)?\w+\.(rs|c|swift)|docs/[\w-]+\.md|include/(dspr\.h|module\.modulemap)"
                     r"|LICENSES/Apache-2\.0\.txt|tools/ears\.py|[A-Z_]+\.md|LICENSE|Cargo\.(toml|toml\.orig|lock)|rustfmt\.toml|\.cargo_vcs_info\.json)")
MOST_BYTES = 400_000

package = json.loads(subprocess.run([CARGO, "metadata", "--format-version", "1", "--no-deps"], cwd=HERE, check=True, capture_output=True, text=True).stdout)["packages"][0]
version = package["version"]
readme = (HERE / "README.md").read_text(encoding="utf-8")
wrong = []
if f"`dspr` {version}" not in readme or f'dspr = "{version.rsplit(".", 1)[0]}"' not in readme:
    wrong.append(f"README.md does not name the version {version}")
if f"## {version}\n" not in (HERE / "CHANGELOG.md").read_text(encoding="utf-8"):
    wrong.append(f"CHANGELOG.md has no part for {version}")
# Outside of code: crates.io shows the README far from the files beside it.
prose = re.sub(r"```.*?```|`[^`\n]*`", "", readme, flags=re.S)
links = re.findall(r"\]\(([^)\s]+)", prose) + re.findall(r"(?:src|href)=\"([^\"]+)\"", prose)
wrong += [f"README.md: the link {link} is relative" for link in links if not link.startswith(("https://", "#"))]
heads = {re.sub(r"[^a-z0-9 -]", "", head.lower()).replace(" ", "-") for head in re.findall(r"^#+ (.+)$", readme, re.M)}
wrong += [f"README.md: there is no part {link}" for link in links if link.startswith("#") and link[1:] not in heads]
if wrong:
    sys.exit("\n".join(wrong))

# This also builds the library from the package.
subprocess.run([CARGO, "package", "--allow-dirty", "--quiet"], cwd=HERE, check=True)
crate = TARGET / "package" / f"dspr-{version}.crate"
alone = TARGET / "check" / "alone"
shutil.rmtree(alone, ignore_errors=True)
with tarfile.open(crate) as tar:
    names = [name.split("/", 1)[1] for name in tar.getnames()]
    tar.extractall(alone, filter="data")
wrong += [f"the package lacks {name}" for name in NEEDED if name not in names]
wrong += [f"the package has {name}, which nobody asked for" for name in names if not ALLOWED.fullmatch(name)]
if crate.stat().st_size > MOST_BYTES:
    wrong.append(f"the package has {crate.stat().st_size} bytes")
if wrong:
    sys.exit("\n".join(wrong))
subprocess.run([CARGO, "test", "--quiet", "--doc", "--features", "c-api,block"], cwd=alone / f"dspr-{version}", env=dict(os.environ, CARGO_TARGET_DIR=str(TARGET / "check" / "alone-target")), check=True)
print(f"dspr {version}: {len(names)} files, {crate.stat().st_size} bytes, {len(links)} links")
