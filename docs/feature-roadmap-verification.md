# Vanta 功能路线图验证报告

> 基线：`4ac07ad`（`main`）+ 本次 a11y 修复（未提交）。  
> 环境：macOS 27.2.1（arm64）· Node 24.19.0 · pnpm 12.23.0 · cargo 1.92.0 · 打包内核 v1.19.35。  
> 方式：自动化门禁 + 用 computer use 操作真实 `pnpm tauri dev` 构建。测试前备份
> `~/Library/Application Support/io.github.solarisbytes.vanta`，结束后还原（测试数据已回滚）。

## 1. 自动化门禁

| 检查                                                          | 结果                                                     |
| ------------------------------------------------------------- | -------------------------------------------------------- |
| `pnpm test`                                                   | 54 files / 282 tests passed（含新增 1 条回归测试）       |
| `pnpm build`                                                  | 通过                                                     |
| `pnpm format:check`                                           | 通过                                                     |
| `cargo test --manifest-path src-tauri/Cargo.toml`             | 335 passed + vanta-service 8 passed，1 ignored           |
| `REQUIRE_MIHOMO_TESTS=1 cargo test`                           | 通过；`rule_verify` 5 条（含真实 mihomo 数据面）实际执行 |
| `RUSTFLAGS="-D warnings" cargo check --release --all-targets` | 通过，零警告                                             |

## 2. 逐模块结论

图例：**通过** = 自动化 + 可达真机流程均已验证；**部分** = 自动化通过，真机只覆盖一部分；
**仅自动化** = 该环境无法做真机验证（或受 CUA 限制）。

| 模块                                     | 结论                  | 真机覆盖                                                        |
| ---------------------------------------- | --------------------- | --------------------------------------------------------------- |
| P0-1 远程拉取增强 / 统一导入 / Deep Link | 通过                  | 节点 URI 导入、本地 HTTP 订阅（UA + fetchMode）、二维码导入     |
| P0-2 托盘菜单快捷切节点                  | 仅自动化              | CUA 无法打开 macOS 状态栏原生菜单                               |
| P0-3 内核调优 / VPN 共存                 | 通过                  | Tailscale 预设 → runtime.yaml 三处派生；TUN stack 切换          |
| P0-4 运行时运维补齐                      | 部分                  | 清空 Fake-IP 缓存、DNS 查询；provider / unfix 无数据可测        |
| P1-1 规则/进程流量与建规则               | 通过                  | 命中规则维度；从活跃连接选应用 → PROCESS-NAME 规则 → 保存并应用 |
| P1-2 节点 URI / Base64 / 二维码          | 通过                  | 粘贴 URI、二维码图片解码 → 预览 → 导入                          |
| P1-3 Linux TUN 与特权服务                | 仅自动化              | macOS 无法运行 Linux 服务                                       |
| P1-4 云端备份 E2EE                       | 仅自动化（+ UI 入口） | 未向口令框输入（computer-use 规范）                             |
| P1-5 预警 / 热键 / GeoData 导入          | 仅自动化（+ UI 入口） | 设置页可见入口；未实际触发                                      |
| P2-1 Composition 源级链式代理            | 仅自动化              | 未构造 NodesOnly composition                                    |
| P2-2 全链路网络诊断台                    | 通过                  | 完整四段流水线 + 出口 IP/ASN                                    |
| P2-3 远程更新 Diff 与回滚                | 通过                  | 本地 HTTP 订阅改内容 → diff toast → 恢复上一版                  |
| P2-4 开发者效率工具箱                    | 通过                  | 命令模板切换、LAN 地址 + 二维码、开关联动                       |

### P0-1 远程拉取增强、统一导入管线与 Deep Link — 通过

- 自动化：`import.rs` 覆盖 YAML→Base64→URI 判别顺序、文件扩展名/体积/符号链接、
  Deep Link 解析与非法 scheme 拒绝、摘要脱敏、单槽取走即清；`profile_store.rs` 覆盖
  `fetchMode` 缺省 `auto`、`proxy` 模式核心未运行明确报错、`auto` 在代理 connect 错误时
  回落直连并脱敏 URL、HTTP 状态错误不回落。
- 真机：粘贴 `trojan://` URI → 预览「节点列表 · 1 节点 · 1 策略组 · 1 规则 · trojan」→
  导入为本地 profile；本地 HTTP 订阅（带 `subscription-userinfo`）用「仅直连」+ 自定义
  User-Agent 导入成功，服务端日志收到该 UA，`profiles.json` 记录
  `fetchMode: "direct"` 与 `headers.User-Agent`；二维码 PNG → 原生文件框 → `vless`
  预览 → 导入成功。
