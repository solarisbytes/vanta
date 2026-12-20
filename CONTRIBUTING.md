# 贡献指南

感谢你愿意为 Vanta 做出贡献。

## 开发约定

- 动手前请阅读 [`AGENTS.md`](AGENTS.md) 与 `.agents/` 下的规范。
- 前端改动需通过 `pnpm build` 与 `pnpm test`；后端改动需通过 `cargo check` 与 `cargo test`。
- 提交前运行 `pnpm format`。
- 新增或修改 Tauri IPC 命令请遵循 `.agents/skills/add-tauri-ipc/SKILL.md`。

## 内容边界

本项目是纯客户端工具，以下内容不接受：

- 内置节点、订阅源、机场推荐或任何形式的代理服务
- 宣传或引导规避当地法律法规的内容
- 未经说明的遥测、统计或用户隐私数据收集

## 提交 Pull Request

- 说明改动目的、实现思路与验证方式。
- 涉及 UI 改动请附截图或录屏。
- 涉及配置格式、备份格式或 IPC 契约变更时，请同步更新文档与测试。
