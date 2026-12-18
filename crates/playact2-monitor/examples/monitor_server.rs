//! Monitor example: attach the `Monitor` observer, run an interactive host loop, record events, and start a WebSocket server.
//!
//! Run: `cargo run -p playact2-monitor --example monitor_server`
//!
//! The connection address is printed after startup; this example does not start a client and exits gracefully after a shutdown signal is sent.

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

    // Interactive host loop: before_tick handles control states such as pause, step, and breakpoints.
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
