# Vanta 功能演进与技术设计方案

> 基于 **Vanta v0.4.1**（`main` / `f578deb`）代码库现状整理。本文档从**第一性原理**出发，顺应 Vanta「声明式配置编译器 + 可解释 Mihomo 控制器」的核心模型，以最小原语、零冗余状态机与严格安全边界作为后续分阶段迭代的架构蓝图。

---

## 1. 设计哲学与架构不变量

### 1.1 第一性原理与定位

Vanta 的核心数据流极其纯粹：

```text
不可变原始源（Profiles + Overrides + Settings）
    ──► ConfigEngine / Composer（纯函数合成 + mihomo -t 校验）
    ──► runtime.yaml（原子替换 + 热重载）
    ──► Mihomo Core + 受控 OS 代理 / TUN 特权服务
```

围绕这条主线，所有演进均遵循三条克制原则：

1. **顺应底层模型，不造平行状态机**：优先复用 Mihomo 原生能力（如 `/proxies/:name/delay?url=`、源级 `dialer-proxy`、`/providers/*`）与 Vanta 现有原语（`RuleSource::Guard`、`CompositionSource`、`traffic_daily_dimension`、`TrayMenuSnapshot`、`policy::detect_policy_cycles`），避免在应用层对抗 OS 或绕过内核限制。
2. **一处原语解多类问题**：把零散导入入口收敛为统一解析预览管线；把“绕过代理直连”收敛为单一 typed 列表并派生到三处配置；把“永远该开”的内核参数直接内置为安全默认值，只暴露真正需要用户调优的少量控制项。
3. **不变量优先于功能堆砌**：不为了边缘场景破坏 `SystemProxyManager` 所有权契约、放宽 root 防护边界（`FORBIDDEN_RUNTIME_KEYS` / 禁止从用户可写目录加载特权二进制）或引入跨平台脆弱依赖（如 SSID 定位权限、二次探测子进程、`setcap` 免服务回退）。

### 1.2 架构不变量约束

- **原始配置不可变**：`profiles/<id>.yaml` 保持原始导入内容；覆写、链式代理注入、防泄漏与共存规则仅在合成 `runtime.yaml` 时生成，经 `mihomo -t` 验证后原子替换。
- **所有权边界清晰**：`SystemProxyManager` 仅管理 Vanta 自身写入的 OS 代理状态并在退出时还原，绝不在后台强行覆盖用户或其他 VPN/代理软件的修改。
- **统一写路径**：所有后台任务（托盘、调度器）修改设置或触发重载，必须走 `CoreManager` 既有锁与原子 `apply` 管线，禁止直接写 `settings.json` / `runtime.yaml`。
- **IPC 与插件最小权限**：Rust 载荷使用 `#[serde(rename_all = "camelCase")]` 与 `src/types/vanta.ts` 对齐；所有前端调用经 `src/services/tauri.ts` 并保留 `isTauriRuntime()` 浏览器降级；新增 Tauri 插件全部收口在 Rust 侧，不向 Webview 暴露多余插件能力（遵循 `.agents/skills/tauri-security`，Tauri 2.12.x）。
- **设置项全链路**：新增持久化设置须同步更新 `AppSettings` / `AppSettingsView` / `SettingsPatch` / `validate()` / `sanitized()`、TS 类型、设置页与 `src/components/settings/settingsSearch.ts` 可搜文本、`zh-CN` / `en-US` 双语 key（见 §6.1）。
- **安全与脱敏**：`external-controller` 仅绑定 `127.0.0.1` + bearer secret + 受限 CORS；敏感凭据仅存 OS Keychain；外部输入均须先预览确认、校验体积与格式；日志/错误/有效配置预览持续脱敏 URL Token、凭据与密钥。
- **视觉与术语规范**：遵循 macOS 原生极简密度与 `src/styles/globals.css` 语义 Token（禁用渐变与 `indigo`/`purple`/`violet` 类，复用 `src/components/ui/` 原语）；代码标识符与 i18n Key 统一使用 `profile`，外部协议头保留 `"subscription-userinfo"`。

---

## 2. 路线图总览与边界取舍

### 2.1 分阶段演进清单（13 项核心模块）

