use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use playact2::*;
use playact2_monitor::*;
use serde_json::json;
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct TestServer {
    addr: SocketAddr,
    handle: JoinHandle<()>,
}

impl TestServer {
    async fn start(monitor: Monitor, token: Option<String>) -> Self {
        let config =
            MonitorServerConfig::new(SocketAddr::from(([127, 0, 0, 1], 0)), token).unwrap();
        let server = MonitorServer::bind(config, monitor).await.unwrap();
        let addr = server.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = server.run().await;
        });
        Self { addr, handle }
    }
}

struct Host {
    ticks: Arc<AtomicUsize>,
    handle: std::thread::JoinHandle<()>,
    ready: std::sync::mpsc::Receiver<()>,
}

fn spawn_host(monitor: Monitor, root: NodeBuilder) -> Host {
    let (ready_tx, ready) = std::sync::mpsc::channel();
    let ticks = Arc::new(AtomicUsize::new(0));
    let ticks_thread = Arc::clone(&ticks);
    let handle = std::thread::spawn(move || {
        let mut tree = TreeBuilder::new()
            .with_observer(Box::new(monitor.observer()))
            .build(root)
            .unwrap();
        monitor.set_tree_snapshot(tree.tree_snapshot());
        monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
        let _ = ready_tx.send(());
        while monitor.before_tick(&mut tree) {
            let _ = tree.tick_once();
            ticks_thread.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(2));
        }
    });
    Host {
        ticks,
        handle,
        ready,
    }
}

struct CountingNode {
    out: Output<u64>,
    counter: u64,
}

impl Node for CountingNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.counter += 1;
        self.out.set(ctx, self.counter)?;
        Ok(Status::Running)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

async fn connect(addr: SocketAddr) -> Client {
    connect_async(format!("ws://{addr}")).await.unwrap().0
}

async fn send_message(ws: &mut Client, message: ClientMessage) {
    let envelope = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message,
    };
    let text = serde_json::to_string(&envelope).unwrap();
    ws.send(Message::text(text)).await.unwrap();
}

async fn send_raw(ws: &mut Client, text: &str) {
    ws.send(Message::text(text.to_string())).await.unwrap();
}

async fn recv_message(ws: &mut Client) -> ServerEnvelope {
    loop {
        let msg = timeout(Duration::from_secs(3), ws.next())
            .await
            .expect("timeout waiting for server message")
            .expect("connection closed")
            .expect("websocket error");
        if let Message::Text(text) = msg {
            let envelope: ServerEnvelope =
                serde_json::from_str(&text.to_string()).expect("valid envelope");
            assert_eq!(envelope.protocol_version, PROTOCOL_VERSION);
            return envelope;
        }
    }
}

async fn wait_message(
    ws: &mut Client,
    mut predicate: impl FnMut(&ServerMessage) -> bool,
) -> ServerMessage {
    loop {
        let envelope = recv_message(ws).await;
        if predicate(&envelope.message) {
            return envelope.message;
        }
    }
}

async fn get_blackboard(ws: &mut Client) -> MonitorBlackboardSnapshot {
    send_message(ws, ClientMessage::GetBlackboard).await;
    match wait_message(ws, |message| {
        matches!(message, ServerMessage::BlackboardSnapshot { .. })
    })
    .await
    {
        ServerMessage::BlackboardSnapshot { blackboard } => blackboard,
        _ => unreachable!(),
    }
}

fn counter_value(blackboard: &MonitorBlackboardSnapshot) -> Option<u64> {
    blackboard
        .entries
        .iter()
        .find(|entry| entry.key == "ticks")
        .and_then(|entry| entry.value.value.as_ref())
        .and_then(|value| value.as_u64())
}

