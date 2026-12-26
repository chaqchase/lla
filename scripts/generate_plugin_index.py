"""Bundle a compact, offline plugin catalog for the published CLI crate (Python 3.11+)."""

import json
from pathlib import Path
import tomllib

root = Path(__file__).resolve().parents[1]
rows = []
for path in sorted((root / "plugins").glob("*/plugin.toml")):
    data = tomllib.loads(path.read_text(encoding="utf-8"))
    # Bundled plugins are versioned in lockstep with the CLI at release time.
    data["plugin"]["version"] = "bundled"
    data["actions"] = [
        {key: action[key] for key in ("id", "description", "examples") if key in action}
        for action in data.get("actions", [])
    ]
    rows.append(json.dumps(data, ensure_ascii=False, separators=(",", ":")))

output = root / "lla/src/plugin/catalog.json"
output.write_text("[\n" + ",\n".join(rows) + "\n]\n", encoding="utf-8")
print(f"Generated {output.relative_to(root)} with {len(rows)} plugins")
