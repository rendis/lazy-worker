"""Writes <run>/config.json for one run.
python3 config.py <run> <mode> <restorable true|false> <close true|false>"""
import json, sys

run, mode, rest, close = sys.argv[1:5]
m = json.load(open(f"{run}/markers.json"))
json.dump({"mode": mode, "restorable": rest == "true", "close": close == "true",
           "title": f"Meeting {m['title']}",
           "page": f"{run}/page.html", "png": f"{run}/pic.png", "report": f"{run}/report.json"},
          open(f"{run}/config.json", "w"))
