# Muse 只读监控

这个可选服务独立运行。周限插件通过 HTTPS 发送脱敏快照。服务没有宿主地址、管理员凭据或账号操作功能。默认不开启同步。此目录的服务和插件共用 `backend/src/ops/wire.rs`，构建时保留仓库原有相对路径。

## 本地构建和配置

在周限仓库根目录执行。以下是 zsh 的原生运行示例，使用独立口令和随机写入密钥，勿复用宿主管理口令。

```sh
cargo build --manifest-path muse-monitor/Cargo.toml --release --locked
monitor_bin="$PWD/muse-monitor/target/release/muse-monitor"
read -rs 'reader_password?监控只读口令（至少 12 字节） '
export MONITOR_PASSWORD_HASH="$(printf '%s\n' "$reader_password" | "$monitor_bin" hash-password)"
unset reader_password
export MONITOR_WRITE_TOKEN="$(openssl rand -hex 32)"
export MONITOR_DB="$PWD/muse-monitor/monitor.db"
export MONITOR_BIND=127.0.0.1:8787
"$monitor_bin"
```

容器方式使用同名环境变量，命令为 `docker compose -f muse-monitor/compose.yaml up --build -d`。数据库使用独立命名卷，端口只映射到本机。正式使用前在服务前配置独立域名、HTTPS 反向代理与访问限制。不要通过公共明文 HTTP 暴露服务。非本机页面需要 HTTPS 才能保持 Secure 登录态。

在宿主的周限插件实例中设置普通字段 `monitorUrl` 为独立 HTTPS 站点根地址，敏感字段 `monitorToken` 与服务端 `MONITOR_WRITE_TOKEN` 一致，至少 32 字节。写入密钥由管理员单独保管。运维中心完成采样并显示配置就绪后，在设置页手动开启同步。可在此随时关闭。

浏览器使用单独的只读口令，30 天后重新登录，退出立即撤销当前会话。维护人员在相同数据库环境下运行 `muse-monitor revoke` 可撤销全部会话。轮换口令时也执行撤销。只向 Muse 提供监控页访问权限，勿将写入密钥或后台凭据发送给 Muse。

## 接口与保留

- `GET /health` 仅表示服务进程可响应，数据新鲜度见首页。
- `POST /api/v1/snapshots` 只接受 Bearer 写入密钥和固定结构的 JSON，最大 64 KiB。时间戳单位为毫秒，重复快照返回 204，旧快照返回 409。禁止任意文本，所有告警文案由服务端枚举生成。
- `GET /`、`/alerts`、`/reports`、`/api/v1/feed` 要求独立只读会话。事件编号按接收顺序递增。Feed 展示最近 200 条事件和 30 份日报。
- 无更新达 15 分钟标为失联。独立服务某天完全没收到数据时，日报会标注零采样。断线期间最多补送 256 条状态变化和最新快照，无法还原断网期间的所有消耗。统计范围以收到的样本为准。
- SQLite 保存 30 天快照、90 天事件、180 天日报。北京时间每日 09:00 汇总前日，重启后按现有记录补齐。服务每天需要正常接收前日数据才能准确计算。

## 给 Muse 的巡检任务

> 每 10 分钟读取一次我授权的独立只读监控首页和告警页。请使用浏览器已登录的会话。先核对更新时间和数据状态。首次运行只汇报未解决的告警，后续记住最新事件编号，只提醒新事件、等级升级和恢复。提醒包含北京时间、严重程度、影响范围和建议关注事项。无变化时保持安静。无法访问、需要登录、数据失联或超过 15 分钟未更新时提醒我监控中断。不要尝试登录管理后台或执行账号操作。

> 每天北京时间 09:10 读取监控页的最新日报，确认报告日期为昨天，汇总消耗、最低容量、异常、恢复和当前需要处理的事项。标明样本缺失与不确定性。若无新报告请说明原因未知，不使用旧数据替代。

实际调度频率、后台浏览和会话保持能力以 Muse 实测为准。服务本身不直接向 Muse 发消息。
