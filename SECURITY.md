# 安全策略

## 报告漏洞

请不要在公开 Issue 中披露未修复的安全问题。请通过 GitHub 的私密漏洞报告功能（仓库 **Security → Report a vulnerability**）提交，或直接联系维护者。

报告时请尽量包含：

- 受影响的版本与平台
- 复现步骤
- 影响范围与可能的利用方式
- 建议的修复方向（如有）

我们会在确认问题后尽快修复，并在 Release 说明中致谢（如你愿意）。

## 范围

适用于本仓库的应用代码、构建与发布流程，包括：

- 应用更新与内核清单的签名校验流程
- 本地内核管理、系统代理接管与恢复、权限服务（`vanta-service`）
- 配置合成、订阅拉取与备份恢复逻辑

以下内容不属于本项目安全范围：

- 用户自行导入的订阅、配置文件或节点
- Mihomo 内核本身的漏洞（请反馈给 [MetaCubeX/mihomo](https://github.com/MetaCubeX/mihomo)）
- 第三方备份渠道（Google Drive / WebDAV / S3）的服务端问题

## 发布与签名

- 应用更新与内核清单均使用 minisign 签名校验，私钥不会进入仓库。
- 特权服务（`vanta-service`）仅从 root 锁定路径或匹配编译期固定 Apple Team ID 的签名产物安装；bundled Mihomo 使用构建期固定 SHA-256，拒绝用户可写来源。未签名 debug 构建需显式 `VANTA_ALLOW_UNSIGNED_SERVICE_SOURCE=1` 才允许本地开启特权模式。
- 发布产物附带 `SHA256SUMS`，可自行校验下载完整性。
- 内置的 Google Drive OAuth 客户端（`VANTA_GDRIVE_CLIENT_ID` / `VANTA_GDRIVE_CLIENT_SECRET`，经 GitHub Actions Secrets 注入）按 OAuth 已安装应用规范视为可公开的客户端凭据，会随安装包分发；若被滥用，创建新的 OAuth 客户端并更新仓库 Secrets 后重新发布即可轮换。
