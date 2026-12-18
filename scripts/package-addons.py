"""Build clean release ZIPs only from explicitly supported source files."""
from pathlib import Path
import json
import subprocess
import sys
from zipfile import ZipFile, ZIP_DEFLATED

out = Path("dist")
out.mkdir(exist_ok=True)
for name in ("applemusic", "qqmusic", "opensubsonic", "netease-metadata", "airplay"):
    root = Path("plugins") / name
    manifest = json.loads((root / "manifest.json").read_text())
    assert manifest["id"] == name
    if name != "airplay":
        subprocess.run([sys.executable, "scripts/plugin_dev.py", "check", str(root)], check=True)
    with ZipFile(out / f"rmusic-{name}.zip", "w", ZIP_DEFLATED) as z:
        for file in sorted(root.iterdir()):
            if file.name in ("manifest.json", "LICENSE", "requirements.txt") or (
                file.suffix == ".py" and not file.name.startswith(("test_", "benchmark_", "package."))):
                z.write(file, file.name)
        z.write(Path("docs/plugins") / f"{name}.md", "README.md")
        if "LICENSE" not in z.namelist():
            license_file = {
                "GPL-3.0-or-later": "plugins/qqmusic/LICENSE",
                "MIT": "licenses/initial-repository-MIT.txt",
            }.get(manifest.get("license"), "LICENSE")
            z.write(license_file, "LICENSE")
        assert manifest["entrypoint"] in z.namelist()
subprocess.run([sys.executable, "integrations/home_assistant/package.py", "--output", str(out)], check=True)
with ZipFile(out / "rmusic-plugin-sdk.zip", "w", ZIP_DEFLATED) as z:
    for kind in ["source", "extension"]:
        path = out / f"sample-{kind}"
        subprocess.run([sys.executable, "scripts/plugin_dev.py", "init", path.name, "--kind", kind, "--output", str(path)], check=True)
        for file in path.iterdir():
            z.write(file, f"{path.name}/{file.name}")