| 编号   | 优先级 | 模块                                       | 核心目标（极简原语）                                                                                                                                     | 主要涉及文件（后端 / 前端）                                                                                                    | 兼容性影响                                        |
| :----- | :----- | :----------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------- | :----------------------------------------------------------------------------------------------------------------------------- | :------------------------------------------------ |
| `P0-1` | P0     | 远程拉取增强与统一导入管线                 | `direct`/`proxy`/`auto` 拉取（UA 复用 `headers`）；`clash://` Deep Link 单槽拉取；统一 `inspect_import_input` 文本/路径预览管线                          | `core/models/profile.rs`, `core/profile_store.rs`, `lib.rs`, `tauri.conf.json` / `AddProfileModal.tsx`, `ProfileMetaModal.tsx` | `ProfileMeta` 新增 `fetchMode` 默认字段，向后兼容 |
| `P0-2` | P0     | 托盘菜单快捷切节点                         | 扩展既有 `TrayMenuSnapshot`：主入口及最多 3 个收藏策略组，一键切换并同步前端                                                                             | `core/tray.rs`, `core/controller.rs` / `stores/slices/coreSlice.ts`                                                            | 无破坏性变更                                      |
| `P0-3` | P0     | 内核核心调优与 VPN/Tailscale 静态共存      | 最佳实践默认内置；单一 `BypassEntry` 列表派生 `route-exclude-address` / `fake-ip-filter` / `RuleSource::Guard` 直连规则；仅暴露 4 项参数；联动防泄漏评估 | `core/models/app.rs`, `core/config_engine.rs`, `core/runtime_dns.rs`, `core/leak_protection.rs` / `NetworkSection.tsx`         | `AppSettings` 新增 `#[serde(default)]` 字段       |
| `P0-4` | P0     | 运行时运维能力补齐                         | 补齐 7 个 Controller 运维 API（Proxy/Rule Providers、Unfix、清空 Fake-IP、DNS 查询）与系统代理失配弱提示                                                 | `core/controller.rs`, `commands/mihomo.rs` / `RuleProviderDrawer.tsx`, `Proxies.tsx`, `GroupCard.tsx`                          | 无破坏性变更                                      |
| `P1-1` | P1     | 按规则/进程流量统计与规则创建              | 复用 `traffic_daily_dimension` 表，交付 `rule` 与 `process` 两个维度；选活跃连接进程建规则                                                               | `core/traffic_stats.rs`, `commands/mod.rs` / `Traffic.tsx`, `AddRuleDialog.tsx`                                                | 零 SQLite 表结构变更                              |
| `P1-2` | P1     | 单节点 URI / Base64 / 二维码导入           | 纯函数 `node_parser.rs` 接入 P0-1 统一预览管线；直接粘贴/拖拽/本地二维码解码，零剪贴板插件                                                               | 新增 `core/node_parser.rs`, `core/profile_store.rs` / `AddProfileModal.tsx`                                                    | 落盘为标准 `local` Profile                        |
| `P1-3` | P1     | Linux TUN 与特权服务（Windows 独立里程碑） | Linux 复用既有 UnixStream 协议 + `systemd` + `pkexec`；Windows 作为独立里程碑（SCM + Named Pipe + ACL 服务目录防 LPE）                                   | `core/manager.rs`, `platform/service.rs`, `bin/vanta-service.rs`, `core/core_updater.rs` / `ServiceModeControl.tsx`            | 解除 macOS 平台硬编码限制（先 Linux）             |
| `P1-4` | P1     | 云端备份端到端加密（E2EE）                 | 固定版本二进制信封 `VANTAENC\x01 + salt + nonce + ct`（Argon2id + XChaCha20-Poly1305），作为 backup 存储边界 codec，`.vantaenc` 与 `.json` 共存          | `core/snapshot.rs`, `core/backup/*` / `BackupSection.tsx`, `backup/*`                                                          | 兼容历史明文 `.json` 快照                         |
| `P1-5` | P1     | 流量/到期预警、全局快捷键与 GeoData 导入   | 余量/临期提醒；Rust 侧全局热键；GeoData 本地离线导入（内核验证 + `.prev` 自动还原）                                                                      | `core/scheduler.rs`, `core/geodata.rs` / `GeodataSection.tsx`, `GeneralSection.tsx`                                            | 零 Webview 插件权限增量                           |
| `P2-1` | P2     | Composition 源级链式代理（`dialer-proxy`） | 在 `CompositionSource`（如 `NodesOnly` 落地源）声明前置组，composer 内注入 `dialer-proxy`（复用既有 remap 与环路检测），零节点克隆                       | `core/models/profile.rs`, `core/composer.rs`, `core/policy/mod.rs` / `Profiles.tsx`                                            | `CompositionSource` 新增可选字段，向后兼容        |
| `P2-2` | P2     | 全链路网络诊断台                           | DNS → 规则近似匹配 → 策略链展开（复用前端 `resolveEffectiveRoute` 单一实现）→ 原生 `/proxies/:name/delay?url=<target>` 探测；可选出口 IP/ASN             | 新增 `core/diagnostics.rs`, `commands/mihomo.rs` / 新增 `TargetDiagnosticsDrawer.tsx`, `Connections.tsx`                       | 无破坏性变更                                      |
| `P2-3` | P2     | 远程配置更新 Diff 与一键回滚               | 保留 `<id>.yaml.bak`；基于 raw YAML 的轻量 Diff 摘要；一键回滚上一版（弹窗可选关闭自动更新，无平行暂停状态机）                                           | `core/manager.rs`, `core/profile_store.rs` / `Profiles.tsx`, `ProfileRow.tsx`                                                  | 无破坏性变更                                      |
| `P2-4` | P2     | 开发者效率工具箱                           | 多 Shell 代理环境变量模板；Allow LAN 局域网 IP 枚举与配置二维码                                                                                          | `core/tray.rs`, `commands/mod.rs` / `NetworkSection.tsx`, `DashboardControls.tsx`                                              | 无破坏性变更                                      |

```mermaid
flowchart LR
  subgraph P0["P0 主力短板补齐"]
    P01["P0-1 远程拉取与统一导入"]
    P02["P0-2 托盘快捷切节点"]
    P03["P0-3 内核调优与 VPN 共存"]
    P04["P0-4 运行时运维补齐"]
  end

  subgraph P1["P1 体验与三端完整度"]
    P11["P1-1 规则/进程流量与建规则"]
    P12["P1-2 节点 URI / 二维码"]
    P13["P1-3 Linux TUN 服务"]
    P14["P1-4 备份 E2EE 加密"]
    P15["P1-5 预警 / 热键 / 离线 Geo"]
  end

  subgraph P2["P2 放大 Vanta 差异化"]
    P21["P2-1 Composition 源级链式代理"]
    P22["P2-2 全链路诊断台"]
    P23["P2-3 远程更新 Diff 与回滚"]
    P24["P2-4 开发者工具箱"]
  end

  P01 -->|"复用统一预览管线"| P12
  P01 -->|"刷新验证管线"| P23
  P03 -->|"静态共存与防泄漏协同"| P13
  P04 -->|"GET /dns/query + delay?url="| P22
  P12 -->|"自建落地 NodesOnly 源"| P21
```

### 2.2 明确不做 / 延后边界（Non-Goals）

以下能力经第一性原理评估，投入复杂度与维护代价远大于净收益，**明确不纳入本路线图主线**：

- **系统代理后台强制守护**：OS 层无法区分“系统切换网络清空”与“用户在系统设置中手动关闭”，后台自动重放会与用户手关及其他 VPN 客户端冲突并破坏所有权模型；改为 P0-4 被动失配弱提示，彻底解决应使用 TUN。
- **GeoData 自定义镜像源与多档信任模型**：Vanta 的 GeoData 本就在核心连上代理后经 `127.0.0.1:<mixed_port>` 下载；上游为滚动 `latest` 发布且无 `minisign` 签名，自定义镜像极易产生校验漂移。离线/内网场景用 P1-5 本地文件导入即可干净解决。
- **独立探测子进程 + 内置流媒体/AI 解锁规则库**：为绕过 Mihomo Controller 限制另起一套子进程生命周期管理与易失效的第三方检测规则，偏离桌面客户端核心定位；保留 P2-2 中针对当前出口的出口 IP 与本地 `ASN.mmdb` 查询。
- **基于 Wi-Fi SSID / 定位权限自动切换 TUN 或 Profile 组合**：多数场景的本质是静态共存路由未配置好（由 P0-3 根治）；读取 SSID 在 macOS / Windows 11 24H2 均涉及定位权限弹窗，动态启停 TUN 还会中断全机连接。如后续确有刚需，仅考虑无权限依赖的网关/CIDR 切 `mode`。
- **Linux `setcap` 免服务回退与 Windows UWP 回环豁免**：给用户自有二进制授 `cap_net_admin` 等价于把特权交给该用户的任意代码（可替换文件后执行），直接违反 §1.2 的 root 防护不变量，永久排除；UWP 回环豁免与 TUN/服务补齐无关且 Win11 场景弱化，延后至独立小工具评估。

---

## 3. P0 详细设计：补齐主力使用短板

### P0-1 远程拉取增强、`clash://` Deep Link 与统一导入管线