async fn wait_ticks(ticks: &AtomicUsize, target: usize) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while ticks.load(Ordering::SeqCst) < target {
        if Instant::now() >= deadline {
            panic!(
                "ticks did not reach {target} (current {})",
                ticks.load(Ordering::SeqCst)
            );
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

#[tokio::test]
async fn handshake_snapshots_and_capabilities() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<u32>::new("answer"), 42)
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    let server = TestServer::start(monitor, None).await;

    let mut ws = connect(server.addr).await;
    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    let welcome = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    match welcome {
        ServerMessage::Welcome { capabilities, .. } => {
            for capability in [
                "interactive",
                "control",
                "breakpoints",
                "blackboard_edit",
                "recording",
            ] {
                assert!(
                    capabilities.contains(&capability.to_string()),
                    "missing capability {capability}"
                );
            }
        }
        _ => unreachable!(),
    }

    let state = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;
    match state {
        ServerMessage::ControlState {
            paused,
            pending_steps,
            recording,
            breakpoints,
        } => {
            assert!(!paused);
            assert_eq!(pending_steps, 0);
            assert!(!recording);
            assert!(breakpoints.is_empty());
        }
        _ => unreachable!(),
    }

    send_message(&mut ws, ClientMessage::GetTree).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::TreeSnapshot { .. })
    })
    .await
    {
        ServerMessage::TreeSnapshot { tree } => {
            assert_eq!(tree.nodes.len(), 1);
            assert_eq!(tree.nodes[0].name, "AlwaysSuccess");
        }
        _ => unreachable!(),
    }

    let blackboard = get_blackboard(&mut ws).await;
    let answer = blackboard
        .entries
        .iter()
        .find(|entry| entry.key == "answer")
        .unwrap();
    assert_eq!(answer.value.value, Some(json!(42)));

    server.handle.abort();
}

#[tokio::test]
async fn pause_step_resume_and_online_blackboard_edit() {
    let monitor = Monitor::new();
    monitor.pause();
    let root = node(CountingNode {
        out: Output::new(Key::new("ticks")),
        counter: 0,
    })
    .named("counter");
    let host = spawn_host(monitor.clone(), root);
    host.ready.recv_timeout(Duration::from_secs(3)).unwrap();
    let server = TestServer::start(monitor.clone(), None).await;

    let mut ws = connect(server.addr).await;
    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    let state = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;
    assert!(matches!(
        state,
        ServerMessage::ControlState { paused: true, .. }
    ));
    assert_eq!(host.ticks.load(Ordering::SeqCst), 0);

    // Step: exactly one tick
    send_message(&mut ws, ClientMessage::Step).await;
    wait_ticks(&host.ticks, 1).await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(host.ticks.load(Ordering::SeqCst), 1);
    let blackboard = get_blackboard(&mut ws).await;
    assert_eq!(counter_value(&blackboard), Some(1));

    // Online blackboard edit while paused (type inferred as u64)
    send_message(
        &mut ws,
        ClientMessage::SetBlackboard {
            request_id: Some("r1".into()),
            key: "ticks".into(),
            value: json!(100),
            value_type: None,
        },
    )
    .await;
    let result = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::CommandResult { .. })
    })
    .await;
    match result {
        ServerMessage::CommandResult {
            request_id,
            key,
            ok,
            error,
        } => {
            assert_eq!(request_id.as_deref(), Some("r1"));
            assert_eq!(key, "ticks");
            assert!(ok, "edit failed: {error:?}");
        }
        _ => unreachable!(),
    }
    let blackboard = get_blackboard(&mut ws).await;
    assert_eq!(counter_value(&blackboard), Some(100));
    assert_eq!(host.ticks.load(Ordering::SeqCst), 1);

    // Edit failure: new key without a specified type
    send_message(
        &mut ws,
        ClientMessage::SetBlackboard {
            request_id: Some("r2".into()),
            key: "missing".into(),
            value: json!(1),
            value_type: None,
        },
    )
    .await;
    let result = wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::CommandResult {
                request_id: Some(id),
                ..
            } if id == "r2"
        )
    })
    .await;
    match result {
        ServerMessage::CommandResult { ok, error, .. } => {
            assert!(!ok);
            assert!(
                error
                    .as_deref()
                    .is_some_and(|message| message.contains("value_type"))
            );
        }
        _ => unreachable!(),
    }

    // Resume running
    send_message(&mut ws, ClientMessage::Resume).await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { paused: false, .. })
    })
    .await;
    wait_ticks(&host.ticks, 3).await;

    // After pausing again, ticking stops
    send_message(&mut ws, ClientMessage::Pause).await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { paused: true, .. })
    })
    .await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    let settled = host.ticks.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(host.ticks.load(Ordering::SeqCst), settled);

    monitor.request_shutdown();
    host.handle.join().unwrap();
    server.handle.abort();
}

