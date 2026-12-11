#!/usr/bin/env python3
"""Move requirements stored by AIE Validate (the old name) into Go/No-Go's place in a design.

A SolidCraft design (.sc) is a zip; a plugin's data lives in plugins/<plugin id>/. This copies
plugins/aie-validate/data.json to plugins/go-no-go/data.json, writes Go/No-Go's meta.json, and
keeps every other member byte for byte. The old copy is kept unless --drop-old is given.
A backup of the original is written next to it as <name>.sc.before-go-no-go unless --no-backup.

    python3 migrate-from-aie-validate.py design.sc [more.sc ...] [--drop-old] [--no-backup]

Close the design in SolidCraft first: saving an open copy would write its old state back.
"""
import json
import os
import shutil
import sys
import tempfile
import zipfile

OLD, NEW = "plugins/aie-validate/", "plugins/go-no-go/"
META = {"plugin": "go-no-go", "name": "Go/No-Go", "plugin_version": "0.4.0", "format": 1}


def migrate(path, drop_old, backup):
    with zipfile.ZipFile(path) as z:
        names = z.namelist()
        if OLD + "data.json" not in names:
            return "no AIE Validate requirements, left as is"
        if NEW + "data.json" in names:
            return "already has Go/No-Go requirements, left as is"
        data = z.read(OLD + "data.json")
        json.loads(data)  # refuse to copy anything that isn't JSON
        fd, tmp = tempfile.mkstemp(suffix=".sc", dir=os.path.dirname(os.path.abspath(path)))
        os.close(fd)
        try:
            with zipfile.ZipFile(tmp, "w") as out:
                for info in z.infolist():
                    if drop_old and info.filename.startswith(OLD):
                        continue
                    out.writestr(info, z.read(info.filename))
                for name, body in ((NEW + "data.json", data), (NEW + "meta.json", json.dumps(META).encode())):
                    zi = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
                    zi.compress_type = zipfile.ZIP_DEFLATED
                    out.writestr(zi, body)
        except BaseException:
            os.remove(tmp)
            raise
    if backup:
        shutil.copy2(path, path + ".before-go-no-go")
    shutil.copymode(path, tmp)
    os.replace(tmp, path)
    targets = json.loads(data).get("targets", {})
    return f"moved requirements for {len(targets)} targets" + ("" if drop_old else " (old copy kept)")


def main(argv):
    files = [a for a in argv if not a.startswith("--")]
    if not files:
        print(__doc__)
        return 2
    for f in files:
        print(f"{f}: {migrate(f, '--drop-old' in argv, '--no-backup' not in argv)}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
