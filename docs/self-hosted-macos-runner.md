# 使用本地 macOS 机器作为 GitHub Actions self-hosted runner

GitHub-hosted macOS runner 容易排队或超时。可以把一台本地 Apple Silicon Mac
注册为仓库级 self-hosted runner，并让 CI 的 `push main` / `workflow_dispatch`
以及 Release 的 macOS 任务路由到它；Linux / Windows 仍使用 GitHub-hosted runner。

## 安全边界

本仓库是 public repo。**绝不能让 self-hosted runner 执行 `pull_request` 工作流**：
来自 fork 的 PR 可以修改构建脚本并在你的机器上执行任意代码。

当前工作流已做保护：

- `ci.yml`：只有 `push` 到 `main` 和 `workflow_dispatch` 的 macOS 任务会读取
  `vars.MACOS_RUNNER`；`pull_request` 始终使用 `macos-latest`。
- `release.yml`：只在 tag push 和 `workflow_dispatch` 触发，macOS 任务会使用
  `vars.MACOS_RUNNER`。
- 未设置 `MACOS_RUNNER` 变量时，所有任务行为与原来完全一致（仍用
  `macos-latest`），可随时删除变量回退。

本地 runner 会收到 Release 的签名 secrets（`TAURI_SIGNING_PRIVATE_KEY`、
Apple 签名证书等）。机器本身必须可信、磁盘加密、不要让其他人登录 runner 用户。

### 公开日志隐私

本仓库是 public repo，Actions 日志任何人可见。self-hosted job 的 `Set up job`
阶段（在任何 workflow step 之前）由 runner 固定打印 `Machine name: '<hostname>'`；
`checkout`、工具链等步骤也会输出 `$HOME`（`/Users/<用户名>`）路径。

- `ci.yml` 和 `release.yml` 已在 `Checkout` 前加 `Mask runner identity` 步骤，通过
  `::add-mask::` 遮蔽 `$HOME`、`hostname` 和 `hostname -s`。不单独遮蔽 `id -un`，
  以免专用用户名 `runner` 把日志里的英文单词 `runner` 全部打成 `***`。
- `cleanup-self-hosted-logs.yml` 会在 `CI` / `Release` 结束后自动检测是否用过
  `vanta-macos` runner；用过则删除该 run 的全部公开日志，清理 `Set up job` 里
  无法被 step 遮蔽的 `Machine name` 以及运行期间的其他痕迹。
- **`Set up job` 里的 `Machine name` 无法被 step 内 mask 覆盖**。若不能接受主机名公开：
  - 改中性的主机名：`sudo scutil --set LocalHostName vanta-mac` 和
    `sudo scutil --set HostName vanta-mac`；或
  - 只让 Release 走 self-hosted（CI 回到 `macos-latest`），并在发布后用
    `gh api -X DELETE repos/solarisbytes/vanta/actions/runs/<run_id>/logs` 删除日志；或
  - `gh variable delete MACOS_RUNNER` 完全停用 self-hosted。

## 1. 本地机器准备

- macOS（建议 Apple Silicon，macOS 14+；一台机器可以同时交叉编译 arm64 和 x64）
- 已安装 Xcode Command Line Tools：`xcode-select --install`
- 若提示 license 未同意：`sudo xcodebuild -license accept`
- 至少 30 GB 可用磁盘（Rust target、Node modules、Tauri bundle、缓存）
- 机器在发布期间不能睡眠：系统设置 → 电池/显示器 → 防止自动睡眠；或临时执行
  `caffeinate -dimsu`
- 不需要手动安装 Rust / Node / pnpm：工作流里的 setup action 会安装它们

## 2. 注册 self-hosted runner

在 GitHub 仓库页面：**Settings → Actions → Runners → New self-hosted runner**，
选择 macOS / ARM64（或 X64），复制页面给出的下载和配置命令。关键步骤：

```bash
mkdir -p ~/actions-runner && cd ~/actions-runner
# 下载地址以 GitHub 页面显示的版本为准
curl -o actions-runner-osx-arm64.tar.gz -L \
  https://github.com/actions/runner/releases/download/vX.Y.Z/actions-runner-osx-arm64-X.Y.Z.tar.gz
tar xzf actions-runner-osx-arm64.tar.gz

# token 使用页面上的 registration token（不要提交到仓库）
./config.sh \
  --url https://github.com/solarisbytes/vanta \
  --token <REGISTRATION_TOKEN> \
  --name vanta-macos \
  --labels vanta-macos \
  --work _work
```

`--labels vanta-macos` 会额外添加自定义标签；runner 默认还会带有
`self-hosted`、`macOS`、`ARM64`（或 `X64`）。工作流只按 `vanta-macos` 这一个
自定义标签路由，避免误匹配。

先用前台方式验证一次：

```bash
./run.sh
```

看到 `Listening for Jobs` 后到 GitHub Actions 页面确认 runner 为 Idle；确认无误后
改为后台服务（关闭终端仍可运行）：

```bash
./svc.sh install
./svc.sh start
./svc.sh status
```

## 3. 让工作流路由到本地 runner

在仓库根目录设置 Actions repository variable：

```bash
gh variable set MACOS_RUNNER --body vanta-macos
gh variable list | grep MACOS_RUNNER
```

之后：

