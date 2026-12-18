use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use playact2::*;
use playact2_tracing::TracingObserver;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Event, Level, Metadata, Subscriber};

#[derive(Debug, Clone)]
struct RecordedEvent {
    level: Level,
    target: String,
    message: Option<String>,
    fields: Vec<(String, String)>,
}

#[derive(Clone, Default)]
struct Captured {
    events: Arc<Mutex<Vec<RecordedEvent>>>,
    spans: Arc<Mutex<Vec<String>>>,
}

struct RecordingSubscriber {
    captured: Captured,
    next_id: Arc<AtomicU64>,
}

impl RecordingSubscriber {
    fn new() -> (Self, Captured) {
        let captured = Captured::default();
        (
            Self {
                captured: captured.clone(),
                next_id: Arc::new(AtomicU64::new(1)),
            },
            captured,
        )
    }
}

#[derive(Default)]
struct FieldVisitor {
    message: Option<String>,
    fields: Vec<(String, String)>,
}

impl Visit for FieldVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let text = format!("{value:?}");
        if field.name() == "message" {
            self.message = Some(text);
        } else {
            self.fields.push((field.name().to_string(), text));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = Some(value.to_string());
        } else {
            self.fields
                .push((field.name().to_string(), value.to_string()));
        }
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.fields
            .push((field.name().to_string(), value.to_string()));
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.fields
            .push((field.name().to_string(), value.to_string()));
    }
}

impl Subscriber for RecordingSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn register_callsite(&self, _metadata: &'static Metadata<'static>) -> Interest {
        Interest::always()
    }

    fn new_span(&self, span: &Attributes<'_>) -> Id {
        self.captured
            .spans
            .lock()
            .unwrap()
            .push(span.metadata().name().to_string());
        Id::from_u64(self.next_id.fetch_add(1, Ordering::SeqCst))
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let metadata = event.metadata();
        let mut visitor = FieldVisitor::default();
        event.record(&mut visitor);
        self.captured.events.lock().unwrap().push(RecordedEvent {
            level: *metadata.level(),
            target: metadata.target().to_string(),
            message: visitor.message,
            fields: visitor.fields,
        });
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

fn message_of(event: &RecordedEvent) -> Option<&str> {
    event.message.as_deref()
}

#[test]
fn tracing_observer_emits_ticks_node_states_blackboard_and_errors() {
    let (subscriber, captured) = RecordingSubscriber::new();
    tracing::subscriber::with_default(subscriber, || {
        let observer = TracingObserver::new();
        let mut tree = TreeBuilder::new()
            .with_observer(Box::new(observer))
            .build(
                seq()
                    .named("root")
                    .child(always_success().named("ok"))
                    .child(action_fn("fail", |_ctx| Err(NodeError::new("boom")))),
            )
            .unwrap();
        tree.set_blackboard(&Key::<u32>::new("count"), 7).unwrap();
        assert!(tree.tick_once().is_err());
        tree.flush_observers();
    });

    let spans = captured.spans.lock().unwrap();
    assert!(
        spans.iter().any(|name| name == "playact2.tick"),
        "{spans:?}"
    );

    let events = captured.events.lock().unwrap();
    let messages: Vec<&str> = events.iter().filter_map(message_of).collect();
    assert!(messages.contains(&"tree snapshot"), "{messages:?}");
    assert!(messages.contains(&"node state changed"), "{messages:?}");
    assert!(messages.contains(&"blackboard written"), "{messages:?}");
    assert!(messages.contains(&"node error"), "{messages:?}");

    let node_event = events
        .iter()
        .find(|event| message_of(event) == Some("node state changed"))
        .unwrap();
    assert_eq!(node_event.level, Level::DEBUG);
    assert_eq!(node_event.target, "playact2");
    assert!(
        node_event
            .fields
            .iter()
            .any(|(name, value)| name == "path" && value == "root/ok"),
        "{:?}",
        node_event.fields
    );

    let error_event = events
        .iter()
        .find(|event| message_of(event) == Some("node error"))
        .unwrap();
    assert_eq!(error_event.level, Level::ERROR);
    assert!(
        error_event
            .fields
            .iter()
            .any(|(name, value)| name == "error_message" && value.contains("boom")),
        "{:?}",
        error_event.fields
    );
}

#[test]
fn tracing_observer_emits_tick_finished_on_success() {
    let (subscriber, captured) = RecordingSubscriber::new();
    tracing::subscriber::with_default(subscriber, || {
        let mut tree = TreeBuilder::new()
            .with_observer(Box::new(TracingObserver::new()))
            .build(always_success().named("root"))
            .unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    });
    let events = captured.events.lock().unwrap();
    let finished = events
        .iter()
        .find(|event| message_of(event) == Some("tick finished"))
        .expect("tick finished event");
    assert_eq!(finished.level, Level::DEBUG);
    assert!(
        finished
            .fields
            .iter()
            .any(|(name, value)| name == "root_state" && value.contains("Success")),
        "{:?}",
        finished.fields
    );
}