- **现状缺口**：[profile_store.rs](../src-tauri/src/core/profile_store.rs) 中 `fetch_remote_profile`（L366）固定直连且 UA 硬编码为 `clash-verge/v2.0.0 mihomo/1.19`；未注册 `clash://`；远程导入与本地导入链路分散。所有远程拉取入口包括：`import_remote_profile`、`refresh_remote_profile`、`commands/mod.rs` 非激活配置刷新、`manager.rs::refresh_remote_profile_validated`、`scheduler.rs`、`tray.rs`（`snapshot.rs` 仅本地校验，不发起网络拉取）。
- **数据模型**：`src-tauri/src/core/models/profile.rs` 的 `ProfileMeta` 仅新增一个字段（`#[serde(default)]`）：
  - `fetch_mode: ProfileFetchMode`（`"direct" | "proxy" | "auto"`，默认 `"auto"`）。
  - **不新增 `user_agent` 字段**：`ProfileMeta.headers` 已存在且 `validate_profile_headers` 已允许 `User-Agent`（reqwest 的请求头会覆盖 client 默认 UA）。UI 提供一个 UA 输入框，写入 `headers["User-Agent"]`；缺省时回落内置默认 UA。跨源重定向剥离自定义头后 UA 回落默认值，行为正确。
  - 同步更新所有 `ProfileMeta` 构造点、TS 类型与反序列化单测；`SnapshotProfile` 不携带 `fetch_mode`（属本机网络环境偏好），快照恢复回落默认值。
- **远程拉取逻辑**：
  - `direct`：强制直连；`proxy`：走 `http://127.0.0.1:{mixed_port}`，核心未运行时明确报错（不静默回退直连）。
  - `auto`：核心运行时**优先走本地混合端口**，失败再回落直连一次（Vanta 目标用户默认经代理可达）；核心未运行时直接走直连。回退判定为 reqwest 连接类错误 `err.is_connect() || err.is_timeout()`，或经本地代理返回 502/503/504（典型为当前节点失效）；整个 auto 流程最多直连重试一次。其他 HTTP 状态码（如 403/404）与 TLS 证书校验失败不重试。
  - 网络拉取阶段不长时间持有 `CoreManager::state_lock`（仅落盘、更新索引与校验重载时加锁）；保留逐跳校验、跨源剥离自定义头、5 跳上限与 16MB 上限。
  - 所有 `reqwest::Error` 格式化前统一调用 `err.without_url()`，防止订阅 URL Token 泄漏至错误提示或日志。
- **统一导入预览管线（供 P0-1 与 P1-2 共用）**：
  - 新增纯函数 `inspect_import_source(input: ImportSource) -> ImportPreview`，`ImportSource` 覆盖 `Text(String)` 与 `Path(String)` 两种来源——Webview 无 fs 权限，拖拽事件只给路径，文件读取与体积上限必须在 Rust 侧完成后再进入同一解析函数。IPC 暴露 `inspect_import_input(text)` 与 `inspect_import_file(path)` 两个薄封装，内部复用同一纯函数。
  - 自动判别输入属于 `remoteUrl`、`clashYaml`、`nodeList`（P1-2 接入）或 `invalid`，返回脱敏摘要（域名/节点数/协议分布，不暴露凭据与完整 Token）。判别顺序固定：先试 YAML（根 mapping 且含 `proxies`/`proxy-groups`/`rules`）→ 再试整体 Base64 节点列表 → 再试 URI 行，避免 Base64 误吞 YAML。
  - 粘贴、拖拽、Deep Link（以及 P1-2 二维码）全部喂入同一个 `AddProfileModal` 确认视图，**绝不静默导入或激活**。
- **Deep Link**：
  - 引入 `tauri-plugin-deep-link`，并按平台条件引入 `tauri-plugin-single-instance`（仅 Windows/Linux 需要；macOS 天然单实例，走 `on_open_url`），在 `tauri.conf.json` 与 macOS `CFBundleURLTypes` 声明 `clash://`。
  - 解析 `clash://install-config?url=<encoded>&name=<optional>`，复用 `validate_remote_url`（仅 `http`/`https`）。
  - **单槽单拉取**：Rust 侧只维护一个 `Mutex<Option<PendingDeepLink>>`，`take_pending_deep_link()` 取走即清空（去重与限频天然成立）；事件 `deep-link-import` **不携带 payload**，仅作“有新的，来取”的唤醒信号。前端 `App.tsx` 挂载时调用一次 `take_pending_deep_link`，事件回调也调用同一函数，冷启动与热运行共用一条代码路径。
  - 不静默抢占其他 Clash 客户端的默认 `clash://` 注册，文档说明默认处理者切换方式。

### P0-2 托盘菜单快速切节点

- **现状缺口**：[tray.rs](../src-tauri/src/core/tray.rs) 尚未支持直接切换节点；且存在 macOS `muda` 原生 `NSMenu`（`build_macos_native_menu` / `attach_macos_native_menu`）与非 macOS Tauri 菜单（`build_tray_menu`）两套实现，需双路径覆盖。既有 `TrayViewState` + `TrayMenuSnapshot` + `apply_tray_menu_snapshot` 已具备快照与变更判定。
- **设计方案**：
  - **不新增第三份缓存**：扩展 `TrayMenuSnapshot`（增加主入口组与收藏组摘要），由既有 `sync_tray_menu` / 刷新节拍在有变化时拉取一次 `controller::fetch_proxies` 结果；不在 `fetch_proxies` 的高频路径（切换/测速）里挂钩子。
  - 仅展示主入口 `Selector` 组与用户收藏组（`AppSettings.pinned_tray_groups: Vec<String>`，上限 3 组，走 §6.1 全链路），避免菜单过长。
  - 每个策略组作为带子菜单项（如 `PROXY · HK-01 42ms`），子项展示成员与缓存延迟、当前选中打勾；核心未运行时禁用。
  - 子项使用位置索引 ID（`tray-group-{g}-node-{n}`），下标直接指向同一份快照，**不额外维护内存索引映射表**；点击调用 `controller::select_proxy`，随后复用现有 `tray-action` 事件发送 `proxy-selected`，前端收到后刷新 `groups`。
  - 仅在托盘快照变化时重建对应菜单项，不在高频网速 tick 重建；macOS 遵守现有 click-overlay 生命周期，不在菜单 tracking 期间重建。

### P0-3 内核核心调优、Fake-IP 例外与 VPN/Tailscale 静态共存

- **现状缺口**：[config_engine.rs](../src-tauri/src/core/config_engine.rs) 中 TUN `stack: mixed`、`strict-route: true` 硬编码（L195/L198）；未提供 `fake-ip-filter`、`route-exclude-address` 及 VPN 共存预设；`controller.rs` 的 `DEFAULT_DELAY_URL` 硬编码。
- **精简参数策略（默认值内置，只暴露必要项）**：
  - **内置安全默认（不加 UI 开关与 `AppSettings` 冗余字段）**：合成期若 Profile 未显式声明，默认写入 `tcp-concurrent: true`、`unified-delay: true`、`profile.store-selected: true`、`profile.store-fake-ip: true`。
  - **暴露到 `AppSettings`（仅 4 项，全部 `#[serde(default)]` 并走 §6.1 全链路）**：
    - `tun_stack: String`（`mixed` / `system` / `gvisor`，默认 `mixed`）。
    - `tun_strict_route: bool`（默认 `true`）。
    - `bypass_entries: Vec<BypassEntry>`（typed：`Cidr(String)` | `DomainSuffix(String)`，上限 64 条；CIDR 逐条校验、域名后缀规范化）。**这是“绕过代理直连”的唯一用户输入**。
    - `delay_test_url: String`（默认 `https://www.gstatic.com/generate_204`，HTTPS 校验）。默认值只定义一处，`controller.rs`、托盘测速、P0-4 与 P2-2 全部读同一来源，消除双源。
