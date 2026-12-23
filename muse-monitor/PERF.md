# Muse 只读监控本地验证

在 macOS arm64、Rust 1.99.1 上，使用内存 SQLite 写入 30 天共 8,640 条模拟快照，每条 7 个告警。先补算日报，再连续准备 500 次首页数据。每个版本独立启动 3 次，表内为中位数。基线采用原版 feed 加载首页所需数据，改后首页仅请求 12 条事件与 1 份日报。计时不含网络和 HTML 渲染。

| 指标 | 基线 | 本地修改 |
|---|---:|---:|
| 500 次首页数据准备 | 80.52 ms | 8.67 ms |
| 首次补算日报 | 10.37 ms | 10.11 ms |
| 测试进程最大 RSS | 18,137,088 B | 17,498,112 B |

峰值包含内存数据库、建表和装载数据，不能用于估算生产常驻内存。未测宿主、插件进程或 24 小时稳定性。基线测试手工建表，改后复用服务建表逻辑，均无登录会话。

## 回归与复测

在 muse-monitor 目录执行以下命令。

```sh
cargo test --release --locked --offline
cargo test --release --locked --offline monitor_load -- --ignored --nocapture
cargo clippy --offline --locked --all-targets -- -D warnings
```

使用 macOS 的 /usr/bin/time -l 直接运行 cargo test 输出的测试二进制并传入 --ignored --nocapture 采集峰值。不要对 Cargo 进程计量。

- 测试覆盖前一天快照延迟到达后修订已生成日报、跨日失联及恢复、访问权限，以及三个 HTML 页面对完整 feed 的渲染等价性。
- 后台定时任务负责过期清理，读取时仍即时检查失联与日报生成。API 保留最近 200 条事件和 30 份日报。
- 延迟快照修复对后续接收的快照生效，未重写既有历史日报。仅补算快照所属日期，未追溯跨日迟到告警。
