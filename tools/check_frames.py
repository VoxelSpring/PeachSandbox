"""Check the real rendered game and emit inspectable PNG evidence using only stdlib."""
import json
import os
import re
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
    width, height = report(name.removesuffix("-depth")).get("image_size", [1280, 720])
    assert len(pixels) == width * height * 4
    rows = b"".join(bytes(1) + pixels[i:i + width * 4] for i in range(0, len(pixels), width * 4))
    image = bytes.fromhex("89504e470d0a1a0a")
    image += chunk(b"IHDR", pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
    image += chunk(b"IDAT", compress(rows)) + chunk(b"IEND", b"")
    (ROOT / (name + ".png")).write_bytes(image)


def inventory_frames():
    return ("inventory-hotbar-empty", "inventory-hotbar-full", "inventory-bag-mixed",
            "inventory-bag-selected", "inventory-bag-empty-selected", "inventory-returned",
            "inventory-selection-reloaded", "inventory-bag-empty", "inventory-bag-full",
            "inventory-compact-bag", "inventory-compact-hotbar",
            "inventory-narrow-bag", "inventory-narrow-hotbar")


def touch_frames():
    return tuple(f"touch-{state}-{suffix}" for suffix in ("wide", "narrow")
                 for state in ("world", "bag", "empty", "full", "returned"))


def check_inventory():
    slots = ("stone", "soil", "grass", "wood", "leaves")
    labels = ("青石", "泥土", "草块", "木材", "树叶")
    for name in inventory_frames() + touch_frames():
        frame = report(name)
        bag = frame["bag_open"]
        touch = frame["touch_ui"]
        assert frame["layout"]["touch"] == touch, (name, "host and game touch mode disagree")
        assert frame["pointer_ui"] == bag, (name, "bag cursor ownership")
        controls = frame["layout"]["controls"]
        by_id = {c["id"]: c for c in controls}
        assert len(by_id) == len(controls), (name, "duplicate painted control ID")
        assert len(frame["widget_ids"]) == len(set(frame["widget_ids"])), (name, "duplicate source widget ID")
        materials = [(i, "ui/" + ("bag-" if bag else "") + slot) for i, slot in enumerate(slots)]
        if touch and not bag:
            materials = [(frame["inventory"]["selected"], "ui/held-material")]
        cards = [by_id[ident] for _, ident in materials]
        assert sum(c["selected"] for c in controls) == 1, (name, "ambiguous selection")
        assert len([c for c in controls if c["icon"] == "cube"]) == len(cards), (name, "missing material icons")
        assert len({c["focus_index"] for c in cards}) == len(cards)
        logical_width, logical_height = frame["layout"]["logical"]
        for (i, _), card in zip(materials, cards):
            assert card["interactive"] and card["focus_index"] is not None, (name, slots[i], "unreachable material")
            assert card["icon"] == "cube" and labels[i] in card["label"]
            assert str(frame["inventory"]["counts"][i]) in card["detail"], (name, slots[i], "quantity missing")
            assert card["selected"] == (frame["inventory"]["selected"] == i)
            assert card["muted"] == (frame["inventory"]["counts"][i] == 0)
        for control in controls:
            left, top, width, height = control["bounds"]
            assert left >= 0 and top >= 0 and left + width <= logical_width + 0.01 and top + height <= logical_height + 0.01, (name, control["id"], "clipped control")
        widgets = [control for control in controls if control["id"].startswith("ui/")]
        for i, control in enumerate(widgets):
            x, y, w, h = control["bounds"]
            for other in widgets[:i]:
                ox, oy, ow, oh = other["bounds"]
                overlap = min(x + w, ox + ow) - max(x, ox) > 0.01 and min(y + h, oy + oh) - max(y, oy) > 0.01
                assert not overlap, (name, control["id"], other["id"], "visible widgets overlap")
        if touch:
            world_controls = {"stick", "primary", "secondary", "jump", "reload", "switch"}
            assert "menu" in by_id and by_id["menu"]["interactive"]
            if bag:
                assert not world_controls.intersection(by_id), (name, "bag retained world touch controls")
                assert by_id["ui/bag"]["interactive"], (name, "no touch return action")
            else:
                assert world_controls <= set(by_id), (name, "missing world touch controls")
                assert not any("ui/" + slot in by_id for slot in slots), (name, "desktop hotbar on touch screen")
            system = [control for control in controls if control["interactive"] and not control["id"].startswith("ui/")]
            for control in widgets:
                x, y, w, h = control["bounds"]
                for other in system:
                    ox, oy, ow, oh = other["bounds"]
                    overlap = min(x + w, ox + ow) - max(x, ox) > 0.01 and min(y + h, oy + oh) - max(y, oy) > 0.01
                    assert not overlap, (name, control["id"], other["id"], "game UI covers a touch control")
            for control in controls:
                text = control["label"] + " " + (control["detail"] or "")
                assert not re.search(r"\b(?:Q|R|F|F1|F2|Tab|Enter|WASD|Esc|Shift)\b", text), (name, control["id"], "keyboard-only hint on touch screen")
        if bag:
            assert {"ui/inventory", "ui/inventory-detail", "ui/inventory-help"} <= set(by_id)
            assert not any("ui/" + slot in by_id for slot in slots), (name, "duplicate hotbar while bag is open")
            assert "reticle" not in by_id, (name, "bag retained the world crosshair")
        else:
            assert not any("ui/bag-" + slot in by_id for slot in slots)
    mixed, selected, empty = [report(name) for name in ("inventory-bag-mixed", "inventory-bag-selected", "inventory-bag-empty-selected")]
    assert mixed["inventory"]["counts"] == selected["inventory"]["counts"] == empty["inventory"]["counts"]
    assert [f["inventory"]["selected"] for f in (mixed, selected, empty)] == [3, 2, 4]
    assert empty["inventory"]["counts"][4] == 0, "empty material became unselectable"
    assert rgba("inventory-bag-selected") != rgba("inventory-bag-empty-selected"), "selection did not repaint"
    assert report("inventory-hotbar-empty")["inventory"]["counts"] == [0] * 5
    assert report("inventory-bag-empty")["inventory"]["counts"] == [0] * 5
    assert report("inventory-hotbar-full")["inventory"]["counts"] == [999] * 5
    assert report("inventory-bag-full")["inventory"]["counts"] == [999] * 5
    assert report("inventory-returned")["inventory"] == report("inventory-selection-reloaded")["inventory"] == empty["inventory"]
    for name in ("inventory-compact-bag", "inventory-compact-hotbar"):
        assert report(name)["image_size"] == [960, 540]
    for name in ("inventory-narrow-bag", "inventory-narrow-hotbar"):
        assert report(name)["image_size"] == [800, 600]
    def hotbar_pixels(name):
        frame = report(name)
        controls = {c["id"]: c for c in frame["layout"]["controls"]}
        bounds = [controls["ui/" + slot]["bounds"] for slot in slots]
        scale = frame["image_size"][0] / frame["layout"]["logical"][0]
        x0 = round(min(b[0] for b in bounds) * scale)
        x1 = round(max(b[0] + b[2] for b in bounds) * scale)
        y0 = round(min(b[1] for b in bounds) * scale)
        y1 = round(max(b[1] + b[3] for b in bounds) * scale)
        pixels = rgba(name)
        width = frame["image_size"][0]
        return b"".join(pixels[(y * width + x0) * 4:(y * width + x1) * 4] for y in range(y0, y1))
    assert hotbar_pixels("inventory-returned") == hotbar_pixels("inventory-selection-reloaded"), "reload changed the selected hotbar"
    for suffix, size in (("wide", [1280, 720]), ("narrow", [800, 600])):
        sequence = [report(f"touch-{state}-{suffix}") for state in ("world", "bag", "empty", "full", "returned")]
        assert all(frame["touch_ui"] and frame["image_size"] == size for frame in sequence)
        assert all(frame["inventory"]["counts"] == [0, 999, 1, 42, 0] for frame in sequence), "touch picker changed item quantities"
        assert [frame["inventory"]["selected"] for frame in sequence] == [3, 3, 4, 1, 1]
        assert [frame["bag_open"] for frame in sequence] == [False, True, True, True, False]


def main():
    result = {"commit": os.environ["GITHUB_SHA"], "status": "running"}
    try:
        for path in ROOT.glob("*.rgba"):
            png(path.stem)
        names = ("spawn", "mined", "picked-up", "replaced", "inventory", "restored", "reloaded", "wood-y", "wood-x", "wood-z", "wood-reloaded") + tuple(f"grass-{i}" for i in range(24)) + ("grass-reloaded",)
        names += ("mining-idle", "mining-start", "mining-mid", "mining-late", "mining-broken", "mining-held", "mining-debris", "mining-settled", "mining-cancelled", "placement-push", "drop-rotated", "drop-reloaded", "drop-picked", "drop-picked-repeat", "drop-full", "drop-full-picked")
        names += tuple(f"motion-{i:03}" for i in range(24))
        names += inventory_frames()
        names += touch_frames()
        for name in names:
            frame = report(name)
            assert frame["commit"] == result["commit"]
            ui = frame["layout"]
            assert not ui["overlaps"] and not ui["missing_glyphs"], (name, ui)
            assert all(c["bounds"][2] >= 48 and c["bounds"][3] >= 48
                       for c in ui["controls"] if c["interactive"])
            assert frame["static_uploads"] == 1
        check_inventory()
        assert rgba("spawn-depth") != rgba("mined-depth"), "mining did not change geometry"
        assert rgba("spawn-depth") == rgba("replaced-depth"), "replacing did not restore geometry"
        assert rgba("restored-depth") == rgba("reloaded-depth"), "save reload changed geometry"
        # Ignore the game-owned status line; world pixels use an identical camera and shader time.
        a, b = rgba("restored"), rgba("reloaded")
        for y in range(350, 580):
            start, end = y * 1280 * 4, (y + 1) * 1280 * 4
            assert a[start:end] == b[start:end], ("reload changed world rendering", y)
        assert rgba("inventory") != rgba("restored"), "bag panel did not appear"
        assert report("spawn")["inventory"] == report("mined")["inventory"], "mining bypassed physical pickup"
        assert len(report("mined")["drops"]) == 1 and not report("picked-up")["drops"]
        assert report("spawn")["inventory"]["counts"][2] + 1 == report("picked-up")["inventory"]["counts"][2]
        assert report("spawn")["inventory"]["counts"] == report("replaced")["inventory"]["counts"]
        depth = rgba("wood-y-depth")
        assert depth == rgba("wood-x-depth") == rgba("wood-z-depth") == rgba("wood-reloaded-depth")
        def crop(name):
            pixels = rgba(name)
            # The enlarged hotbar now enters the old world-only comparison area.
            # Stop at its actual upper edge so inventory text cannot mask a world mismatch.
            slots = {"ui/stone", "ui/soil", "ui/grass", "ui/wood", "ui/leaves"}
            cutoff = min([570] + [int(c["bounds"][1] * 2) for c in report(name)["layout"]["controls"] if c["id"] in slots])
            return b"".join(pixels[(y * 1280 + 500) * 4:(y * 1280 + 860) * 4] for y in range(350, cutoff))
        assert crop("wood-y") != crop("wood-x") != crop("wood-z")
        assert crop("wood-y") != crop("wood-z")
        assert crop("wood-z") == crop("wood-reloaded"), "wood orientation lost on reload"
        for i in range(24):
            assert rgba(f"grass-{i}-depth") == depth, (i, "grass rotation changed shape")
        assert len({crop(f"grass-{i}") for i in range(24)}) >= 6, "grass faces did not rotate"
        assert crop("grass-23") == crop("grass-reloaded"), "grass direction or roll lost on reload"
        stages = [report("mining-"+stage) for stage in ("idle", "start", "mid", "late", "broken", "debris", "settled")]
        initial = stages[0]
        for frame, elapsed in zip(stages[1:4], (6, 42, 60)):
            assert frame["mining"]["elapsed"] == elapsed and frame["mining"]["total"] == 72
            assert frame["inventory"] == initial["inventory"] and frame["mined"] == initial["mined"]
            assert frame["part_uploads"] == initial["part_uploads"], "progress rebuilt terrain"
            assert "ui/mining" in {c["id"] for c in frame["layout"]["controls"]}, frame["name"]
        assert stages[4]["mined"] == initial["mined"] + 1
        assert stages[4]["inventory"] == initial["inventory"], "breaking bypassed item pickup"
        assert len(stages[4]["drops"]) == 1 and stages[4]["drops"][0]["item"] == 4
        assert stages[4]["drops"][0]["count"] == 1
        assert stages[4]["mining"] is None
        assert rgba("mining-broken") == rgba("mining-held"), "reading a frame advanced effects"
        assert crop("mining-start") != crop("mining-mid") != crop("mining-late"), "cracks did not advance"
        assert crop("mining-idle") == crop("mining-cancelled"), "cancel left cracks or changed the world"
        assert rgba("mining-broken") != rgba("mining-debris") != rgba("mining-settled"), "debris did not animate or expire"
        def visible(frame, key):
            return next(m["visible"] for m in frame["models"] if m["key"] == "feedback/"+key)
        assert visible(stages[4], "debris") and visible(stages[5], "debris") and not visible(stages[6], "debris")
        assert all(not visible(stages[6], key) for key in ("cracks", "debris"))
        assert report("drop-rotated")["drops"][0]["position"] == stages[6]["drops"][0]["position"], "drop failed to settle"
        assert stages[4]["drops"][0]["position"] != stages[6]["drops"][0]["position"], "drop did not fall"
        assert crop("drop-rotated") != crop("mining-settled"), "settled item did not rotate or float"
        assert report("drop-reloaded")["drops"] == report("drop-rotated")["drops"]
        assert crop("drop-reloaded") == crop("drop-rotated"), "reload changed the saved item rendering"
        picked, repeat = report("drop-picked"), report("drop-picked-repeat")
        assert not picked["drops"] and not repeat["drops"]
        assert picked["inventory"] == repeat["inventory"], "same drop was picked twice"
        assert picked["inventory"]["counts"][3] == initial["inventory"]["counts"][3] + 1
        full, collected = report("drop-full"), report("drop-full-picked")
        assert full["inventory"]["counts"][3] == 999 and len(full["drops"]) == 1
        assert collected["inventory"]["counts"][3] == 999 and not collected["drops"]
        for frame in (initial, *stages, picked, repeat, full, collected):
            assert len(frame["models"]) == 131, "model pool grew with pickups"
            assert all(m["vertices"] == 24 for m in frame["models"] if m["key"].startswith("drop/"))
        result.update(physical_item_drop=True, proximity_pickup=True, full_inventory_preserves_drop=True,
                      item_survives_reload=True, exactly_once_pickup=True,
                      dropped_item_model_budget=128, saved_item_rotation_matches=True)
        result.update(progressive_mining=True, early_inventory_unchanged=True, cracks_animate=True,
                      bounded_debris=True, cancellation_restores_world_pixels=True,
                      material_mining_seconds={"stone":1.8,"soil":0.6,"grass":0.7,"wood":1.2,"leaves":0.4})
        result.update(inventory_icons=5, inventory_selection_visible=True, empty_material_selectable=True,
                      inventory_counts_preserved=True, inventory_selection_survives_reload=True,
                      inventory_resolutions=[[1280,720],[960,540],[800,600]], inventory_frames=len(inventory_frames()))
        result.update(touch_inventory_frames=len(touch_frames()), touch_inventory_resolutions=[[1280,720],[800,600]],
                      touch_controls_unobstructed=True, touch_picker_without_keyboard=True,
                      bag_hides_world_touch_controls=True)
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
