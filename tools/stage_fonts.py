"""Stage the pinned engine's original font files, checking their known digests."""
import hashlib
from pathlib import Path
import shutil
import sys

FONTS = {
    "SourceHanSansSC-VF.ttf": "68f866374d8ff04d2103c5b2907f1cab2dbec91ac0fb6ad0b801c6db0c1faa80",
    "NotoEmoji.ttf": "de6c18832938afc99caf132b39d6a30a19bac7f2e812e28db2535b4608d27551",
}


def stage(dest):
    source = Path("engine/crates/peach-client/fonts")
    dest.mkdir(parents=True, exist_ok=True)
    for name, digest in FONTS.items():
        assert hashlib.sha256((source / name).read_bytes()).hexdigest() == digest, name
        shutil.copyfile(source / name, dest / name)
    for name in ("OFL-SourceHanSans.txt", "OFL-NotoEmoji.txt", "README.md"):
        shutil.copyfile(source / name, dest / name)


if __name__ == "__main__":
    stage(Path(sys.argv[1]))