#[tokio::test]
async fn breakpoint_pauses_and_notifies() {
    let monitor = Monitor::new();
    monitor.pause();
    let host = spawn_host(monitor.clone(), always_success());
    host.ready.recv_timeout(Duration::from_secs(3)).unwrap();
    let server = TestServer::start(monitor.clone(), None).await;

    let mut ws = connect(server.addr).await;
    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { paused: true, .. })
    })
    .await;

    send_message(
        &mut ws,
        ClientMessage::AddBreakpoint {
            id: "bp".into(),
            condition: BreakpointCondition::NodeState {
                node: 0,
                state: MonitorNodeState::Success,
            },
        },
    )
    .await;
    wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::ControlState { breakpoints, .. } if breakpoints.len() == 1
        )
    })
    .await;

    send_message(&mut ws, ClientMessage::Resume).await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { paused: false, .. })
    })
    .await;

    let hit = wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::BreakpointHit { .. })
    })
    .await;
    match hit {
        ServerMessage::BreakpointHit { id, node, message } => {
            assert_eq!(id, "bp");
            assert_eq!(node, 0);
            assert!(message.contains("Success"), "{message}");
        }
        _ => unreachable!(),
    }
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { paused: true, .. })
    })
    .await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(host.ticks.load(Ordering::SeqCst), 1);

    // Continue running after removing the breakpoint
    send_message(&mut ws, ClientMessage::RemoveBreakpoint { id: "bp".into() }).await;
    wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::ControlState { breakpoints, .. } if breakpoints.is_empty()
        )
    })
    .await;

    send_message(
        &mut ws,
        ClientMessage::RemoveBreakpoint { id: "nope".into() },
    )
    .await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Error { code, .. } if code == "unknown_breakpoint")
    })
    .await;

    send_message(&mut ws, ClientMessage::Resume).await;
    wait_ticks(&host.ticks, 2).await;

    monitor.request_shutdown();
    host.handle.join().unwrap();
    server.handle.abort();
}

#[tokio::test]
async fn recording_commands() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    let server = TestServer::start(monitor, None).await;

    let mut ws = connect(server.addr).await;
    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;

    send_message(&mut ws, ClientMessage::GetRecording).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Recording { .. })
    })
    .await
    {
        ServerMessage::Recording { events } => assert!(events.is_empty()),
        _ => unreachable!(),
    }

    send_message(&mut ws, ClientMessage::StartRecording).await;
    wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::ControlState {
                recording: true,
                ..
            }
        )
    })
    .await;

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    send_message(&mut ws, ClientMessage::StopRecording).await;
    wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::ControlState {
                recording: false,
                ..
            }
        )
    })
    .await;

    send_message(&mut ws, ClientMessage::GetRecording).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Recording { .. })
    })
    .await
    {
        ServerMessage::Recording { events } => {
            assert_eq!(events.len(), 3);
            assert_eq!(events[0], MonitorEvent::TreeTickStarted { sequence: 1 });
            assert!(events.iter().any(|e| matches!(
                e,
                MonitorEvent::NodeStateChanged {
                    node: 0,
                    old: MonitorNodeState::Idle,
                    new: MonitorNodeState::Success,
                    tick_seq: 1,
                }
            )));
            assert!(events.iter().any(|e| matches!(
                e,
                MonitorEvent::TreeTickFinished {
                    sequence: 1,
                    root_state: MonitorNodeState::Success,
                }
            )));
        }
        _ => unreachable!(),
    }

    server.handle.abort();
}

