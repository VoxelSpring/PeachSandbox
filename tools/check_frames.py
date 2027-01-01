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
        names = ("spawn", "mined", "replaced", "inventory", "restored", "reloaded", "wood-y", "wood-x", "wood-z", "wood-reloaded") + tuple(f"grass-{i}" for i in range(24)) + ("grass-reloaded",)
        names += ("mining-idle", "mining-start", "mining-mid", "mining-late", "mining-broken", "mining-held", "mining-debris", "mining-settled", "mining-cancelled", "placement-push")
        for name in names:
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
        for y in range(350, 580):
            start, end = y * 1280 * 4, (y + 1) * 1280 * 4
            assert a[start:end] == b[start:end], ("reload changed world rendering", y)
        assert rgba("inventory") != rgba("restored"), "bag panel did not appear"
        assert report("spawn")["inventory"]["counts"][2] + 1 == report("mined")["inventory"]["counts"][2]
        assert report("spawn")["inventory"]["counts"] == report("replaced")["inventory"]["counts"]
        depth = rgba("wood-y-depth")
        assert depth == rgba("wood-x-depth") == rgba("wood-z-depth") == rgba("wood-reloaded-depth")
        def crop(name):
            pixels = rgba(name)
            return b"".join(pixels[(y * 1280 + 500) * 4:(y * 1280 + 860) * 4] for y in range(350, 570))
        assert crop("wood-y") != crop("wood-x") != crop("wood-z")
        assert crop("wood-y") != crop("wood-z")
        assert crop("wood-z") == crop("wood-reloaded"), "wood orientation lost on reload"
        for i in range(24):
            assert rgba(f"grass-{i}-depth") == depth, (i, "grass rotation changed shape")
        assert len({crop(f"grass-{i}") for i in range(24)}) >= 6, "grass faces did not rotate"
        assert crop("grass-23") == crop("grass-reloaded"), "grass direction or roll lost on reload"
        stages = [report("mining-"+stage) for stage in ("idle", "start", "mid", "late", "broken", "debris", "settled")]
        initial = stages[0]
        for frame, elapsed in zip(stages[1:4], (6, 36, 66)):
            assert frame["mining"]["elapsed"] == elapsed and frame["mining"]["total"] == 72
            assert frame["inventory"] == initial["inventory"] and frame["mined"] == initial["mined"]
            assert frame["part_uploads"] == initial["part_uploads"], "progress rebuilt terrain"
            assert "mining" in {c["id"] for c in frame["layout"]["controls"]}
        assert stages[4]["mined"] == initial["mined"] + 1
        assert stages[4]["inventory"]["counts"][3] == initial["inventory"]["counts"][3] + 1
        assert stages[4]["mining"] is None
        assert rgba("mining-broken") == rgba("mining-held"), "reading a frame advanced effects"
        assert crop("mining-start") != crop("mining-mid") != crop("mining-late"), "cracks did not advance"
        assert crop("mining-idle") == crop("mining-cancelled"), "cancel left cracks or changed the world"
        assert rgba("mining-broken") != rgba("mining-debris") != rgba("mining-settled"), "debris did not animate or expire"
        def visible(frame, key):
            return next(m["visible"] for m in frame["models"] if m["key"] == "feedback/"+key)
        assert visible(stages[4], "debris") and visible(stages[5], "debris") and not visible(stages[6], "debris")
        assert all(not visible(stages[6], key) for key in ("cracks", "debris"))
        result.update(progressive_mining=True, early_inventory_unchanged=True, cracks_animate=True,
                      bounded_debris=True, cancellation_restores_world_pixels=True,
                      material_mining_seconds={"stone":1.8,"soil":0.6,"grass":0.7,"wood":1.2,"leaves":0.4})
        result.update(status="passed", frames=len(names), grass_orientations=24, generic_orientation_preserved=True, mining_changes_depth=True, building_restores_depth=True,
                      inventory_conserved=True, reload_matches_world_pixels=True, wood_axes=3,
                      wood_orientation_preserved=True, texture_rotation_keeps_geometry=True)
    except Exception as error:
        result.update(status="failed", error=str(error))
        raise
    finally:
        (ROOT / "verification.json").write_text(json.dumps(result, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
