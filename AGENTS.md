# PeachSandbox · 开发入口

这是独立的单机沙盒游戏，使用公开 PeachCore 引擎接口。引擎依赖固定提交，不复制或依赖编辑器内部实现。

- 当前智能体独立完成，不使用子智能体或委派。
- 除 TypeScript 外不在本地编译；Rust 构建、测试、Clippy、格式和画面验证走 .github/workflows/game.yml。
- 代码检查后必须提交并推送，并核对对应提交的云端结果。
- 需要交付包时完成云构建、签名状态及文件摘要校验；缺少签名凭据时明确记录未签名。
- Android 调试仅允许现有且完整名称为「MuMu安卓设备」的实例。
- 遵守 LICENSE，项目源码从开发开始公开，不提交密钥、用户存档或本地产物。

先读 README.md、docs/plan.md。玩法在 src/game.rs，地形在 src/world.rs，物品在 src/inventory.rs，存档在 src/save.rs。
