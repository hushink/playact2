use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use playact2::*;
use playact2_monitor::*;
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
    async fn start(monitor: Monitor) -> Self {
        let config = MonitorServerConfig::loopback(0);
        let server = MonitorServer::bind(config, monitor).await.unwrap();
        let addr = server.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = server.run().await;
        });
        Self { addr, handle }
    }
}

struct RunningNode {
    out: Output<u64>,
    counter: u64,
}

impl Node for RunningNode {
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

async fn connect(addr: SocketAddr) -> Client {
    connect_async(format!("ws://{addr}")).await.unwrap().0
}

async fn send_v2(ws: &mut Client, message: ClientMessageV2) {
    let envelope = ClientEnvelopeV2 {
        protocol_version: PROTOCOL_VERSION_V2,
        message,
    };
    let text = serde_json::to_string(&envelope).unwrap();
    ws.send(Message::text(text)).await.unwrap();
}

async fn recv_v2(ws: &mut Client) -> ServerEnvelopeV2 {
    loop {
        let msg = timeout(Duration::from_secs(3), ws.next())
            .await
            .expect("timeout waiting for server message")
            .expect("connection closed")
            .expect("websocket error");
        if let Message::Text(text) = msg {
            let envelope: ServerEnvelopeV2 =
                serde_json::from_str(&text.to_string()).expect("valid v2 envelope");
            assert_eq!(envelope.protocol_version, PROTOCOL_VERSION_V2);
            return envelope;
        }
    }
}

async fn wait_v2(
    ws: &mut Client,
    mut predicate: impl FnMut(&ServerMessageV2) -> bool,
) -> ServerMessageV2 {
    loop {
        let envelope = recv_v2(ws).await;
        if predicate(&envelope.message) {
            return envelope.message;
        }
    }
}

async fn handshake(ws: &mut Client) {
    send_v2(ws, ClientMessageV2::Hello { token: None }).await;
    wait_v2(ws, |message| {
        matches!(message, ServerMessageV2::Welcome { .. })
    })
    .await;
    wait_v2(ws, |message| {
        matches!(message, ServerMessageV2::ControlState { .. })
    })
    .await;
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
async fn v2_halt_command_end_to_end() {
    let monitor = Monitor::new();
    monitor.pause();
    let root = node(RunningNode {
        out: Output::new(Key::new("ticks")),
        counter: 0,
    })
    .named("runner");
    let host = spawn_host(monitor.clone(), root);
    host.ready.recv_timeout(Duration::from_secs(3)).unwrap();
    let server = TestServer::start(monitor.clone()).await;

    let mut ws = connect(server.addr).await;
    handshake(&mut ws).await;

    send_v2(&mut ws, ClientMessageV2::Step).await;
    wait_ticks(&host.ticks, 1).await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(host.ticks.load(Ordering::SeqCst), 1);

    send_v2(
        &mut ws,
        ClientMessageV2::Halt {
            request_id: Some("h1".into()),
            node: None,
        },
    )
    .await;
    let result = wait_v2(&mut ws, |message| {
        matches!(
            message,
            ServerMessageV2::CommandResult {
                request_id: Some(id),
                ..
            } if id == "h1"
        )
    })
    .await;
    match result {
        ServerMessageV2::CommandResult { key, ok, error, .. } => {
            assert_eq!(key, "*");
            assert!(ok, "halt failed: {error:?}");
        }
        _ => unreachable!(),
    }

    send_v2(&mut ws, ClientMessageV2::GetTree).await;
    match wait_v2(&mut ws, |message| {
        matches!(message, ServerMessageV2::TreeSnapshot { .. })
    })
    .await
    {
        ServerMessageV2::TreeSnapshot { tree } => {
            assert_eq!(tree.nodes[0].state, MonitorNodeState::Idle);
        }
        _ => unreachable!(),
    }

    monitor.request_shutdown();
    host.handle.join().unwrap();
    server.handle.abort();
}

#[tokio::test]
async fn v2_blackboard_breakpoint_end_to_end() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    let server = TestServer::start(monitor.clone()).await;

    let mut ws = connect(server.addr).await;
    handshake(&mut ws).await;
    send_v2(
        &mut ws,
        ClientMessageV2::AddBreakpoint {
            id: "bb".into(),
            condition: BreakpointCondition::BlackboardChanged {
                key: Some("target".into()),
            },
        },
    )
    .await;
    wait_v2(&mut ws, |message| {
        matches!(
            message,
            ServerMessageV2::ControlState { breakpoints, .. } if breakpoints.len() == 1
        )
    })
    .await;

    tree.set_blackboard(&Key::<u32>::new("target"), 7).unwrap();
    match wait_v2(&mut ws, |message| {
        matches!(message, ServerMessageV2::BlackboardBreakpointHit { .. })
    })
    .await
    {
        ServerMessageV2::BlackboardBreakpointHit { id, key, message } => {
            assert_eq!(id, "bb");
            assert_eq!(key, "target");
            assert!(message.contains("target"), "{message}");
        }
        _ => unreachable!(),
    }
    wait_v2(&mut ws, |message| {
        matches!(message, ServerMessageV2::ControlState { paused: true, .. })
    })
    .await;
    assert!(monitor.control_state().paused);
    server.handle.abort();
}