- **合成顺序与规则复用**：
  - `bypass_entries` 在 `config_engine::merge_config_yaml_with_plan` 内（`harden_tun_dns` 之后、`geodata::strip_missing_geodata_references` **之前**）一次性派生到三处：
    1. `tun.route-exclude-address`：所有 `Cidr` 条目；
    2. `dns.fake-ip-filter`：`DomainSuffix` 条目转 `+.suffix` 后与 Profile 原有条目去重合并（不覆盖原有条目）；误填 `geosite:` 等会在冷启动阶段被 `geodata.rs:171` 正确剥离而不致 `mihomo -t` 失败；非 TUN 且 Profile 无 `dns` 块时不强行启用 `dns`；
    3. `RuleSource::Guard` 直连规则：`IP-CIDR,<cidr>,DIRECT,no-resolve` 与 `DOMAIN-SUFFIX,<suffix>,DIRECT`，排在防泄漏规则之后、用户自定义与 Profile 规则之前，且永不越过 `MATCH`。**不新增 `RuleSource` 变体**（`Guard` 已是现有第 4 个变体），避免扩散至 `effective_config.rs` / `rule_test.rs` / `RuntimeRules.tsx`。
  - 所有变更经 `mihomo -t` 校验后原子替换热重载，失败回滚并提示。
- **VPN / Tailscale 一键共存预设（纯函数，仅向 `bypass_entries` 追加条目）**：
  - **Tailscale**：追加 `100.64.0.0/10`、`fd7a:115c:a1e0::/48` 与 `+.ts.net`。
  - **局域网 / RFC1918**：可选追加 `192.168.0.0/16`、`10.0.0.0/8`、`172.16.0.0/12` 与 `+.local`、`+.lan`。
  - **企业内网域名**：用户输入后缀（如 `corp.internal`），追加为 `DomainSuffix` 条目。
  - 预设与手动编辑共用同一列表，天然不存在“加了直连规则但漏了 fake-ip-filter”的半配置状态；按 §6.7 Spike 验证各平台对 `route-exclude-address` / `strict-route` 的支持度，不支持的平台隐藏或禁用并说明。
- **防泄漏联动与 UI**：
  - 统一复用 `runtime_dns.rs` 与 `effective_config.rs` 现有的 `tun.stack` / `tun.strict-route` 解析逻辑，扩展 `RuntimeDnsConfig` 增加 `tun_strict_route` 与 `tun_route_exclude_address`；防泄漏开启但用户关闭 `strict-route` 或存在排除网段时，`leak_protection.rs` 只读同一份 `bypass_entries` 如实降级并在 UI 标明原因（同步 `LeakProtectionCheckId` 与双语文案）。
  - 在 `NetworkSection.tsx` 增加「TUN 与内核高级参数」抽屉（复用 `RightDrawer` + `SettingsRow`）。因 `src/components/settings/settingsSearch.ts` 基于已挂载 DOM 文本过滤，抽屉入口行描述须包含关键检索词（`Fake-IP` / `Tailscale` / `strict-route` / `stack`）。

### P0-4 运行时运维能力补齐

- **Controller API 扩展**（`src-tauri/src/core/controller.rs` + `src-tauri/src/commands/mihomo.rs`，复用 `path_url` 编码、bearer 认证与异步 `reqwest::Client`）。以下路由均已在打包内核 v1.19.35 中确认存在，仍需为 `DELETE /proxies/:name` 对 url-test / fallback 的 unfix 语义补契约测试：

| 方法与路由                                 | 能力                                             | 对应 IPC 命令                       | 备注                                                                                      |
| :----------------------------------------- | :----------------------------------------------- | :---------------------------------- | :---------------------------------------------------------------------------------------- |
| `GET /providers/proxies`                   | 查询所有代理集合（节点数、流量、更新时间、类型） | `get_mihomo_proxy_providers`        | 汇总视图模型需 `camelCase` + TS 类型                                                      |
| `PUT /providers/proxies/:name`             | 手动刷新指定代理集合                             | `update_mihomo_proxy_provider`      | 独立超时，失败回传核心错误                                                                |
| `GET /providers/proxies/:name/healthcheck` | 触发指定代理集合健康检查                         | `healthcheck_mihomo_proxy_provider` | 透传 `?url=&timeout=`，异步客户端设较长超时（30s）且无锁 `await`（勿用 `spawn_blocking`） |
| `PUT /providers/rules/:name`               | 手动刷新指定规则集合                             | `update_mihomo_rule_provider`       | 仅非 `Inline` 提供者可用                                                                  |
| `DELETE /proxies/:name`                    | 取消 URLTest / Fallback 手动固定（Unfix）        | `unfix_mihomo_proxy_group`          | 路由为 `DELETE /proxies/:name`（打包内核 `route.unfixedProxy`）                           |
| `POST /cache/fakeip/flush`                 | 清空 Fake-IP 映射缓存                            | `flush_mihomo_fakeip_cache`         | 核心未运行时返回本地化错误                                                                |
| `GET /dns/query?name=&type=`               | 经内核执行 DNS 解析诊断                          | `query_mihomo_dns`                  | Fake-IP 模式下 UI 标注答案性质                                                            |

- **系统代理状态一致性（被动提示，不做后台强制守护）**：
  - 保持 `SystemProxyManager` 现有单向所有权模型不变。
  - 当 `settings.system_proxy == true` 且核心运行，但按需状态刷新（`status()` 经 `probe_os()` 读取 `ObservedSystemProxy`）发现 OS 代理已失效或指向外部端口时，在 Dashboard 与托盘展示轻量弱提示（「系统代理已变更，点击恢复」），由用户一键显式重新应用，零后台事件循环、零冲突风险。
- **前端接入**：`RuleProviderDrawer.tsx` 增加「立即更新」（`Inline` 禁用）；`Proxies.tsx` 增加代理集合摘要与刷新/测速；`GroupCard.tsx` 在 `group.fixed` 非空时提供「恢复自动」；`NetworkSection.tsx` / `DnsProtectionSection.tsx` 增加「清空 Fake-IP 缓存」。

---

## 4. P1 详细设计：强化桌面体验与三端一致性

### P1-1 按规则/进程维度的流量统计与分流规则创建

