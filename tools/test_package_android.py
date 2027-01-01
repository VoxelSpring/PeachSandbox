"""Packaging guards without invoking compilers, Android tools or signing keys."""
import json
from pathlib import Path
import struct
import tempfile
import unittest
import zipfile

from package_android import TARGETS, cargo_messages, validate_badging, validate_elf, verify_apk_libraries


ELF = """Machine: AArch64
  LOAD 0x000000 0x000000 0x000000 0x001000 0x001000 R E 0x4000
  LOAD 0x004000 0x004000 0x004000 0x001000 0x001000 RW 0x4000
  1: 00000000 20 FUNC GLOBAL DEFAULT 12 android_main
  2: 00000010 20 FUNC GLOBAL DEFAULT 12 ANativeActivity_onCreate
  0x00000001 (NEEDED) Shared library: [libandroid.so]
  0x00000001 (NEEDED) Shared library: [libc.so]
"""


class AndroidPackagingTests(unittest.TestCase):
    def test_badging_accepts_aapt2_min_sdk_field_and_rejects_wrong_identity_sdk_or_abi(self):
        text = ("package: name='org.voxelspring.peachsandbox' versionCode='400' versionName='0.4.0'\n"
                "minSdkVersion:'26'\ntargetSdkVersion:'36'\n"
                "launchable-activity: name='android.app.NativeActivity' label='' icon=''\n"
                "native-code: 'arm64-v8a' 'x86_64'\n")
        validate_badging(text, "0.4.0")
        for source, replacement in [("peachsandbox", "unrelated"), ("NativeActivity", "Activity"),
                                    ("minSdkVersion:'26'", "minSdkVersion:'25'"),
                                    ("targetSdkVersion:'36'", "targetSdkVersion:'35'"),
                                    ("versionCode='400'", "versionCode='399'"),
                                    ("'x86_64'", "'x86'")]:
            with self.subTest(source=source), self.assertRaises(ValueError):
                validate_badging(text.replace(source, replacement), "0.4.0")

    def test_elf_rejects_wrong_abi_missing_entry_and_small_pages(self):
        self.assertEqual(validate_elf(ELF, "AArch64")["load_alignments"], [16384, 16384])
        failures = [
            ELF.replace("AArch64", "ARM"),
            ELF.replace("ANativeActivity_onCreate", "unrelated_function"),
            ELF.replace("0x4000", "0x1000"),
            ELF.replace("[libc.so]", "[libmissing.so]"),
            ELF.replace("LOAD", "NOTE"),
        ]
        for text in failures:
            with self.subTest(text=text), self.assertRaises(ValueError):
                validate_elf(text, "AArch64")

    def test_apk_requires_stored_aligned_native_entries_and_excludes_private_keys(self):
        with tempfile.TemporaryDirectory() as temporary:
            apk = Path(temporary) / "aligned.apk"
            with zipfile.ZipFile(apk, "w") as archive:
                for abi in TARGETS:
                    info = zipfile.ZipInfo(f"lib/{abi}/libpeach_sandbox.so")
                    padding = -(archive.fp.tell() + 30 + len(info.filename.encode())) % 16384
                    if 0 < padding < 4:
                        padding += 16384
                    if padding:
                        info.extra = struct.pack("<HH", 0xFFFF, padding - 4) + bytes(padding - 4)
                    archive.writestr(info, abi.encode(), compress_type=zipfile.ZIP_STORED)
            entries = verify_apk_libraries(apk)
            self.assertEqual(set(entries), set(TARGETS))
            self.assertTrue(all(entry["zip_offset"] % 16384 == 0 for entry in entries.values()))
            with zipfile.ZipFile(apk, "a") as archive:
                archive.writestr("accidental.keystore", b"fixture")
            with self.assertRaisesRegex(ValueError, "Private signing material"):
                verify_apk_libraries(apk)
            compressed = Path(temporary) / "compressed.apk"
            with zipfile.ZipFile(compressed, "w") as archive:
                for abi in TARGETS:
                    archive.writestr(f"lib/{abi}/libpeach_sandbox.so", b"fixture", compress_type=zipfile.ZIP_DEFLATED)
            with self.assertRaisesRegex(ValueError, "compressed"):
                verify_apk_libraries(compressed)

    def test_notices_use_successful_builds_and_exclude_project_and_engine_records(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            manifests = [(root / "Cargo.toml", "peach-sandbox"),
                         (root / "engine/Cargo.toml", "peach-client"),
                         (root / "dependency/Cargo.toml", "serde")]
            events = []
            for manifest, name in manifests:
                manifest.parent.mkdir(parents=True, exist_ok=True)
                manifest.write_text(f'[package]\nname="{name}"\nversion="0.4.0"\n', encoding="utf-8")
                events.append({"reason": "compiler-artifact", "manifest_path": str(manifest)})
            events.append({"reason": "build-finished", "success": True})
            log = root / "build.jsonl"
            log.write_text("\n".join(map(json.dumps, events)), encoding="utf-8-sig")
            selected = cargo_messages(root, [log])
            self.assertEqual(len(selected), 1)
            self.assertEqual(Path(json.loads(selected[0])["manifest_path"]).parent.name, "dependency")
            events[-1]["success"] = False
            log.write_text("\n".join(map(json.dumps, events)), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "successful build"):
                cargo_messages(root, [log])


if __name__ == "__main__":
    unittest.main()
