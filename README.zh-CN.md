# Vanta

[English](README.md) | 简体中文

Vanta —— 现代 Mihomo（Clash.Meta）桌面客户端，支持 macOS、Linux 与 Windows。

## 功能

- 配置与订阅管理、策略编排、规则测试、流量统计
- 系统代理、TUN 模式、DNS 接管、防泄露保护
- 备份到 Google Drive、WebDAV、S3 兼容存储或本地目录
- 内核与应用自动更新（签名校验）、内置 Mihomo sidecar、Geo 数据按需下载

## 安装（macOS）

一行命令安装最新 GitHub Release：

```bash
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | bash
```

指定版本或安装目录：

```bash
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | bash -s v0.2.0
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | INSTALL_DIR="$HOME/Applications" bash
```

在仓库内可从源码构建安装（`pnpm install:release` 也可安装 Release，私有仓库需设置 `GITHUB_TOKEN`）：

```bash
pnpm install
pnpm install:local
```

发布包未做代码签名。macOS 首次打开请在 **系统设置 → 隐私与安全性 → 仍要打开**（或执行 `xattr -dr com.apple.quarantine /Applications/Vanta.app`）；Windows 在 SmartScreen 提示中选择 **更多信息 → 仍要运行**。每个 Release 附带 `SHA256SUMS` 可校验完整性。

## 构建与发布

- `pnpm tauri:dev` / `pnpm tauri:build` —— 开发运行 / 构建发布包；`pnpm fetch:mihomo` 下载 Mihomo sidecar 到 `src-tauri/binaries/`。
- 构建需要 updater 签名密钥：`.tauri/vanta-updater.key` 与 `.tauri/vanta-updater.password`，或环境变量 `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`；公钥位于 `src-tauri/tauri.conf.json`。
- 推送 `v*` 标签会运行 `.github/workflows/release.yml`，发布 macOS `.dmg`（arm64/x64）、Linux `.deb`/`.rpm`/`.AppImage`、Windows `.msi`/NSIS `.exe`，以及 `latest.json`、`core-manifest.json`（含 `.sig`）与 `SHA256SUMS`。

## 说明

- 应用内更新位于 **设置 → 软件更新**，校验签名的 `latest.json`；内核更新校验签名的 `core-manifest.json`。
- Geo 数据库（`geoip.metadb`、`geosite.dat`，按需 `ASN.mmdb`）不随包发布，内核连接后通过本地代理按需下载。
- Google Drive 备份使用 OAuth 2.0 PKCE 与内置桌面客户端（构建时通过 `VANTA_GDRIVE_CLIENT_ID` / `VANTA_GDRIVE_CLIENT_SECRET` 注入，发布流程已接入仓库 Secrets；也可在渠道高级选项中填写自备客户端）；密钥保存在系统钥匙串。

## 定位与合规

Vanta 是 Mihomo（Clash.Meta）的开源图形客户端，不提供代理服务、节点、订阅源或推荐；用户自行导入配置并对合法合规使用负责。本项目按「现状」提供，不附带任何担保，详见 [LICENSE](LICENSE)。

## 贡献与安全

参与贡献前请阅读 [CONTRIBUTING.md](CONTRIBUTING.md)，架构与约定见 [AGENTS.md](AGENTS.md)；安全问题请按 [SECURITY.md](SECURITY.md) 私下报告。
