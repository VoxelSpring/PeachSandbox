# Android 开发包

`.github/workflows/android.yml` 在 Ubuntu 24.04 云端用固定 Rust 工具链构建两个 release cdylib：`aarch64-linux-android` 与 `x86_64-linux-android`。不在本地编译 Rust 或 Android 资源。

应用为 `org.voxelspring.peachsandbox`，版本 0.4.0 / versionCode 400。入口是系统 `android.app.NativeActivity`，加载 `libpeach_sandbox.so`，无 Java/Dex 代码。横屏，最低 API 26，目标 API 36，SDK Build Tools 36.0.0，NDK 29.0.14206865；依赖 Vulkan。字体由引擎在 Android 库中嵌入。

云构建产物 `PeachSandbox-android-universal` 包含可安装的通用 APK、两套 ELF 验证、签名证书与验证日志、16 KiB 对齐检查、构建来源、实际第三方及字体许可和 SHA-256 清单。许可同时位于 APK 的 `assets/licenses/`，构建信息位于 `assets/build.json`。

打包先调用 `aapt2` 编译 Manifest/图标资源，再加入两个 ABI 的原生库。原生库不压缩，应用声明 `extractNativeLibs=false`；`zipalign -P 16` 后调用 `apksigner`，签名后重新检查对齐。每个 ELF 必须包含 `android_main` 与 `ANativeActivity_onCreate`，每个 LOAD 段对齐至少 16 KiB，APK 中原生库的数据起点也必须为 16 KiB 整数倍。未知的非系统动态依赖会使打包失败。

当前使用每次云构建临时生成的开发签名，不是生产分发证书。私钥只放在 runner 临时目录，打包结束删除，不提交或上传。产物只附公钥证书与 SHA-256 指纹。不同构建的证书可能不同，因此不能直接覆盖不同证书的已安装版本；卸载会删除应用内部存档。

只有完成设备启动、触屏、背包及存档恢复检查后，才能声称通过 Android 运行验收；构建校验报告的 `device_runtime_tested` 默认 false。模拟器检查只允许现有且完整名称为「MuMu安卓设备」的实例，不创建、复制或切换到带后缀实例。

构建脚本：`python tools/package_android.py <arm64 cargo-jsonl> <x86_64 cargo-jsonl>`。纯 Python 校验测试：`python -m unittest discover -s tools -p test_package_android.py`，不调用编译器。
