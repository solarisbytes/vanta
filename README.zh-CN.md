# Vanta

[English](README.md) | 简体中文

Vanta — 一个现代的 Mihomo 桌面客户端

## 项目定位与合规使用声明

Vanta 是一个开源的 Mihomo（Clash.Meta）桌面图形客户端，仅提供配置管理、策略编排、流量统计与本地内核控制等通用网络调试能力。

- **不提供代理服务**：本项目不内置节点、订阅源、机场推荐，不运营也不销售任何网络接入服务。
- **用户自备配置**：所有订阅与配置文件均由用户自行导入，其来源与使用方式由用户自行负责。
- **合法合规使用**：请在使用前确认所在国家或地区的法律法规。使用者应自行确保其配置与网络行为合法，不得将本项目用于任何违法用途。
- **开源发布**：本项目通过 GitHub 开源发布，不提供任何境内分发渠道或商业运营服务。

## 免责声明

本项目按「现状」提供，不附带任何明示或暗示的担保。作者与贡献者不对因使用或无法使用本项目导致的任何直接或间接损失负责，亦不对用户自行导入的配置内容与网络行为承担责任。详见 [LICENSE](LICENSE)。

## 本地编译安装

```bash
pnpm install
pnpm install:local
```

该命令会编译 release 包，并将 `Vanta.app` 安装到 `/Applications`
后自动启动。可用 `INSTALL_DIR="$HOME/Applications" pnpm install:local` 指定安装目录，
设置 `OPEN_AFTER_INSTALL=0` 可安装后不启动。

构建需要 updater 私钥（`bundle.createUpdaterArtifacts` 已开启）。本地构建会自动读取
`.tauri/vanta-updater.key` 与 `.tauri/vanta-updater.password`（若环境变量已设置则优先使用
环境变量）；这两个文件被 `.gitignore` 忽略，不会提交进 Git。缺失时可用
`pnpm tauri signer generate -w .tauri/vanta-updater.key` 生成并同步公钥到
`src-tauri/tauri.conf.json`，或手动导出 `TAURI_SIGNING_PRIVATE_KEY` /
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。

发布包内置当前平台的 Mihomo 内核 sidecar（构建前由 `pnpm fetch:mihomo` 下载到
`src-tauri/binaries/`，不会提交进 Git），安装后无需额外下载内核即可启动；内核自动更新
仍会下载到应用数据目录 `bin/` 中，不回写签名的应用包。Geo 数据库（`geoip.metadb` /
`geosite.dat`；订阅使用 `IP-ASN` / `SRC-IP-ASN` 规则时还会按需下载 `ASN.mmdb`）不随包发布，且仅在代理内核启动连接后通过本地代理按需下载（缺失时先以临时配置启动内核，下载完成后自动热重载恢复完整 Geo 规则）。

## 备份渠道

备份渠道支持 Google Drive、WebDAV、S3 兼容存储和本地目录。

Google Drive 使用 OAuth 2.0 PKCE + 本机回环重定向，仅申请 `openid`、`email` 与 `drive.file` 作用域（不申请完整 Drive 访问权限）。默认使用编译期内置的桌面应用 OAuth 客户端：可在构建时设置
`VANTA_GDRIVE_CLIENT_ID` / `VANTA_GDRIVE_CLIENT_SECRET` 环境变量注入，或在渠道表单的
「高级选项」中填写自备的 Google Cloud 桌面应用 OAuth 客户端。刷新令牌作为渠道密钥保存在系统钥匙串中（钥匙串不可用时回退到 0600 文件）。

注意：Google 将桌面应用（Desktop app）类型的 OAuth Client Secret 视为非机密，内置到安装包
属预期行为，因此请勿使用 Web 应用类型的客户端凭据。面向公众分发时，Google 要求为
`drive.file` 作用域完成 OAuth 应用验证（隐私政策、授权域名等）；未验证前可通过自备客户端
在测试用户范围内使用。

## GitHub Release

推送 `v*` 标签（例如 `git tag v0.1.0 && git push origin v0.1.0`）会触发
`.github/workflows/release.yml`，分别在 macOS（Apple Silicon / Intel）、Linux x64 和
Windows x64 上构建并发布到同一个 GitHub Release：

- macOS：`.dmg`
- Linux：`.deb`、`.rpm`、`.AppImage`
- Windows：`.msi`、NSIS `.exe`

也可以在 Actions 页面手动运行 `Release` workflow 并填写已有标签。

### 一键安装（macOS）

复制执行即可安装最新 Release（公开仓库，无需 `gh` CLI 或 token）：

```bash
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | bash
```

指定版本或安装目录：

```bash
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | bash -s v0.3.1
curl -fsSL https://raw.githubusercontent.com/solarisbytes/vanta/main/scripts/install-release.sh | INSTALL_DIR="$HOME/Applications" bash
```

该命令会从 `main` 分支下载并执行 `scripts/install-release.sh`，介意的话可以先打开脚本审阅。
私有 fork 或已登录 `gh` CLI 时，也可以改用带鉴权的 GitHub API 拉取脚本：

```bash
gh auth login   # 首次需要
gh api -H "Accept: application/vnd.github.raw" \
  repos/solarisbytes/vanta/contents/scripts/install-release.sh | bash -s
```

在仓库内也可以直接执行：

