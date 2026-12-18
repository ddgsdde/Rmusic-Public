"""Read-only extension template. Run `plugin_dev.py check` before packaging."""
from pathlib import Path
from rmusic_plugin import Plugin

plugin = Plugin(Path(__file__).with_name("manifest.json"))


@plugin.extension("summarize")
def summarize(inputs, context):
    return {"tracks": context["track_count"], "sources": len(context["source_counts"])}


if __name__ == "__main__":
    plugin.serve()