- 未验证：Deep Link 的 OS 级协议注册/冷启动（dev 二进制不是 app bundle，只有单测）、拖拽文件。
- 注意：实现对 502–504 也回落直连；设计文档已按实现同步（见 §3）。

### P0-2 托盘菜单快捷切节点 — 仅自动化

- 自动化：`selects_primary_and_up_to_three_pinned_selector_groups`、
  `tray_menu_snapshot_reflects_default_and_active_status`、
  `proxy_summary_shows_selected_node_and_latency_state`、macOS 点击手势与菜单位置测试等。
- 真机：未验证。本机 CUA `systemInput: false`，无法点击 macOS 状态栏的 `AXMenuExtra`
  （`AXPress` 不会打开该原生菜单）。

### P0-3 内核调优与 VPN/Tailscale 静态共存 — 通过

- 自动化：`builtin_safe_defaults_do_not_override_explicit_profile_values`、
  `bypass_entries_derive_to_tun_dns_and_guard_rules`、`non_tun_without_dns_block_does_not_force_enable_dns`、
  `custom_delay_test_url_flows_to_probe_groups_without_overriding_explicit_url`、
  `bypass_entries_sit_between_doh_domain_blocks_and_port_guards`、leak_protection / runtime_dns 单测。
- 真机：抽屉默认 `mixed` / strict-route 开 / 默认测速 URL；点「添加 Tailscale」后
  `runtime.yaml` 出现 `route-exclude-address`（2 条 CIDR）、`fake-ip-filter` 的 `+.ts.net`、
  3 条 Guard 直连规则（位于用户规则之前），内核成功热重载；TUN stack 切到 `system`
  后 `runtime.yaml` 变为 `stack: system`，再切回 `mixed`。
- 未验证：关闭 strict-route 时的防泄漏降级 UI；RFC1918 预设（与 Tailscale 同一代码路径）。

### P0-4 运行时运维能力补齐 — 部分

- 自动化：controller 视图构建、路径转义与 `delay` 查询参数、proxy provider 过滤、
  Fake-IP CIDR 判定、`DELETE /proxies/:name` 对打包内核的 unfix 契约测试、系统代理失配前端单测。
- 真机：设置页「清空缓存」→ toast「已清空 Fake-IP 缓存」；设置页 DNS 解析诊断
  `example.com` → 上游解析 2 条 A 记录；诊断台的延迟探测走 `/proxies/:name/delay`。
- 未验证：proxy/rule provider 的刷新、测速、立即更新（当前 profile 无 provider）；
  unfix（无 fixed 的 URLTest 组）；系统代理失配弱提示（仅前端单测）。

### P1-1 按规则/进程流量统计与建规则 — 通过

- 自动化：rule/process 维度落库与基数上限（`__other__`）、`extract_running_apps` 去重/排序/路径校验。
- 真机：流量页「命中规则」维度有数据（如 `DomainSuffix,cn`）；规则页「添加规则」→
  类型 `PROCESS-NAME` → 列出活跃连接应用 → 点 `Sketch` 自动填入匹配内容 → 选 `DIRECT`
  → 添加 → 「保存并应用」→ `runtime.yaml` 出现 `PROCESS-NAME,Sketch,DIRECT`，
  `overrides.json` 持久化。
- 未验证：process 维度有数据时的展示（选项存在）。

### P1-2 单节点 URI / Base64 / 二维码导入 — 通过

- 自动化：`node_parser` 全协议、Base64、畸形/超限输入、字段白名单、YAML 生成等单测。
- 真机：粘贴 `trojan://` URI 与二维码 `vless://` 均预览 + 导入成功（二维码走原生文件选择框）。
- 未验证：拖拽文件。

### P1-3 Linux TUN 与特权服务 — 仅自动化

- 自动化：`linux_helpers` 的安装脚本哈希/root 所有权、systemd unit、运行时探测单测；
  `vanta-service` Unix 守护进程的权限、大小限制与 PID 解析单测。
- 真机：macOS 上无法运行 Linux systemd 服务。

### P1-4 云端备份端到端加密（E2EE）— 仅自动化（+ UI 入口）

- 自动化：加密/解密往返、错误口令/篡改/坏版本拒绝、gzip 解压炸弹上限；
  加密快照与明文共存、开启 E2EE 后拒绝明文降级；快照相关单测。
- 真机：备份抽屉有 E2EE 开关、口令输入框；未设口令时开关禁用。
  按 computer-use 规范不向密码框输入，因此未做真机加密往返。

