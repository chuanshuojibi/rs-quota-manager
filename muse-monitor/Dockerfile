# 从 rs-quota-manager 根目录构建，只复制服务代码和共用的数据合同
FROM rust:1.99-bookworm AS build
WORKDIR /build
COPY backend/src/ops/wire.rs backend/src/ops/wire.rs
COPY muse-monitor/Cargo.toml muse-monitor/Cargo.lock muse-monitor/
COPY muse-monitor/src muse-monitor/src
RUN cargo build --locked --release --manifest-path muse-monitor/Cargo.toml

FROM debian:bookworm-slim
COPY --from=build /build/muse-monitor/target/release/muse-monitor /usr/local/bin/muse-monitor
RUN mkdir /data && chown 65532:65532 /data
ENV MONITOR_BIND=0.0.0.0:8787 MONITOR_DB=/data/monitor.db
USER 65532:65532
VOLUME ["/data"]
EXPOSE 8787
ENTRYPOINT ["/usr/local/bin/muse-monitor"]
