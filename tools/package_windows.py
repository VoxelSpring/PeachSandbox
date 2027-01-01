"""Stage one playable executable and notices for the dependencies actually built."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tomllib

from stage_fonts import stage


def main():
    root = Path.cwd()
    manifest = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    payload = root / "artifacts/windows-x64"
    payload.mkdir(parents=True)
    shutil.copyfile("target/release/peach-sandbox.exe", payload / "peach-sandbox.exe")
    stage(payload / "fonts")
    shutil.copyfile("LICENSE", payload / "LICENSE.txt")
    shutil.copyfile("README.md", payload / "README.md")
    # Reuse the engine's pinned notice collector on third-party Cargo records.
    spec = importlib.util.spec_from_file_location("engine_packaging", "engine/tools/package_windows.py")
    engine = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(engine)
    messages = []
    for line in Path(sys.argv[1]).read_text(encoding="utf-8-sig").splitlines():
        event = json.loads(line)
        if event.get("reason") != "compiler-artifact":
            continue
        dependency_manifest = Path(event["manifest_path"])
        # The five PeachCore packages share the complete LICENSE shipped above.
        if dependency_manifest.parent.name in {"peach-audio", "peach-client", "peach-core", "peach-save", "peach-voxel"}:
            continue
        if dependency_manifest == root / "Cargo.toml":
            continue
        messages.append(line)
    docs = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()) / "share/doc/rust"
    notices = engine.dependency_notices(messages, docs)
    (payload / "THIRD-PARTY.txt").write_text(notices, encoding="utf-8")
    shutil.copyfile(docs / "COPYRIGHT-library.html", payload / "RUST-LIBRARY.html")
    build = {"game": "PeachSandbox", "version": manifest["package"]["version"], "commit": os.environ["GITHUB_SHA"],
             "engine_commit": manifest["dependencies"]["peach-client"]["rev"],
             "source": "https://github.com/VoxelSpring/PeachSandbox", "signature": "unsigned-development-build"}
    (payload / "build.json").write_text(json.dumps(build, indent=2), encoding="utf-8")
    (payload / "README.txt").write_text("桃野 · PeachSandbox\n完整解压后运行 peach-sandbox.exe。WASD 移动、鼠标观察、空格跳跃。\n按住左键挖掘、右键放置、Q 换材、F1 方向、F2 旋转、R 背包、F 保存、Esc 设置、Tab 界面。\n挖碎后先生成地面物品，靠近拾取才进背包；满包时留在地上。\n存档在 %LOCALAPPDATA%/PeachSandbox/worlds/first-camp，正常退出会保存。\n这是未签名的开发版本，保留 fonts 目录。详细操作和许可见 README.md 与 LICENSE.txt。\n源码：https://github.com/VoxelSpring/PeachSandbox\n", encoding="utf-8-sig")
    lines = []
    for path in sorted(p for p in payload.rglob("*") if p.is_file()):
        lines.append(hashlib.sha256(path.read_bytes()).hexdigest() + "  " + path.relative_to(payload).as_posix())
    (payload / "SHA256SUMS.txt").write_text("\n".join(lines) + "\n", encoding="ascii")


if __name__ == "__main__":
    main()