```bash
pnpm install:release          # 安装最新 Release
pnpm install:release v0.3.1   # 安装指定版本

# 没有 gh 时用 curl + GitHub token 下载（私有仓库需要 token）
GITHUB_TOKEN=ghp_xxx pnpm install:release
```

脚本优先用已登录的 `gh` CLI，否则回退到 `curl`（公开仓库无需 token）。
脚本会下载当前架构的 `.dmg`、校验 `SHA256SUMS`、优雅退出正在运行的 Vanta、
替换 `/Applications/Vanta.app` 并启动。默认保留 Gatekeeper 的 quarantine 属性（未签名版本可设
`VANTA_ALLOW_QUARANTINE_STRIP=1` 显式清除）。可用 `INSTALL_DIR` 指定安装目录，
`OPEN_AFTER_INSTALL=0` 安装后不启动。

不想从 GitHub 下载时，本地源码直接安装不需要任何 GitHub 凭据：

```bash
pnpm install:local
```

### 未签名构建的打开方式

当前发布包未配置 Apple / Windows 代码签名（无开发者证书）：

- **macOS**：从 GitHub Release 下载的 App 首次打开会被 Gatekeeper 拦截。请在
  “系统设置 → 隐私与安全性”中点击“仍要打开”，或右键 App 选择“打开”；也可执行：

  ```bash
  xattr -dr com.apple.quarantine /Applications/Vanta.app
  ```

  本地构建安装（`pnpm install:local`）不会带网络下载隔离属性，不受此限制。

- **Windows**：SmartScreen 提示“未知发布者”时，点击“更多信息 → 仍要运行”。
- 每个 Release 附带 `SHA256SUMS`，可核对下载包完整性：

  ```bash
  sha256sum -c SHA256SUMS
  ```

### 内核清单签名（不依赖 OS 证书）

Release workflow 会生成 `core-manifest.json`（列出各平台 Mihomo 内核资产与 SHA-256）
并使用 updater 的 minisign 私钥签名，上传 `core-manifest.json` 与 `core-manifest.json.sig`。
应用内内核更新会校验清单签名（公钥与 `plugins.updater.pubkey` 一致）并核对下载资产的
SHA-256，校验失败时拒绝安装。首次启动按需下载内核也走同一校验流程。

> 注意：旧 Release 若未包含 `core-manifest.json`，内核自动/手动更新会失败并提示缺少签名清单；
> 发布新版本时请确认该文件与 `.sig` 已上传。

## 软件更新

应用内更新入口位于 **设置 → 软件更新**。应用会按设置的间隔检查 GitHub Release 的
`latest.json`，发现新版本后可下载、校验签名并安装，随后重启应用完成更新。

发布前需要在仓库 Secrets 中配置：

- `TAURI_SIGNING_PRIVATE_KEY`：Tauri updater 私钥内容（或本地私钥文件路径）
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`：私钥密码

公钥位于 `src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey`。如需重新生成密钥对：

```bash
pnpm tauri signer generate -w .tauri/vanta-updater.key
```

将生成的 `.pub` 内容替换到 `pubkey`，并把私钥内容（非文件路径）与密码配置到 GitHub
Secrets（`core-manifest.json` 也使用同一密钥签名，需要 `tauri signer sign` 能读取私钥内容）。
Release 工作流会为各平台构建 updater 产物、生成签名，并上传合并后的 `latest.json`。

## 托盘交互

- **macOS**：主界面可见或最小化时，无修饰键左键点击菜单栏图标会把主界面切回前台；主界面隐藏到托盘（关闭窗口或静默启动）时，左键点击弹出托盘菜单（菜单内含“打开主界面”）。Control+点击与右键始终弹出托盘菜单；Shift/Option/Command 修饰键点击会透传给 AppKit/系统处理（例如 Command+拖动调整菜单栏图标位置）。
- **Windows**：左键点击托盘图标始终显示/聚焦主界面；右键点击弹出托盘菜单（菜单内含“打开主界面”）。
- **Linux**：AppIndicator 无法区分左右键，点击托盘始终弹出菜单（菜单内含“打开主界面”）。

## 资源占用优化

- 内核日志级别可在 **设置 → 日志** 调整，默认 `warning`（仅警告与错误），避免每条连接写日志。
- 订阅来源的 `url-test` / `fallback` / `load-balance` 策略组在运行时配置中探测间隔下限为 600 秒（用户自定义组保持所填间隔）。
- 窗口隐藏/最小化到托盘时，连接快照降为每 5 秒采集一次并跳过流量/内存的界面事件（托盘速率与统计仍持续记录）；定时测速在窗口不可见时暂停。

## 防泄露保护

**设置 → DNS 与防泄露 → 防泄露保护** 可一键启用 TUN 全隧道、DNS 接管、加密 DNS 上游以及 QUIC / DoT / 常见 DoH 拦截规则，并在设置页显示内核层防护状态；还可选开启严格模式，额外拦截常见 WebRTC STUN/TURN 端口。浏览器安全 DNS 与 WebRTC 仍需按需在浏览器中关闭并用“防泄漏自检”复核。

## 参与贡献与安全披露

- 参与贡献前请阅读 [CONTRIBUTING.md](CONTRIBUTING.md)。
- 发现安全问题请按 [SECURITY.md](SECURITY.md) 私下报告，不要在公开 Issue 中披露细节。

## 许可证

本项目基于 [MIT License](LICENSE) 开源。
