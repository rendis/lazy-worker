"""Prints the files a run left in each place (names only): python3 show.py <run dir>."""
import json, sys

d = json.load(open(f"{sys.argv[1]}/check.json"))
for place, files in d["files"].items():
    print(f"{place}: {len(files)} files")
    for f in files[:60]:
        print("   ", f)
print("changed in per-user folders:", d["changedInUserFolders"])
for f in d["changedWebKitFiles"][:30]:
    print("   ", f)
for f, h in d.get("sweepHits", {}).items():
    print("sweep hit:", f, h)
if "sweepFiles" in d:
    print("sweep files:", d["sweepFiles"])
