//! 插件协议会话与串行管理、维护入口

mod automation;
mod capacity;
mod engine;
mod host;
mod management;
mod metrics;
mod model;
mod ops;

use gateway_plugin_sdk::{
    Manifest,
    client::{
        Empty, PluginBuilder, PluginSession, SessionConfig, SessionError, TypedReply, methods,
    },
};
use std::sync::Arc;
use tokio::sync::Mutex;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let session = PluginSession::accept(
        tokio::io::stdin(),
        tokio::io::stdout(),
        SessionConfig::default(),
    )
    .await?;
    let manifest = Manifest::from_author_slice(include_bytes!("../../plugin.json"))?;
    if session.handshake().plugin_id != manifest.plugin_id()?
        || session.handshake().contributes != manifest.contributes
    {
        return Err(SessionError::Handshake.into());
    }
    let config = Arc::new(session.handshake().configuration.clone());
    let lock = Arc::new(Mutex::new(()));
    let maintenance_lock = Arc::clone(&lock);
    let plugin = PluginBuilder::from_json(include_bytes!("../../plugin.json"))?
        .management(management::registration(), move |call| {
            let lock = Arc::clone(&lock);
            async move {
                if (call.request.path.starts_with("api/ops/") && call.request.method == "GET")
                    || (call.request.path == "api/ops/action"
                        && serde_json::from_slice::<serde_json::Value>(&call.payload)
                            .is_ok_and(|v| v["kind"] == "auth" || v["kind"] == "quality"))
                {
                    return management::handle(call).await;
                }
                let _guard = lock.lock().await;
                management::handle(call).await
            }
        })?
        .on(methods::RECONCILE, move |call| {
            let lock = Arc::clone(&maintenance_lock);
            let config = config.clone();
            async move {
                let start = std::time::Instant::now();
                let original = if let Ok(_guard) = lock.try_lock() {
                    engine::reconcile(&call.host, call.context.timeout_ms).await
                } else {
                    Ok(())
                };
                let budget = call
                    .context
                    .timeout_ms
                    .saturating_sub(start.elapsed().as_millis() as u64 + 1000);
                if budget > 5000 {
                    let result = tokio::time::timeout(
                        std::time::Duration::from_millis(budget),
                        ops::tick(&call.host, &config),
                    )
                    .await;
                    if !matches!(result, Ok(Ok(()))) {
                        let _ = ops::note_failure(&call.host).await;
                    }
                }
                original?;
                Ok(TypedReply::new(Empty {}))
            }
        })?
        .build()?;
    session.run(plugin).await?;
    Ok(())
}
