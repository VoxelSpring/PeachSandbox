"""Build an aligned, development-signed NativeActivity APK from cloud-built ELF files."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import ssl
import subprocess
import tempfile
import tomllib
import zipfile

APPLICATION_ID = "org.voxelspring.peachsandbox"
MIN_SDK = 26
TARGET_SDK = 36
BUILD_TOOLS = "36.0.0"
NDK_VERSION = "29.0.14206865"
VERSION_CODE = 400
TARGETS = {
    "arm64-v8a": ("aarch64-linux-android", "AArch64"),
    "x86_64": ("x86_64-linux-android", "Advanced Micro Devices X86-64"),
}
ENGINE_CRATES = {"peach-audio", "peach-client", "peach-core", "peach-save", "peach-voxel"}
SYSTEM_LIBRARIES = {
    "libc.so", "libm.so", "libdl.so", "liblog.so", "libandroid.so", "libvulkan.so",
    "libEGL.so", "libGLESv2.so", "libGLESv3.so", "libOpenSLES.so", "libaaudio.so",
    "libz.so", "libjnigraphics.so",
}


def run(*command, env=None):
    result = subprocess.run([str(arg) for arg in command], check=False, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=env)
    if result.stdout:
        print(result.stdout, end="" if result.stdout.endswith("\n") else "\n")
    result.check_returncode()
    return result.stdout


def validate_elf(text, machine):
    """Reject missing entry points, wrong ABI and LOAD segments below 16 KiB."""
    if not re.search(r"Machine:\s+" + re.escape(machine) + r"\s*(?:\n|$)", text):
        raise ValueError(f"Unexpected ELF machine; expected {machine}")
    for symbol in ("android_main", "ANativeActivity_onCreate"):
        if not re.search(r"FUNC\s+GLOBAL\s+DEFAULT\s+\d+\s+" + symbol + r"\s*(?:\n|$)", text):
            raise ValueError(f"Missing NativeActivity entry: {symbol}")
    segments = []
    for line in text.splitlines():
        fields = line.split()
        if fields and fields[0] == "LOAD":
            alignment = int(fields[-1], 0)
            offset, address = int(fields[1], 0), int(fields[2], 0)
            if alignment < 16384 or alignment % 16384 or (address - offset) % 16384:
                raise ValueError(f"ELF LOAD segment is not 16 KiB compatible: {line}")
            segments.append(alignment)
    if not segments:
        raise ValueError("Missing ELF LOAD segments")
    needed = sorted(set(re.findall(r"\(NEEDED\).*\[([^]]+)\]", text)))
    unknown = set(needed) - SYSTEM_LIBRARIES
    if unknown:
        raise ValueError(f"Unbundled non-system shared libraries: {sorted(unknown)}")
    return {"machine": machine, "load_alignments": segments, "needed": needed,
            "entry_points": ["android_main", "ANativeActivity_onCreate"]}


def cargo_messages(root, logs):
    """Only actual compiler records contribute third-party dependency notices."""
    messages = []
    for log in logs:
        finished = False
        for line in Path(log).read_text(encoding="utf-8-sig").splitlines():
            event = json.loads(line)
            if event.get("reason") == "build-finished":
                finished = event.get("success") is True
            if event.get("reason") != "compiler-artifact":
                continue
            dependency_manifest = Path(event["manifest_path"]).resolve()
            if dependency_manifest == (root / "Cargo.toml").resolve():
                continue
            dependency = tomllib.loads(dependency_manifest.read_text(encoding="utf-8"))["package"]
            if dependency["name"] not in ENGINE_CRATES:
                messages.append(line)
        if not finished:
            raise ValueError(f"Cargo did not report a successful build: {log}")
    return messages


def verify_apk_libraries(apk):
    """Stored native libraries must be directly mmap-able on 16 KiB devices."""
    entries = {}
    with zipfile.ZipFile(apk) as archive, Path(apk).open("rb") as stream:
        for abi in TARGETS:
            name = f"lib/{abi}/libpeach_sandbox.so"
            item = archive.getinfo(name)
            if item.compress_type != zipfile.ZIP_STORED:
                raise ValueError(f"Native library was compressed: {name}")
            stream.seek(item.header_offset)
            header = stream.read(30)
            if header[:4] != b"PK\x03\x04":
                raise ValueError("Invalid APK local header")
            filename_size = int.from_bytes(header[26:28], "little")
            extra_size = int.from_bytes(header[28:30], "little")
            data_offset = item.header_offset + 30 + filename_size + extra_size
            if data_offset % 16384:
                raise ValueError(f"APK native library is not 16 KiB aligned: {name}")
            entries[abi] = {"zip_offset": data_offset, "bytes": item.file_size,
                            "sha256": hashlib.sha256(archive.read(item)).hexdigest()}
        if any(name.endswith((".jks", ".keystore", ".p12")) for name in archive.namelist()):
            raise ValueError("Private signing material entered the APK")
    return entries


def validate_badging(text, version):
    if f"name='{APPLICATION_ID}'" not in text or "launchable-activity: name='android.app.NativeActivity'" not in text:
        raise ValueError("Unexpected packaged application identity or entry point")
    if not all(expected in text for expected in
               (f"versionCode='{VERSION_CODE}'", f"versionName='{version}'",
                f"minSdkVersion:'{MIN_SDK}'", f"targetSdkVersion:'{TARGET_SDK}'")):
        raise ValueError("Unexpected packaged version or Android SDK requirements")
    if not all(f"'{abi}'" in text for abi in TARGETS):
        raise ValueError("APK did not advertise both requested ABIs")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cargo_logs", nargs=2, type=Path)
    args = parser.parse_args()
    root = Path.cwd().resolve()
    project_manifest = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    version = project_manifest["package"]["version"]
    if version != "0.4.0":
        raise ValueError("Review Android versionCode before changing the package version")
    sdk = Path(os.environ["ANDROID_HOME"])
    ndk = Path(os.environ["ANDROID_NDK_ROOT"])
    if ndk.name != NDK_VERSION:
        raise ValueError("Unexpected Android NDK version")
    tools = sdk / "build-tools" / BUILD_TOOLS
    android_jar = sdk / "platforms" / f"android-{TARGET_SDK}" / "android.jar"
    llvm = ndk / "toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf"
    keytool = Path(os.environ["JAVA_HOME"]) / "bin/keytool"
    output = root / "artifacts/android"
    output.mkdir(parents=True)
    licenses = output / "licenses"
    licenses.mkdir()
    libraries = {}
    elf_reports = {}
    for abi, (target, machine) in TARGETS.items():
        library = root / "target" / target / "release/libpeach_sandbox.so"
        elf_text = run(llvm, "--file-header", "--dyn-syms", "--program-headers", "--dynamic", "--wide", library)
        (output / f"elf-{abi}.txt").write_text(elf_text, encoding="utf-8")
        elf_reports[abi] = validate_elf(elf_text, machine)
        libraries[abi] = library
    spec = importlib.util.spec_from_file_location("engine_notices", root / "engine/tools/package_windows.py")
    engine = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(engine)
    rust_docs = Path(run("rustc", "--print", "sysroot").strip()) / "share/doc/rust"
    notices = engine.dependency_notices(cargo_messages(root, args.cargo_logs), rust_docs)
    (licenses / "THIRD-PARTY.txt").write_text(notices, encoding="utf-8")
    shutil.copyfile(root / "LICENSE", licenses / "LICENSE.txt")
    shutil.copyfile(rust_docs / "COPYRIGHT-library.html", licenses / "RUST-LIBRARY.html")
    fonts = root / "engine/crates/peach-client/fonts"
    for name, digest in engine.FONTS.items():
        if hashlib.sha256((fonts / name).read_bytes()).hexdigest() != digest:
            raise ValueError(f"Embedded font differs from the pinned source: {name}")
    for name in ("OFL-SourceHanSans.txt", "OFL-NotoEmoji.txt", "README.md"):
        shutil.copyfile(fonts / name, licenses / ("FONTS-README.md" if name == "README.md" else name))
    ndk_notices = sorted(path for path in ndk.glob("NOTICE*") if path.is_file())
    if not ndk_notices:
        raise ValueError("The pinned NDK is missing its toolchain notices")
    for path in ndk_notices:
        shutil.copyfile(path, licenses / ("NDK-" + path.name))
    apk = output / f"PeachSandbox-{version}-android-universal.apk"
    with tempfile.TemporaryDirectory(prefix="peach-android-", dir=os.environ["RUNNER_TEMP"]) as temporary:
        work = Path(temporary)
        keystore = work / "development.p12"
        signing_env = dict(os.environ, PEACH_APK_PASSWORD=secrets.token_urlsafe(36))
        run(keytool, "-genkeypair", "-keystore", keystore, "-storetype", "PKCS12", "-alias", "peach-development",
            "-keyalg", "RSA", "-keysize", "3072", "-sigalg", "SHA256withRSA", "-validity", "3650",
            "-dname", "CN=PeachSandbox Development,O=VoxelSpring,C=US",
            "-storepass:env", "PEACH_APK_PASSWORD", "-keypass:env", "PEACH_APK_PASSWORD", "-noprompt", env=signing_env)
        certificate = run(keytool, "-exportcert", "-rfc", "-keystore", keystore, "-alias", "peach-development",
                          "-storepass:env", "PEACH_APK_PASSWORD", env=signing_env)
        cert_sha256 = hashlib.sha256(ssl.PEM_cert_to_DER_cert(certificate)).hexdigest()
        (output / "DEVELOPMENT-CERT.pem").write_text(certificate, encoding="ascii")
        build = {"game": "PeachSandbox", "version": version, "version_code": VERSION_CODE,
                 "commit": os.environ["GITHUB_SHA"], "engine_commit": project_manifest["dependencies"]["peach-client"]["rev"],
                 "application_id": APPLICATION_ID, "abis": list(TARGETS), "min_sdk": MIN_SDK, "target_sdk": TARGET_SDK,
                 "build_tools": BUILD_TOOLS, "ndk": NDK_VERSION, "library": "peach_sandbox",
                 "signature": "ephemeral-development-key", "certificate_sha256": cert_sha256,
                 "source": "https://github.com/VoxelSpring/PeachSandbox", "embedded_fonts": engine.FONTS}
        (output / "build.json").write_text(json.dumps(build, indent=2), encoding="utf-8")
        resources = work / "resources.zip"
        base = work / "unsigned.apk"
        aligned = work / "aligned.apk"
        run(tools / "aapt2", "compile", "--dir", root / "android/res", "-o", resources)
        run(tools / "aapt2", "link", "-o", base, "--manifest", root / "android/AndroidManifest.xml",
            "-I", android_jar, "--min-sdk-version", MIN_SDK, "--target-sdk-version", TARGET_SDK,
            "--version-code", VERSION_CODE, "--version-name", version, resources)
        with zipfile.ZipFile(base, "a") as archive:
            for abi, library in libraries.items():
                archive.write(library, f"lib/{abi}/libpeach_sandbox.so", compress_type=zipfile.ZIP_STORED)
            for file in sorted(licenses.iterdir()):
                archive.write(file, "assets/licenses/" + file.name, compress_type=zipfile.ZIP_DEFLATED)
            archive.write(output / "build.json", "assets/build.json", compress_type=zipfile.ZIP_DEFLATED)
        run(tools / "zipalign", "-P", "16", "-f", "-v", "4", base, aligned)
        run(tools / "apksigner", "sign", "--ks", keystore, "--ks-key-alias", "peach-development",
            "--ks-pass", "env:PEACH_APK_PASSWORD", "--key-pass", "env:PEACH_APK_PASSWORD",
            "--v1-signing-enabled", "false", "--v2-signing-enabled", "true", "--v3-signing-enabled", "true",
            "--v4-signing-enabled", "false", "--out", apk, aligned, env=signing_env)
    signature = run(tools / "apksigner", "verify", "--verbose", "--print-certs", apk)
    if not re.search(r"Verified using v2 scheme.*:\s*true", signature):
        raise ValueError("APK v2 signature was not verified")
    if not re.search(r"certificate SHA-256 digest:\s*" + cert_sha256, signature, re.IGNORECASE):
        raise ValueError("APK signing certificate differs from the recorded certificate")
    (output / "signature-verification.txt").write_text(signature, encoding="utf-8")
    alignment = run(tools / "zipalign", "-c", "-P", "16", "-v", "4", apk)
    (output / "alignment-verification.txt").write_text(alignment, encoding="utf-8")
    native_entries = verify_apk_libraries(apk)
    for abi, entry in native_entries.items():
        if entry["sha256"] != hashlib.sha256(libraries[abi].read_bytes()).hexdigest():
            raise ValueError(f"Packaged library differs from the checked ELF: {abi}")
    badging = run(tools / "aapt2", "dump", "badging", apk)
    validate_badging(badging, version)
    (output / "apk-badging.txt").write_text(badging, encoding="utf-8")
    verification = {"commit": build["commit"], "status": "passed", "signature": "verified-development-key",
                    "certificate_sha256": cert_sha256, "zipalign": "passed-16k", "elf": elf_reports,
                    "apk_native_entries": native_entries, "device_runtime_tested": False}
    (output / "verification.json").write_text(json.dumps(verification, indent=2), encoding="utf-8")
    (output / "README.txt").write_text(
        "桃野 · PeachSandbox 0.4.0 Android 开发版\n"
        "通用 APK 包含 arm64-v8a 与 x86_64，需要 Android 8.0/API 26 以上与 Vulkan 图形支持，横屏运行。\n"
        "安装 PeachSandbox-0.4.0-android-universal.apk；触屏移动、视角和物品栏由游戏提供。\n"
        "存档在应用内部数据 worlds/first-camp；卸载应用会删除存档。\n"
        "本包使用本次云构建临时生成的开发密钥签名，不是生产签名。私钥不进入产物。\n"
        "每次构建的开发证书可能不同，不能直接覆盖不同证书的旧版本；卸载前请先保留所需数据。\n"
        "构建、签名、ELF与16 KiB对齐结果见 verification.json；是否完成设备运行验收另由交付说明记录。\n"
        "许可见 licenses/，同样随 APK 的 assets/licenses/ 内附。源码：https://github.com/VoxelSpring/PeachSandbox\n",
        encoding="utf-8")
    sums = [f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.relative_to(output).as_posix()}"
            for path in sorted(output.rglob("*")) if path.is_file()]
    (output / "SHA256SUMS.txt").write_text("\n".join(sums) + "\n", encoding="ascii")
    print(json.dumps({"apk": str(apk), "sha256": hashlib.sha256(apk.read_bytes()).hexdigest(),
                      "signature": "verified-development-key", "abis": list(TARGETS)}))


if __name__ == "__main__":
    main()