- **存储零迁移**：复用 `src-tauri/src/core/traffic_stats.rs` 现有表 `traffic_daily_dimension (day, dimension, key, upload, download)`，扩展 `load_dimension_rows`、`TrafficStats`、TS 类型与 `Traffic.tsx`：
  - **先落 `"rule"` 维度**（价值最高：看清哪条规则耗流量）：取 `rule` + `rulePayload` 组合键（如 `DOMAIN-SUFFIX,google.com` 或 `MATCH`）。
  - **`"process"` 维度（已与 `"rule"` 维度一并交付）**：取 `metadata.process`（空时回退 `process_path`，缺失归入稳定键 `"未知"`，展示层经 `localized_unknown` 本地化），与 `"rule"` 共用同一套 collector/UI/本地化/基数控制面。
  - **基数控制**：在 `CollectorCore` 内存中维护**每维度每日**已见键集合（上限 200），超限归并至固定哨兵键 `__other__`（展示层本地化）并截断超长键。键集合以 `(day, dimension)` 为作用域，跨日自然重置；不做启动 SQLite 预热（无正确性价值）。
- **统计口径透明**：`CollectorCore::ingest` 仅对上一轮已存在的连接计算差值，短连接计入 `traffic_daily_total` 但不进入维度表；UI 明确标注“活跃长连接口径”并展示「未归因差额」（总量 − 已归因之和）。
- **按 App 建规则**：新增 `list_running_apps` IPC，**只从活跃连接元数据**提取进程列表（去重、普通文件校验与结果上限），不做 `/Applications` 文件系统扫描（避免路径枚举/权限/超时与符号链接边缘代码）；`AddRuleDialog.tsx` 增加「从应用选取」；当 `findProcessMode === "off"` 时提示并支持 `openSettingsSection("find-process-mode")` 一键跳转。

### P1-2 单节点 URI / Base64 节点列表与二维码导入

- **后端纯解析模块**：新增 `src-tauri/src/core/node_parser.rs`（纯函数、无网络 IO、完整单测）：
  - 支持 `ss://`（SIP002 & Legacy）、`vmess://`、`vless://`（含 Reality / XTLS / WS / gRPC）、`trojan://`、`hysteria2://`（含 `hy2://`）、`tuic://`，支持单/多行 URI 及整体 Base64 编码节点列表。
  - 输入限制：体积 ≤ 1MB、节点数 ≤ 500；畸形或未知关键参数返回本地化错误；协议字段使用**白名单映射**，不透传未知参数；通过 `serde_yaml_ng` 结构化生成最小合法 Clash YAML（默认 `PROXY` Selector + `MATCH,PROXY`），杜绝字符串拼接注入；节点凭据不入日志。
  - 复用 P0-1 的 `inspect_import_source` 输出预览摘要（含 Base64/YAML 判别顺序），用户确认后经 `validate_candidate_yaml`（`mihomo -t`）验证，保存为 `type: "local"` Profile。远程订阅拉取（P0-1）仍严格要求标准 Clash YAML。
- **前端交互（零剪贴板插件）**：
  - 统一在 `AddProfileModal.tsx` 中支持直接粘贴（`onPaste` 自动触发 `inspect_import_input`，**无需引入 `tauri-plugin-clipboard-manager`**）、Tauri 文件拖拽 / `dialog` 选文件（路径经 `inspect_import_file` 由 Rust 读取），以及本地二维码图片解码（引入前端轻量库 `jsqr`，纯本地解码，CSP `img-src data:` 已支持）。

### P1-3 Linux TUN 与特权服务（Windows 独立里程碑）

- **统一协议与拆分**：解除 [manager.rs](../src-tauri/src/core/manager.rs) L932 的 `tun_supported: cfg!(target_os = "macos")` 硬编码，改为运行时能力探测；按平台拆分为两个里程碑：**Linux 优先**（复用现有 UnixStream 协议，成本低），**Windows 独立里程碑**（Named Pipe + SCM 是全新传输与宿主实现）。
- **协议版本**：`SERVICE_PROTOCOL_VERSION` 保持 macOS 现有值不变（`protocol_compatible` 是精确相等，全局 bump 会强制所有 macOS 用户重装服务）；按平台分别探测与校验协议版本。
- **Linux 实现**：
  - 生成 `systemd` 系统服务单元，复用现有 Unix Domain Socket + JSON 协议与权限约束（root 只写目录、SHA-256 校验），通过 `pkexec` 提权安装/卸载；不引入 `zbus`（照搬 macOS 的 shell + `launchctl` 模式，用 `systemctl` 即可）。
  - **不做 `setcap` 免服务回退**（见 §2.2）：用户自有二进制持有 `cap_net_admin` 可被同用户任意代码替换执行，违反 root 防护不变量。
