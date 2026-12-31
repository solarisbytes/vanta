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

指定版本（将 `vX.Y.Z` 替换为 [Releases](https://github.com/solarisbytes/vanta/releases) 中的任意标签）或安装目录：

```bash
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | bash -s vX.Y.Z
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | INSTALL_DIR="$HOME/Applications" bash
```

在仓库内可从源码构建安装（`pnpm install:release` 也可安装 Release，私有仓库需设置 `GITHUB_TOKEN`）：

```bash
pnpm install
pnpm install:local
```

发布包未做代码签名。Windows 在 SmartScreen 提示中选择 **更多信息 → 仍要运行**。每个 Release 附带 `SHA256SUMS` 可校验完整性。

特权 TUN 服务安装采用 fail-closed：helper/core 来源必须是 root 所有且位于非特权用户不可写的路径；在 macOS 上，应用与 helper 具有匹配编译期 `VANTA_APPLE_TEAM_ID` 的 Developer ID 签名，或 helper 为随当前运行的 Vanta 应用一起分发的同级常规文件（非符号链接、非组/世界可写）也视为可信。未签名 debug 构建若需启用服务，必须显式设置 `VANTA_ALLOW_UNSIGNED_SERVICE_SOURCE=1`。官方发布包未签名，但在 `/Applications` 中正常安装后仍可使用特权 TUN 服务（信任当前运行的 App bundle 自带的 helper，提权复制时仍做 SHA-256 校验）。内置 Mihomo 的哈希在构建期固定，特权安装不会接受用户可写目录中被替换的二进制。

### macOS 未签名应用提示

如果 macOS 提示 **「Vanta 已损坏，无法打开」** 或 **「无法打开，因为无法验证开发者」**，清除隔离属性即可：

```bash
xattr -dr com.apple.quarantine /Applications/Vanta.app
```

也可以在 **系统设置 → 隐私与安全性** 中点击 **仍要打开**。若安装到了自定义目录，请相应调整命令中的路径。

## 构建与发布

- `pnpm tauri:dev` / `pnpm tauri:build` —— 开发运行 / 构建发布包；`pnpm fetch:mihomo` 下载 Mihomo sidecar 到 `src-tauri/binaries/`。
- 开发运行与本地构建的版本号带 `-dev` 后缀（如 `v0.7.0-dev`），官方发布保持纯 semver；可用 `VANTA_VERSION_SUFFIX=` 在本地构建无后缀版本。
- 构建需要 updater 签名密钥：`.tauri/vanta-updater.key` 与 `.tauri/vanta-updater.password`，或环境变量 `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`；公钥位于 `src-tauri/tauri.conf.json`。
- 推送 `v*` 标签会运行 `.github/workflows/release.yml`，发布 macOS `.dmg`（arm64/x64）、Linux `.deb`/`.rpm`/`.AppImage`、Windows `.msi`/NSIS `.exe`，以及 `latest.json`、`core-manifest.json`（含 `.sig`）与 `SHA256SUMS`。

## 说明

- 应用内更新位于 **设置 → 软件更新**，校验签名的 `latest.json`；内核更新校验签名的 `core-manifest.json`。
- Geo 数据库（`geoip.metadb`、`geosite.dat`，按需 `ASN.mmdb`）不随包发布，内核连接后通过本地代理按需下载。
- Google Drive 备份使用 OAuth 2.0 PKCE 与内置桌面客户端（构建时通过 `VANTA_GDRIVE_CLIENT_ID` / `VANTA_GDRIVE_CLIENT_SECRET` 注入，发布流程已接入仓库 Secrets；也可在渠道高级选项中填写自备客户端）；密钥保存在系统钥匙串。

## 定位与合规

Vanta 是 Mihomo（Clash.Meta）的开源图形客户端，与 MetaCubeX、Mihomo/Clash 项目、Google 以及任何代理服务或云存储服务商均无关联、未获其认可或赞助。

Vanta 不提供代理服务、节点、订阅源或推荐；用户自行导入配置，并需自行承担以下责任：

- 确保使用行为符合所在国家/地区的法律法规；
- 自行确认导入的配置、订阅、节点及备份目标合法可信；
- 应用对系统代理、DNS、TUN/路由设置或提权服务的修改（包括因配置错误导致的网络中断或流量泄露）；
- 系统钥匙串中的凭据以及备份数据的安全保管；
- 遵守所接入的第三方服务（Google Drive、WebDAV、S3 兼容存储）及上游来源（Mihomo 发布包、Geo 数据库）的服务条款。

发布包未做代码签名，自动更新的内核二进制与 Geo 数据库来自上游来源；安装应用或开启更新即表示你接受相应风险。本项目按「现状」提供，不附带任何明示或暗示的担保，作者不对使用本软件造成的任何损失或损害承担责任，详见 [LICENSE](LICENSE)。如不同意上述条款，请勿使用本软件。

## 贡献与安全

参与贡献前请阅读 [CONTRIBUTING.md](CONTRIBUTING.md)，命令、致命禁区与验收入口见 [AGENTS.md](AGENTS.md)；安全问题请按 [SECURITY.md](SECURITY.md) 私下报告，数据处理方式见 [PRIVACY.md](PRIVACY.md)。
