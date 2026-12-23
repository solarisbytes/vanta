# 0013 — 远程规则包而非远程策略包

- Status: Proposed
- Supersedes: —

## Context

用户希望订阅远程的“策略与规则”。Clash 配置里两者耦合：`proxy-groups` 引用具体节点名、provider 名与组名，换订阅即失效；而规则的条件集（域名/CIDR/规则行）可以跨 profile 通用。Vanta 已用 composer + 本地 `Policy` 模型生成策略组，且 `runtime.yaml` 必须离线、可复现、可回滚。

## Decision

只支持**远程规则包**，不做远程策略组同步：

- 远程包 = manifest（`sets[]` + `intent` 槽位）+ 标准 Clash 规则数据文件（yaml/text/mrs）。
- 目标由本地绑定：`slot → TargetRef`，存在 `sources.json`；策略组始终本地生成。
- 获取与编译分离：Vanta 拉取、校验、内容寻址存快照；合成 `runtime.yaml` 只读本地快照（`rule-providers` 用 `type: file`，路径 `sources/<sourceId>/<setId>/<sha256>.<ext>`，相对 Mihomo `-d` home）。
- 远程包不能携带系统级键（`dns`/`tun`/`sniffer`/`hosts`/`ports`/`profile`）、`proxy-groups`、`proxies`、`proxy-providers`、`MATCH`/`FINAL`、逻辑规则及 GeoData 依赖规则。
- 规则顺序固定分层：leak guard → 本地非终止 `overrides.rules` → 远程集（按 `priority` 与 manifest 顺序）→ 本地 `MATCH`/`FINAL` → profile 原有规则。
- 刷新失败（含新 manifest 槽位未绑定、目标悬空、304 前快照校验失败、reload 失败）保留 last-known-good；缺失/损坏快照整源跳过，不阻塞核心启动。
- v1 拉取统一直连 + `PublicOnlyResolver`（不走核心代理）；sha256 是内容完整性校验，可选 pin 固定上游内容，不提供发布者签名认证。
- TUN 根服务只加载根拥有的、按 sha256 校验同步到 `ROOT_DATA_DIR/sources/...` 的快照副本；云端备份只含用户配置，本地备份归档含 last-good+previous 快照。

完整设计见 [`docs/remote-rule-packs-design.md`](../remote-rule-packs-design.md)。

## Consequences

- `overrides.json` 保持 v2 不变；新增 `sources.json` 与 `sources/<id>/<setId>/<sha>` 快照目录。
- `config_engine` 只多处理 `rule-providers`（`type: file`）与生成的 `RULE-SET` 规则行；`sanitize_provider_map` 的 HTTPS/相对路径约束继续生效（本地 `file` provider 路径由代码生成并校验）。
- `scheduler.rs` 增加按源刷新任务；备份分含/不含快照两种策略：云端仅用户配置（v4 `remoteSources`，无快照/ETag/派生元数据），本地版本化归档包含快照并受总量上限约束。
- `apply_remote_sources_transaction` 复用 `settings_apply_lock` → `state_lock` 锁序，失败完整恢复 `runtime.yaml`、`sources.json`、内存 sources 与暂存快照；删除源先暂存 `.trash`，成功后再清理。
- 逐条改规则目标、第三方完整配置导入不在本方案内；后者如需支持，只做一次性导入适配，不建立常驻远程策略同步。