- **Windows 里程碑**：
  - 使用 SCM 注册 `vanta-service`，IPC 使用受严格 ACL 保护的 Named Pipe（仅允许当前用户与 Administrators）。
  - **防 LPE 隔离约束**：`%APPDATA%`（`<appData>/bin/`）为普通用户可写目录，`LocalSystem` 服务**严禁**从中加载 `mihomo.exe` 或 `wintun.dll`。效仿 macOS 的 `/Library/Application Support/Vanta/bin/` 模型：安装与自更新时将 `mihomo.exe` 与 `wintun.dll` 同步部署至管理员/SYSTEM 只写目录（如 `%ProgramData%\Vanta\bin\`），服务启动前校验目录/文件 ACL 与 SHA-256；`core_updater.rs` 的 `service_core_promoter` / `service_core_rollback` 同步管理两个文件的受信任副本。
  - `windows-sys` 仅置于 `[target.'cfg(windows)'.dependencies]`，避免影响 macOS/Linux 的 `cargo check --release --all-targets`。
  - UWP 回环豁免（`CheckNetIsolation`）移出本项（见 §2.2），如需再作为独立小工具评估。

### P1-4 云端备份客户端端到端加密（E2EE）

- **现状缺口**：备份快照（`SnapshotPayload`）包含订阅 URL Token、自定义请求头与节点凭据，目前明文上传至云端渠道。
- **极简固定版本二进制信封（零 JSON 头、零参数 DoS）**：
  - 依赖 `argon2` + `chacha20poly1305`（`XChaCha20Poly1305`）+ `zeroize` + 已有 `flate2`。
  - 布局：`VANTAENC`（8B 魔数）+ `0x01`（1B 版本号）+ `salt`（16B）+ `nonce`（24B）+ `ciphertext`（含 16B Poly1305 tag）。
  - 版本 `0x01` 固定算法参数：`Argon2id`（如 `m=64MiB, t=3, p=1`，按 §6.7 Spike 校准）+ `XChaCha20-Poly1305`，加密前对 JSON 做 `flate2` gzip 压缩（解压时严格限流 ≤ `MAX_PLAINTEXT_BYTES` 64MB，防解压炸弹）。攻击者无法注入任意 KDF 参数，未来升级算法直接递增版本字节 `0x02`，编解码实现 < 60 行。**Argon2id 与加解密必须在 `spawn_blocking` 中执行**，避免阻塞 tokio worker。
  - **存储边界 codec**：加密只存在于 backup 读写字节处的两个纯函数 `encode_snapshot_bytes` / `decode_snapshot_bytes`，各渠道（webdav / s3 / gdrive / folder）不感知加密；`RemoteSnapshotInfo.encrypted` 仅由文件名后缀推断。
  - 口令来源收敛到 service 层**单一解析函数**（命令传入 or 后台任务从 Keychain 读取），不向各渠道命令扩散 `passphrase` 参数。
  - 错误语义诚实对齐密码学：AEAD 校验失败无法区分“口令错误”与“密文被篡改”，统一返回“口令错误或备份文件已损坏”；仅非魔数头/长度不足返回“格式无效”。
- **文件命名、Keychain 与安全边界**：
  - 加密快照命名 `vanta-backup_*_<rev>.vantaenc`，`parse_snapshot_file_name` 同时兼容 `.json`（历史明文）与 `.vantaenc` 并在 `RemoteSnapshotInfo` 暴露 `encrypted: bool`——列表不下载即可显示加密徽章，留存策略无缝兼容。
  - 启用 E2EE 后，恢复预览/恢复默认拒绝明文 `.json`（抗降级）；兼容明文快照的开关放在备份设置页（默认关闭），不在每次恢复弹窗重复出现。
  - 主口令使用独立 OS Keychain 槽位（不复用渠道凭据）；同时启用 E2EE 与后台自动备份（`scheduler.rs`）时须缓存口令于 Keychain，若后台取不到口令则中止上传并告警，**绝不静默降级为明文**。
  - 本机恢复前写入的 `local-backup_*.json`（`0600` 权限）**保持明文**，确保 `RestoreJournal` 崩溃自动回滚无须口令。
  - 修改主口令只影响后续新快照，UI 明确提示历史快照仍需旧口令。

### P1-5 流量/到期预警、全局快捷键与 GeoData 本地导入

- **订阅流量与到期预警**：
  - `scheduler.rs` 刷新远程配置后检查 `used_bytes / total_bytes ≥ 90%` 或 `expire_at ≤ 3 天`。
  - 去重状态存独立 `alert-state.json`（不入备份快照），键 `(profile_id, alert_kind, cycle_key)`。
  - 集成 `tauri-plugin-notification`，由 Rust 侧直接发送系统通知（不向 Webview 暴露通知权限；权限被拒降级应用内弱提示）。
- **全局快捷键**：
  - 集成 `tauri-plugin-global-shortcut`，注册/注销与退出清理全部收口在 Rust 侧管理（默认全部未绑定，支持「开关系统代理」「开关 TUN」「切换模式」「显示/隐藏主窗口」；注册冲突不回滚设置但标注未生效；退出时统一注销）。
- **GeoData 离线本地导入**：
  - `GeodataSection.tsx` 增加「从本地文件导入」入口（新增 `import_local_geodata` IPC），支持手动导入 `geoip.metadb` / `geosite.dat` / `ASN.mmdb`：仅做文件名白名单、体积上限与非空校验，**不手写二进制格式解析器**；写入临时文件 → 保留现有文件为 `.prev` → 原子替换 → 触发内核重载，由内核作为验证器；重载/校验失败自动还原 `.prev` 并报错（与 `core_updater` 的 `.prev` 模式一致）。

---

## 5. P2 详细设计：放大 Vanta 基因的差异化能力

### P2-1 Composition 源级链式代理（`dialer-proxy`）

- **第一性原理设计**：在 Mihomo 中 `dialer-proxy` 是节点/源的传输属性，且 Vanta 已有独特的**多配置合成（`ProfileComposition` + `CompositionSourceMode::NodesOnly`）**。用户高频场景正是「把自建/家宽落地 Profile（`NodesOnly`）通过机场中转组转发」。直接把 `dialer-proxy` 挂在 `CompositionSource` 上，彻底消除“Policy 级节点克隆、引用重写、托盘/流量隐藏、双倍 provider”的全部复杂度。
- **数据模型**：在 [profile.rs](../src-tauri/src/core/models/profile.rs) 的 `CompositionSource` 新增：
  - `#[serde(default, skip_serializing_if = "Option::is_none")] pub dialer_proxy: Option<GroupTargetRef>`
  - 同步更新 TS `CompositionSource`；因 `ProfileComposition` 已包含在 `SnapshotPayload` 中，该配置天然支持云端备份且向后兼容旧快照/旧 `settings.json`。
- **编译与环路校验（全部留在 composer / policy 内）**：
  - `composer.rs` 保留每个代理节点与 `proxy-provider` 的 `source_profile_id` 归属元信息；在 composer 构建 topology 之后、写输出之前一次性注入 `dialer-proxy`：写入该源所有 `proxies:` 条目（原节点已声明则覆盖并产出提示）与 `proxy-providers.<name>.override.dialer-proxy`（按 §6.7 Spike 验证）。
  - **复用既有重映射**：`composer.rs` L940-955 已统一处理 `proxies` / `proxy-providers.override` / group 的 `dialer-proxy` 改名与冲突消解，注入点放在该 remap 之前即可，`config_engine` 不再新增第二条注入路径。原始 `profiles/<id>.yaml` 字节完全不变。
  - **复用既有环路检测**：`policy/mod.rs::detect_policy_cycles` 已有环路诊断与参数化文案，只需把 `dialer-proxy` 边纳入同一张图；前置组失效时输出结构化 `Diagnostic` 而不阻断内核启动。
  - **天然收益**：零派生节点名污染、零全图重写、所有测速直接反映「中转 + 落地」真实延迟。

### P2-2 全链路网络诊断台（End-to-End Diagnostics）

- **目标**：输入域名/IP（或从 `Connections` / `Logs` 一键带入），一站式定位「DNS / 规则 / 策略链 / 出口连通」。
- **四段极简流水线**（新增 `src-tauri/src/core/diagnostics.rs`，完全复用既有与 P0-4 能力，无自建探测 HTTP 客户端）：
  1. **DNS 阶段**：调用 `controller::query_mihomo_dns` 展示解析结果、耗时与答案性质（明确区分 Fake-IP 与真实解析）。
  2. **规则匹配阶段**：调用 `rule_test.rs` 输出命中规则、行号与来源，并显式标注 `approximate` / `skippedUnsupported`（本地近似语义）。
  3. **策略路由阶段**：**策略链展开只保留一份实现**——复用前端既有 `src/lib/proxyGroupGraph.ts::resolveEffectiveRoute`（groups 数据已在前端，零额外 IPC），Rust 侧不再复写展开逻辑；诊断命令只返回 DNS / 规则 / 出口探测三段结构化结果。
  4. **连通与出口阶段**：
     - 直接调用 Mihomo 原生 `GET /proxies/:name/delay?url=https://<target>&timeout=5000` 对**已展开的最终出口节点**做端到端目标可达性与耗时探测——**天然指定任意出口节点、不污染 `Connections` 列表、无需临时子进程或自建代理客户端**。
     - 可选按需探测当前出口公网 IP：使用明确记录的固定 echo 端点、**默认不执行、用户显式触发**，并在 UI 说明会发起外部请求；ASN/归属地优先通过本地 `ASN.mmdb`（GeoData 已有，需补 `maxminddb` 依赖，见 §6.4）查询，纯本地、不发第三方商业查询。