#[tokio::test]
async fn node_before_tick_breakpoint_pauses_and_steps() {
    let monitor = Monitor::new();
    let root = node(CountingNode {
        out: Output::new(Key::new("ticks")),
        counter: 0,
    })
    .named("counter");
    let host = spawn_host(monitor.clone(), root);
    host.ready.recv_timeout(Duration::from_secs(3)).unwrap();
    let server = TestServer::start(monitor.clone(), None).await;
    wait_ticks(&host.ticks, 1).await;

    let mut ws = connect(server.addr).await;
    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;

    send_message(
        &mut ws,
        ClientMessage::AddBreakpoint {
            id: "nbp".into(),
            condition: BreakpointCondition::NodeBeforeTick { node: 0 },
        },
    )
    .await;
    wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::ControlState { breakpoints, .. } if breakpoints.len() == 1
        )
    })
    .await;

    let hit = wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::BreakpointHit { id, .. } if id == "nbp"
        )
    })
    .await;
    match hit {
        ServerMessage::BreakpointHit { id, node, message } => {
            assert_eq!(id, "nbp");
            assert_eq!(node, 0);
            assert!(message.contains("before tick"), "{message}");
        }
        _ => unreachable!(),
    }
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { paused: true, .. })
    })
    .await;
    let paused_ticks = host.ticks.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(host.ticks.load(Ordering::SeqCst), paused_ticks);

    // Stepping completes exactly one tick, then pauses again at the tick boundary.
    send_message(&mut ws, ClientMessage::Step).await;
    wait_ticks(&host.ticks, paused_ticks + 1).await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(host.ticks.load(Ordering::SeqCst), paused_ticks + 1);

    // After resuming, the next tick hits the node breakpoint again (pausing before the node executes).
    send_message(&mut ws, ClientMessage::Resume).await;
    wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::BreakpointHit { id, .. } if id == "nbp"
        )
    })
    .await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { paused: true, .. })
    })
    .await;
    let second_hit_ticks = host.ticks.load(Ordering::SeqCst);
    assert_eq!(second_hit_ticks, paused_ticks + 1);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(host.ticks.load(Ordering::SeqCst), second_hit_ticks);

    send_message(
        &mut ws,
        ClientMessage::RemoveBreakpoint { id: "nbp".into() },
    )
    .await;
    wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::ControlState { breakpoints, .. } if breakpoints.is_empty()
        )
    })
    .await;
    send_message(&mut ws, ClientMessage::Resume).await;
    wait_ticks(&host.ticks, second_hit_ticks + 2).await;

    monitor.request_shutdown();
    host.handle.join().unwrap();
    server.handle.abort();
}

#[tokio::test]
async fn node_after_tick_breakpoint_pauses_and_steps() {
    let monitor = Monitor::new();
    let root = node(CountingNode {
        out: Output::new(Key::new("ticks")),
        counter: 0,
    })
    .named("counter");
    let host = spawn_host(monitor.clone(), root);
    host.ready.recv_timeout(Duration::from_secs(3)).unwrap();
    let server = TestServer::start(monitor.clone(), None).await;
    wait_ticks(&host.ticks, 1).await;

    let mut ws = connect(server.addr).await;
    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;

    send_message(
        &mut ws,
        ClientMessage::AddBreakpoint {
            id: "nap".into(),
            condition: BreakpointCondition::NodeAfterTick { node: 0 },
        },
    )
    .await;
    wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::ControlState { breakpoints, .. } if breakpoints.len() == 1
        )
    })
    .await;

    let hit = wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::BreakpointHit { id, .. } if id == "nap"
        )
    })
    .await;
    match hit {
        ServerMessage::BreakpointHit { id, node, message } => {
            assert_eq!(id, "nap");
            assert_eq!(node, 0);
            assert!(message.contains("after tick"), "{message}");
        }
        _ => unreachable!(),
    }
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { paused: true, .. })
    })
    .await;
    let paused_ticks = host.ticks.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(host.ticks.load(Ordering::SeqCst), paused_ticks);

    send_message(&mut ws, ClientMessage::Step).await;
    wait_ticks(&host.ticks, paused_ticks + 1).await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(host.ticks.load(Ordering::SeqCst), paused_ticks + 1);

    send_message(
        &mut ws,
        ClientMessage::RemoveBreakpoint { id: "nap".into() },
    )
    .await;
    wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::ControlState { breakpoints, .. } if breakpoints.is_empty()
        )
    })
    .await;
    send_message(&mut ws, ClientMessage::Resume).await;
    wait_ticks(&host.ticks, paused_ticks + 3).await;

    monitor.request_shutdown();
    host.handle.join().unwrap();
    server.handle.abort();
}

