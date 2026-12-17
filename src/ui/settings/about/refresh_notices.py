"""Refresh bundled direct dependency notices from the locked Cargo registry sources."""

import json
import os
from pathlib import Path
import tomllib


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
CARGO = Path(os.getenv("CARGO_HOME", Path.home() / ".cargo"))
PACKAGES = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
BUNDLES = {"g3code": "Desktop", "g3-server": "Server"}


def notice(folder: Path, name: str) -> str:
    if name == "mathra":
        # The crate offers Apache 2.0 but includes only its font's OFL text.
        license = (ROOT / "assets/files/Pierre-LICENSE.md").read_text().strip()
        return license + "\n\n" + (folder / "fonts/OFL-STIXTwoMath.txt").read_text().strip()
    if name == "gpui-kit":
        # The crate manifest declares Apache-2.0 but the crate omits the text.
        return (ROOT / "assets/files/Pierre-LICENSE.md").read_text().strip()
    if name == "ring":
        # The top-level LICENSE is an index of the notices shipped alongside it.
        files = (
            "LICENSE", "LICENSE-other-bits", "LICENSE-BoringSSL",
            "src/polyfill/once_cell/LICENSE-APACHE", "src/polyfill/once_cell/LICENSE-MIT",
        )
        return "\n\n".join((folder / path).read_text().strip() for path in files)
    # Use MIT when offered as a choice. Include the separate Unicode notice.
    names = ("LICENSE-MIT", "LICENSE-MIT.md", "LICENSE", "LICENSE.txt", "LICENSE.md", "license")
    text = next((folder / f).read_text() for f in names if (folder / f).is_file())
    extra = folder / "LICENSE-UNICODE"
    return text.strip() + ("\n\n" + extra.read_text().strip() if extra.exists() else "")


def crates():
    for pkg in PACKAGES:
        name, version = pkg["name"], pkg["version"]
        bundles = [
            BUNDLES[app["name"]]
            for app in PACKAGES
            if app["name"] in BUNDLES
            and {name, f"{name} {version}"}.intersection(app["dependencies"])
        ]
        if not bundles or name in BUNDLES:
            continue
        folder = next((CARGO / "registry/src").glob(f"*/{name}-{version}"))
        metadata = tomllib.loads((folder / "Cargo.toml").read_text())["package"]
        yield [name, version, metadata["license"], ", ".join(bundles),
               metadata["repository"].removesuffix(".git"), notice(folder, name)]


rows = [json.dumps(row, ensure_ascii=False) for row in crates()]
(HERE / "crates.json").write_text("[\n" + ",\n".join(rows) + "\n]\n")