- `CI` 中 `push main` / `workflow_dispatch` 的 macOS job 在本地机器运行；
  PR 仍在 GitHub-hosted `macos-latest` 运行。
- `Release` 的两个 macOS job（Apple Silicon / Intel）都会在本地 runner 上执行。
  只有一个 runner 实例时它们会按顺序执行；如果希望并行，可以在另一台 Mac 上再注册
  一个同标签 runner。
- Linux / Windows job 不受影响。

回退到 GitHub-hosted macOS：

```bash
gh variable delete MACOS_RUNNER
```

## 4. 签名与发布注意事项

- Release workflow 通过 GitHub secrets 注入签名变量，self-hosted runner 不需要把
  `.tauri/` 私钥或证书放进仓库。
- 若 macOS 签名失败，先检查 runner 用户是否能访问登录 keychain，以及 Xcode 命令行
  工具是否完整；必要时在 runner 机器上手动解锁 keychain 后重试。
- 本地 runner 的工作目录（默认 `_work`）会保留 Cargo target、`node_modules` 和
  `.cache/mihomo`：workflow 在 self-hosted 上跳过 `Swatinem/rust-cache` 与
  `actions/cache`，并关闭 `actions/checkout` 的 `clean`，避免每次任务前删除本地
  增量缓存。后续构建会显著快于 GitHub-hosted runner；不要在发布期间清理 `_work`。
- 需要强制干净构建时，可手动删除 `~/actions-runner/_work/vanta/vanta/src-tauri/target`
  或整个 `_work` 目录后重跑任务。
- 如果本地 runner 离线，workflow 会一直排队等待该标签直到超时。长时间不用时删除
  `MACOS_RUNNER` 变量即可回退 hosted。

## 5. 常见排查

| 现象                   | 检查                                                                                        |
| ---------------------- | ------------------------------------------------------------------------------------------- |
| job 一直 queued        | `./svc.sh status` / GitHub Settings → Actions → Runners 是否 Idle；确认标签是 `vanta-macos` |
| 构建中机器休眠导致超时 | 关闭自动睡眠，发布期间使用 `caffeinate -dimsu`                                              |
| 找不到 `clang` / SDK   | `xcode-select -p`，重新执行 `xcode-select --install`                                        |
| 缓存目录过大           | 清理 `~/actions-runner/_work` 之外的旧 target；保留 `_work` 内缓存可加速后续构建            |
| 签名 keychain 报错     | 确认 runner 用户已登录图形会话、keychain 已解锁，且 `APPLE_CERTIFICATE` 等 secrets 完整     |

## 6. 无 self-hosted runner 时的本地手工发布兜底

GitHub-hosted macOS runner 容量不足时，Linux/Windows 资产仍会进入 draft Release，只有两个 macOS job 失败。若不能等待，可在 macOS arm64 主机本地构建并补全 draft Release：

1. 准备两个 sidecar（Intel 目标交叉编译）：

   ```bash
   MIHOMO_TARGET_TRIPLE=x86_64-apple-darwin bash ./scripts/fetch-mihomo.sh
   ```

2. 以空 `VANTA_VERSION_SUFFIX` 构建两个 target，并按需注入 Google Drive OAuth client（来自 OAuth JSON 的 `installed` 对象，不要提交）：

   ```bash
   VANTA_VERSION_SUFFIX= VANTA_GDRIVE_CLIENT_ID=... VANTA_GDRIVE_CLIENT_SECRET=... \
     ./scripts/tauri-build.sh --target aarch64-apple-darwin
   VANTA_VERSION_SUFFIX= VANTA_GDRIVE_CLIENT_ID=... VANTA_GDRIVE_CLIENT_SECRET=... \
     ./scripts/tauri-build.sh --target x86_64-apple-darwin
   ```

   产物位于 `src-tauri/target/<triple>/release/bundle/{dmg,macos}`。

3. 按 tauri-action 的命名上传 macOS 资产并 `gh release upload vX.Y.Z ...`：

   - `Vanta_<ver>_aarch64.dmg`、`Vanta_<ver>_aarch64.app.tar.gz` + `.sig`
   - `Vanta_<ver>_x64.dmg`、`Vanta_<ver>_x64.app.tar.gz` + `.sig`

4. 下载 draft 的 `latest.json`，补充 `darwin-aarch64` / `darwin-aarch64-app` 与 `darwin-x86_64` / `darwin-x86_64-app`（`url` 为对应 `.app.tar.gz` 的 asset API URL，`signature` 为 `.sig` 内容），再 `gh release upload vX.Y.Z latest.json --clobber`。

5. 本地复刻 `core-manifest` job：生成 `core-manifest.json`（校验 `scripts/mihomo-checksums.txt`），用 `.tauri/vanta-updater.key` / `.tauri/vanta-updater.password` 执行 `pnpm tauri signer sign <abs-path>/core-manifest.json`，上传 `core-manifest.json` + `.sig`；下载全部资产到临时目录并生成/上传 `SHA256SUMS`（除 `SHA256SUMS` 自身外的所有文件）。

6. 当 `SHA256SUMS`、`core-manifest.json`、`core-manifest.json.sig`、`latest.json` 和两个 macOS bundle 都存在后发布：

   ```bash
   gh release edit vX.Y.Z --draft=false --latest
   ```

注意：本地构建默认未签名；`pnpm tauri signer sign` 按仓库根目录解析相对路径，需传绝对路径。