#[tokio::test]
async fn unset_blackboard_command() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<u32>::new("temp"), 9)
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    let server = TestServer::start(monitor.clone(), None).await;

    let mut ws = connect(server.addr).await;
    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;

    send_message(
        &mut ws,
        ClientMessage::UnsetBlackboard {
            request_id: Some("r1".into()),
            key: "temp".into(),
        },
    )
    .await;
    // Command is applied on the host thread (here the test thread).
    let deadline = Instant::now() + Duration::from_secs(3);
    while tree.blackboard().contains("temp") {
        assert!(
            Instant::now() < deadline,
            "unset command was not queued/applied"
        );
        monitor.apply_pending_commands(&mut tree);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    let result = wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::CommandResult {
                request_id: Some(id),
                ..
            } if id == "r1"
        )
    })
    .await;
    match result {
        ServerMessage::CommandResult { key, ok, error, .. } => {
            assert_eq!(key, "temp");
            assert!(ok, "unset failed: {error:?}");
        }
        _ => unreachable!(),
    }
    let blackboard = get_blackboard(&mut ws).await;
    assert!(
        blackboard.entries.iter().all(|entry| entry.key != "temp"),
        "{blackboard:?}"
    );

    server.handle.abort();
}

#[tokio::test]
async fn clear_blackboard_command() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    tree.blackboard_mut().set(&Key::<u32>::new("a"), 1).unwrap();
    tree.blackboard_mut().set(&Key::<u32>::new("b"), 2).unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    let server = TestServer::start(monitor.clone(), None).await;

    let mut ws = connect(server.addr).await;
    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;

    send_message(
        &mut ws,
        ClientMessage::ClearBlackboard {
            request_id: Some("clear1".into()),
        },
    )
    .await;
    let deadline = Instant::now() + Duration::from_secs(3);
    while !tree.blackboard().is_empty() {
        assert!(
            Instant::now() < deadline,
            "clear command was not queued/applied"
        );
        monitor.apply_pending_commands(&mut tree);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    let result = wait_message(&mut ws, |message| {
        matches!(
            message,
            ServerMessage::CommandResult {
                request_id: Some(id),
                ..
            } if id == "clear1"
        )
    })
    .await;
    match result {
        ServerMessage::CommandResult { key, ok, error, .. } => {
            assert_eq!(key, "*");
            assert!(ok, "clear failed: {error:?}");
        }
        _ => unreachable!(),
    }
    let blackboard = get_blackboard(&mut ws).await;
    assert!(blackboard.entries.is_empty(), "{blackboard:?}");

    server.handle.abort();
}

#[tokio::test]
async fn auth_and_error_handling() {
    let monitor = Monitor::new();
    let server = TestServer::start(monitor, Some("secret".into())).await;

    let mut ws = connect(server.addr).await;
    send_message(&mut ws, ClientMessage::Hello { token: None }).await;
    match wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Error { .. })
    })
    .await
    {
        ServerMessage::Error { code, .. } => assert_eq!(code, "unauthorized"),
        _ => unreachable!(),
    }

    let mut ws = connect(server.addr).await;
    send_message(
        &mut ws,
        ClientMessage::Hello {
            token: Some("secret".into()),
        },
    )
    .await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Welcome { .. })
    })
    .await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::ControlState { .. })
    })
    .await;

    send_raw(&mut ws, "{not json").await;
    wait_message(
        &mut ws,
        |message| matches!(message, ServerMessage::Error { code, .. } if code == "invalid_message"),
    )
    .await;

    send_message(&mut ws, ClientMessage::GetTree).await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::Error { code, .. } if code == "snapshot_unavailable")
    })
    .await;

    send_message(&mut ws, ClientMessage::GetBlackboard).await;
    wait_message(&mut ws, |message| {
        matches!(message, ServerMessage::BlackboardSnapshot { .. })
    })
    .await;

    server.handle.abort();
}
