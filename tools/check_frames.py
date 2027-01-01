"""Check the real rendered game and emit inspectable PNG evidence using only stdlib."""
import json
import os
from pathlib import Path
from struct import pack
from zlib import compress, crc32

ROOT = Path("artifacts")


def rgba(name):
    return (ROOT / (name + ".rgba")).read_bytes()


def report(name):
    return json.loads((ROOT / (name + ".json")).read_text(encoding="utf-8-sig"))


def chunk(tag, data):
    return pack(">I", len(data)) + tag + data + pack(">I", crc32(tag + data))


def png(name):
    pixels = rgba(name)
    width, height = 1280, 720
    assert len(pixels) == width * height * 4
    rows = b"".join(bytes(1) + pixels[i:i + width * 4] for i in range(0, len(pixels), width * 4))
    image = bytes.fromhex("89504e470d0a1a0a")
    image += chunk(b"IHDR", pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
    image += chunk(b"IDAT", compress(rows)) + chunk(b"IEND", b"")
    (ROOT / (name + ".png")).write_bytes(image)


def main():
    result = {"commit": os.environ["GITHUB_SHA"], "status": "running"}
    try:
        for path in ROOT.glob("*.rgba"):
            png(path.stem)
        for name in ("spawn", "mined", "replaced", "inventory", "restored", "reloaded"):
            frame = report(name)
            assert frame["commit"] == result["commit"]
            ui = frame["layout"]
            assert not ui["overlaps"] and not ui["missing_glyphs"], (name, ui)
            assert all(c["bounds"][2] >= 48 and c["bounds"][3] >= 48
                       for c in ui["controls"] if c["interactive"])
            assert frame["static_uploads"] == 1
        assert rgba("spawn-depth") != rgba("mined-depth"), "mining did not change geometry"
        assert rgba("spawn-depth") == rgba("replaced-depth"), "replacing did not restore geometry"
        assert rgba("restored-depth") == rgba("reloaded-depth"), "save reload changed geometry"
        # Ignore the game-owned status line; world pixels use an identical camera and shader time.
        a, b = rgba("restored"), rgba("reloaded")
        for y in range(240, 580):
            start, end = y * 1280 * 4, (y + 1) * 1280 * 4
            assert a[start:end] == b[start:end], ("reload changed world rendering", y)
        assert rgba("inventory") != rgba("restored"), "bag panel did not appear"
        assert report("spawn")["inventory"]["counts"][2] + 1 == report("mined")["inventory"]["counts"][2]
        assert report("spawn")["inventory"]["counts"] == report("replaced")["inventory"]["counts"]
        result.update(status="passed", frames=6, mining_changes_depth=True, building_restores_depth=True,
                      inventory_conserved=True, reload_matches_world_pixels=True)
    except Exception as error:
        result.update(status="failed", error=str(error))
        raise
    finally:
        (ROOT / "verification.json").write_text(json.dumps(result, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
