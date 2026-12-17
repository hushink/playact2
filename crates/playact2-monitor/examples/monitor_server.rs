//! 监控示例：接入 `Monitor` 观察者、交互式宿主循环、录制事件并启动 WebSocket 服务。
//!
//! 运行：`cargo run -p playact2-monitor --example monitor_server`
//!
//! 连接地址会在启动后打印出来；本示例不启动客户端，发送关闭信号后优雅退出。

use playact2::{Key, NodeState, TreeBuilder, always_success, seq, set_blackboard};
use playact2_monitor::{Monitor, MonitorServer, MonitorServerConfig};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(
            seq()
                .child(set_blackboard("answer", "42"))
                .child(always_success()),
        )?;
    tree.set_blackboard(&Key::<i32>::new("counter"), 1)?;

    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

    // 交互式宿主循环：before_tick 处理暂停/单步/断点等控制状态。
    monitor.start_recording();
    if monitor.before_tick(&mut tree) {
        let state = tree.tick_once()?;
        println!("tick result: {state:?}");
        assert_eq!(state, NodeState::Success);
    }
    monitor.stop_recording();
    println!("recorded events: {}", monitor.recorded_events().len());

    let server = MonitorServer::bind(MonitorServerConfig::loopback(0), monitor).await?;
    let addr = server.local_addr()?;
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let handle = tokio::spawn(async move {
        server
            .run_with_shutdown(async {
                let _ = shutdown_rx.await;
            })
            .await
    });

    println!("monitor server listening on ws://{addr}");
    println!("(example shuts down immediately)");
    let _ = shutdown_tx.send(());
    handle.await??;
    Ok(())
}