- **UI**：新建 `TargetDiagnosticsDrawer.tsx`（不改动现有 `DiagnosticsDrawer.tsx` 的“孤儿组 + 规则分布”心智模型）；在 `Proxies` / `Rules` / `ConnectionDetailDrawer` 提供「诊断此目标」入口。

### P2-3 远程配置更新 Diff 与一键回滚

- **实现位置**：扩展 `CoreManager::refresh_remote_profile_validated`（[manager.rs](../src-tauri/src/core/manager.rs#L1631)，语法/校验失败时已有自动回滚与 `profile-refresh-blocked`）：
  - 更新覆盖前原子保存上一版为 `<id>.yaml.bak`（与 `overrides.json.bak` 习惯一致，天然避开 `snapshot.rs:523` 等 `.yaml` 后缀扫描，且显式排除出 `validate_profile_id` 与备份快照）。
  - **Diff 基于 raw YAML**（复用 `count_yaml_entities` 思路解析新旧节点/组名与规则数），不重跑 compose + config_engine；生成轻量 `ProfileDiffSummary`（`addedNodes`、`removedNodes`、`addedGroups`、`removedGroups`、`ruleCountDelta`），通过 `profile-diff` 事件在前端展示轻量 Toast 摘要（节点骤降 > 50% 使用 warning 样式提示，不默认阻断正常更新）。不做 `impactedPolicyIds`（需策略编译映射，价值低）。
  - 在 `ProfileRow` 提供「恢复上一版」（仅存在 `.yaml.bak` 时显示）：经 `mihomo -t` 验证后原子回滚 YAML 与元数据；确认弹窗提供勾选框「同时关闭该配置的自动更新」（复用既有定时更新开关，**不另造平行 `auto_refresh_paused` 状态机**）。

### P2-4 开发者效率工具箱（Dev Ergonomics）

- **多 Shell 代理命令模板**：扩展托盘与主界面的「复制终端代理命令」，提供 `zsh/bash`、`fish`、`PowerShell`、`git`、`npm/pnpm`、`curl` 模板一键切换，端口与 `allow-lan` 实时联动。
- **Allow LAN 局域网协作面板**：新增 `list_lan_addresses` IPC 枚举非回环 IPv4 地址（补 `if-addrs` 依赖；过滤 `utun` / `awdl` / `llw` / `bridge` 等虚拟网卡），开启 `Allow LAN` 时展示地址、端口与移动端配置二维码（前端引入 `qrcode`，CSP `img-src data:` 已支持）。二维码**仅含代理主机与端口，绝不包含 controller secret**；保留无认证端口风险提示与 macOS 防火墙授权提示。

---

## 6. 跨模块工程规范、依赖与验收标准

### 6.1 持久化、设置链路与向后兼容

- 所有写入 `settings.json`、`profiles.json`、`overrides.json` 的新增字段均须带 `#[serde(default)]` 与安全默认值；重命名保留 `#[serde(alias = "...")]` 并补反序列化单测。
- 枚举/数值边界须同时在 `SettingsPatch::validate` 与 `AppSettings::sanitized` 校验兜底。
- **设置项全链路核对清单**：
  1. `AppSettings`（`serde(default)`）与 `AppSettingsView`（`models/app.rs`）
  2. `SettingsPatch` + `validate()` + `sanitized()`
  3. TS `AppSettings` / `AppSettingsPatch`（`src/types/vanta.ts`）
  4. 设置页组件与 `src/components/settings/settingsSearch.ts`（抽屉内设置需在入口行标题/描述保留检索词）
  5. 前后端 `zh-CN` / `en-US` 双语 key（通过 `i18n.rs` missing/unused 守卫测试）
  6. 历史配置反序列化单测

### 6.2 安全与隐私底线

- 所有外部触发导入（Deep Link、粘贴、拖拽、二维码）均经统一预览管线并由用户确认，严禁静默覆盖或激活。
- `effective_config.rs` / 日志 / 诊断报告 / `reqwest` 错误（`without_url()`）持续对 `secret`、节点凭据、订阅 Token 与备份口令脱敏。
- Windows / Linux 特权服务二进制与驱动须隔离于管理员/root 只写目录并校验 ACL/哈希，禁止从用户可写目录加载；禁止对用户自有二进制授 `cap_net_admin`。
- E2EE 启用后默认拒绝明文快照降级；固定版本二进制信封杜绝外部 KDF 参数 DoS；gzip 解压严格限制最大输出字节数；Argon2id 在阻塞线程池执行。
- 诊断探测仅用户主动触发，不发送用户凭据，UI 明确告知外部探测边界。

### 6.3 分阶段验收门禁

1. **前置准备**：运行 `pnpm fetch:mihomo`（CI 使用 `.github/actions/prepare-mihomo`）。
2. **前端检查**：`pnpm build` 与 `pnpm test` 零错误。
3. **后端检查**：`RUSTFLAGS="-D warnings" cargo check --release --all-targets --manifest-path src-tauri/Cargo.toml` 与 `cargo test --manifest-path src-tauri/Cargo.toml` 零错误零警告（涉及数据平面改动加 `REQUIRE_MIHOMO_TESTS=1`）。新增平台专属依赖必须放进 `[target.'cfg(...)'.dependencies]`，保证跨平台 `--all-targets` 通过。
4. **格式化与双语**：`pnpm format:check` 零差异；前后端双语 key 与占位符完全对称。
5. **依赖与权限**：新增依赖与 `capabilities` 变更登记在 §6.4，并保证 `src/services/tauri.ts` 纯浏览器降级完好。

### 6.4 新增依赖、插件与权限清单（极简最小权限）

| 特性                | Rust crate / Tauri 插件                                                                        | 前端依赖           | `capabilities/default.json` 增量                     |
| :------------------ | :--------------------------------------------------------------------------------------------- | :----------------- | :--------------------------------------------------- |
| P0-1 Deep Link      | `tauri-plugin-deep-link`；`tauri-plugin-single-instance`（仅 `cfg(not(target_os = "macos"))`） | —                  | —（Rust 侧解析并推送事件，按 Tauri 2.12.x 文档核对） |
| P1-2 节点二维码     | —                                                                                              | `jsqr`（本地解码） | —（无需剪贴板插件）                                  |
| P1-3 Linux 服务     | 无（`systemd` + `pkexec` + 现有 UnixStream 协议）                                              | —                  | —                                                    |
| P1-3 Windows 里程碑 | `windows-sys`（`[target.'cfg(windows)'.dependencies]`，SCM / Named Pipe）                      | —                  | —                                                    |
| P1-4 备份 E2EE      | `argon2`, `chacha20poly1305`, `zeroize`（复用已有 `flate2`）                                   | —                  | —                                                    |
| P1-5 预警/热键      | `tauri-plugin-notification`, `tauri-plugin-global-shortcut`                                    | —                  | —（全收口 Rust 侧，不向 Webview 暴露插件权限）       |
| P2-2 出口 ASN 查询  | `maxminddb`（读取本地 `ASN.mmdb`）                                                             | —                  | —                                                    |
| P2-4 二维码 / LAN   | `if-addrs`（枚举非回环 IPv4）                                                                  | `qrcode`           | —                                                    |

> CSP 无需放宽（现有 `img-src 'self' data:` 已支持二维码）；全路线图**零新增 Webview 高危插件权限**、**零位置权限申请**。

### 6.5 新增 IPC 命令与事件契约

| 特性 | 命令（`snake_case`）                                                                                                                                                                                          | 事件（`kebab-case`）                               | 说明                                               |
| :--- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------- | -------------------------------------------------- |
| P0-1 | 复用现有导入/刷新命令扩展 `fetchMode`（UA 走既有 `headers`）；新增 `inspect_import_input`、`inspect_import_file`、`take_pending_deep_link`                                                                    | `deep-link-import`（无 payload 唤醒信号）          | 统一导入预览 + 单槽拉取                            |
| P0-2 | 复用 `select_mihomo_proxy` / 现有设置命令                                                                                                                                                                     | `tray-action`（新增 action `proxy-selected`）      | 不新增事件                                         |
| P0-4 | `get_mihomo_proxy_providers`、`update_mihomo_proxy_provider`、`healthcheck_mihomo_proxy_provider`、`update_mihomo_rule_provider`、`unfix_mihomo_proxy_group`、`flush_mihomo_fakeip_cache`、`query_mihomo_dns` | —                                                  | 异步超时控制与本地化错误                           |
| P1-1 | `list_running_apps`                                                                                                                                                                                           | —                                                  | 仅活跃连接进程，普通文件校验与结果上限             |
| P1-2 | `import_nodes_as_profile`（预览复用 `inspect_import_input`）                                                                                                                                                  | —                                                  | `mihomo -t` 校验后落盘本地配置                     |
| P1-4 | 备份上传 / 预览 / 恢复命令增加可选口令参数（service 层统一解析）                                                                                                                                              | —                                                  | 浏览器降级忽略口令参数                             |
| P1-5 | `import_local_geodata`                                                                                                                                                                                        | —                                                  | 文件名白名单、体积与非空校验                       |
| P2-2 | `run_network_diagnostics`                                                                                                                                                                                     | —                                                  | 返回 DNS / 规则 / 出口三段结果（策略链由前端展开） |
| P2-3 | `rollback_profile_to_previous`                                                                                                                                                                                | `profile-diff`（另复用 `profile-refresh-blocked`） | 载荷为 `ProfileDiffSummary`                        |
| P2-4 | `list_lan_addresses`                                                                                                                                                                                          | —                                                  | 过滤虚拟网卡后的非回环 IPv4 列表                   |

### 6.6 功能级测试与验收要点

- **P0-1**：`fetch_mode` 反序列化兼容；`auto` 优先代理、仅连接类错误且未收到响应字节时回落直连、HTTP/证书错误不重试；`reqwest` 错误无 URL Token；`inspect_import_source` 文本/路径与 YAML→Base64→URI 判别顺序；Deep Link 单槽取走即清空 + 冷启动/事件共用同一拉取路径。
- **P0-2**：托盘快照不变不重建菜单；点击切换触发 `tray-action` 同步前端；`pinned_tray_groups` 上限 3；不新增独立托盘缓存。
- **P0-3**：内置默认值（4 项）不覆盖 Profile 显式值；`bypass_entries` 单列表派生三处且经 `geodata` 剥离单测（含 `geosite:` 冷启动）；共存规则归入 `RuleSource::Guard`；`delay_test_url` 单源；`leak_protection` 降级判定单测。
- **P0-4**：Controller 路由与编码单测（含 `DELETE /proxies/:name` unfix 契约测试）；异步 healthcheck 超时；OS 代理失配时仅提示不静默覆盖。
- **P1-1**：`rule` 与 `process` 两个维度均已落库（`load_dimension_rows` 解析）；每维度每日键集合上限、跨日重置；未归因差额展示；`list_running_apps` 仅活跃连接进程与路径校验。
- **P1-2**：`node_parser` 全协议/Base64/畸形/超限输入单测；字段白名单不透传；YAML 生成与 `mihomo -t` 校验；预览确认流。
- **P1-3**：按平台协议版本探测（不改 macOS 版本常量）；`tun_supported` 动态探测；Linux systemd + UnixStream 协议回归；Windows `%ProgramData%\Vanta\bin\` ACL/SHA-256 校验与 `mihomo.exe` + `wintun.dll` 同步推广/回滚。
- **P1-4**：固定版本信封加密/gzip 解压炸弹防护/往返测试；`.json`/`.vantaenc` 双后缀；开启 E2EE 拒绝明文降级；自动备份缺口令不降级明文；本地安全备份保持明文回滚回归；Argon2id 在阻塞线程池执行。
- **P1-5**：预警跨周期去重与通知降级；热键注册冲突与退出注销；离线 GeoData 白名单/体积校验 + 内核验证失败自动还原 `.prev`。
- **P2-1**：`CompositionSource.dialer_proxy` 兼容旧快照/设置；composer 注入并经既有 remap 改名；`detect_policy_cycles` 纳入 dialer-proxy 边；验证零派生节点污染。
- **P2-2**：三段聚合结果模型；`approximate` / Fake-IP 标注；原生 `/proxies/:name/delay?url=` 编码与超时处理；出口 IP 探测显式触发。
- **P2-3**：`.yaml.bak` 排除出目录枚举与快照；raw YAML Diff 与节点骤降告警；回滚验证与可选关闭自动更新。
- **P2-4**：虚拟网卡过滤、二维码不含 `secret`、多 Shell 模板联动端口与 `allow-lan`。

### 6.7 预研（Spike）与 PR 拆分建议

- **Spike（仅保留 4 项真正未知项）**：
  1. 打包内核 `route-exclude-address` / `strict-route` 在 macOS / Windows / Linux 的实际行为（P0-3、P1-3）。
  2. `proxy-providers.<name>.override.dialer-proxy` 在打包内核中的实际行为（P2-1）。
  3. Windows `%ProgramData%\Vanta\bin\` ACL、`wintun.dll` 与 `core_updater` 同步推广/回滚流程（Windows 里程碑）。
  4. `Argon2id` 参数（`m=64MiB, t=3, p=1`）在低端设备上的耗时校准（P1-4）。
- **PR 拆分建议**：P0-1 拆「拉取增强 + `inspect_import_source`」与「Deep Link」；P0-3 拆「参数与默认值」与「bypass 列表 + 共存预设 + 防泄漏联动」；P1-1 的 `rule` 与 `process` 维度已一并交付（不再拆 PR）；P1-3 拆 Linux 与 Windows 两个独立里程碑；P1-4 拆「固定信封编解码」与「UI/Keychain/备份渠道集成」；P2-1 拆「模型/环路校验」与「composer 注入 + UI」。