### P1-5 预警 / 全局快捷键 / GeoData 本地导入 — 仅自动化（+ UI 入口）

- 自动化：alerts 去重与通知降级、快捷键设置清洗、`stage_local_geodata` 校验/交换/回滚单测。
- 真机：设置页可见四个全局快捷键输入框、Geo 数据「本地导入」按钮。
- 未验证：实际通知、热键注册、文件导入。

### P2-1 Composition 源级链式代理 — 仅自动化

- 自动化：`injects_source_dialer_proxy_into_proxies_and_providers_without_cloning`、
  `missing_source_dialer_proxy_fails_closed`、`detects_cycle_through_source_dialer_proxy_edge` 等。
- 未验证：真机构造 NodesOnly composition。

### P2-2 全链路网络诊断台 — 通过

- 自动化：diagnostics 单测。
- 真机：`example.com` → DNS 解析 61ms（真实解析 2 条 A）→ 规则 `MATCH,Proxy #650`
  （提示 1 条无法本地求值的规则）→ 策略链 `Proxy → 日本-TY-4-HY2…` → 连通性探测 48ms；
  出口 IP / ASN → `AS3258 · xTom Japan`。

### P2-3 远程配置更新 Diff 与一键回滚 — 通过

- 自动化：`compute_profile_diff_tracks_changes_and_node_drop_warning`、
  `profile_yaml_backup_roundtrip_and_delete_cleanup`、`.yaml.bak` 排除目录枚举与快照。
- 真机：本地 HTTP 订阅 v1 → v2（-Local-2 +Local-3）→ 更新订阅 → toast
  「节点 +1 / -1 · 策略组 +0 / -0 · 规则 0」→ 菜单出现「恢复上一版」→ 确认 →
  「已恢复至上一版本」→ YAML 回到 Local-1/2，`.yaml.bak` 移除；对真实远程订阅也验证过一次。

### P2-4 开发者效率工具箱 — 通过

- 自动化：`format_proxy_env_snippet_supports_all_templates`、LAN 网卡过滤单测。
- 真机：工具箱抽屉；命令模板 zsh → fish 输出 `set -gx …`，再切回；开启「允许局域网连接」
  后出现网卡下拉、HTTP/SOCKS5 地址、`data:image/png` 二维码；关闭开关后恢复。

## 3. 发现的问题

### 已修复：拉取方式 radio 的 accessible name 全是「拉取方式」

`FormField` 用 `<label>` 包住了 `SegmentedControl`，组标签覆盖了每个 radio 的可访问名。
修复：`RemoteProfileFields.tsx` 与 `ProfileMetaModal.tsx` 改用 `<div>` + `<span>` 标题；
`AddProfileModal.test.tsx` 新增回归测试（按选项名查询 radio）。

### 文档与实现不一致（已按实现更新设计文档）

1. §6.6 写「仅连接类错误且未收到响应字节时回落直连、HTTP 状态码错误不重试」，
   但实现 `FetchError::should_fallback_to_direct` 对 502/503/504 也会回落，
   并有测试 `auto_fetch_falls_back_to_direct_on_proxy_gateway_status` 覆盖 502/503/504。
   结论：保留实现，已同步 §4 P0-1、§6.6 的措辞。
2. §4 P1-1 写 process 维度「后置为独立小 PR」，实现已与 rule 维度一起交付。
   结论：保留实现，已同步 §2.1、§4 P1-1、§6.6 与 §6.7 的措辞。

## 4. 未覆盖清单

- 托盘快捷切节点（CUA 无法打开状态栏菜单）
- Deep Link 的 OS 级协议路由 / 冷启动（仅单测）
- E2EE 真机加密往返（未向口令框输入）
- provider 刷新 / 测速 / 立即更新、unfix（当前 profile 无 provider / fixed 组）
- 系统代理失配提示、全局快捷键注册、到期/流量通知、GeoData 本地导入（仅单测或 UI 入口）
- Composition `dialer-proxy` 的 UI 全流程
- Linux TUN 服务、Windows 里程碑（本机 macOS）

## 5. 复现

```bash
pnpm test && pnpm build && pnpm format:check
cargo test --manifest-path src-tauri/Cargo.toml
REQUIRE_MIHOMO_TESTS=1 cargo test --manifest-path src-tauri/Cargo.toml
RUSTFLAGS="-D warnings" cargo check --release --all-targets --manifest-path src-tauri/Cargo.toml
pnpm tauri dev   # 真机流程用 computer use 操作
```
