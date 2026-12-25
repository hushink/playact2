//! Deterministic test harness and scripted nodes for `playact2` trees.
//!
//! [`TestTree`] injects a [`ManualClock`] and [`ManualExecutor`], records observer events,
//! and provides tick/wait/assertion helpers. Scripted node builders such as
//! [`running_then`], [`succeed_after`], [`fail_after`], and [`status_sequence`] make tree
//! behavior tests compact and deterministic without timers or background threads.

use std::fmt::Debug;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use playact2::{
    Error, Key, ManualClock, ManualExecutor, NodeBuilder, NodeContext, NodeError, NodeState,
    NodeStateChange, Observer, ObserverEvent, ObserverFn, Status, Tree, TreeBuilder, action_fn,
};

/// Error produced by testkit helper assertions and wait loops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestKitError {
    /// A `tick_until` loop ran out of ticks before its predicate became true.
    TickLimitExceeded { max_ticks: usize },
    /// A node lookup by full path did not find a node.
    NodeNotFound { path: String },
    /// `tick_until_state` did not observe the expected state within `max_ticks`.
    StateNotReached {
        path: String,
        expected: NodeState,
        last_state: Option<NodeState>,
        max_ticks: usize,
    },
    /// `assert_state` found a different node state.
    StateMismatch {
        path: String,
        expected: NodeState,
        actual: Option<NodeState>,
    },
    /// `assert_blackboard` found a different or missing value.
    BlackboardMismatch {
        key: String,
        expected: String,
        actual: String,
    },
    /// Reading the blackboard failed (for example due to a type mismatch).
    Blackboard(String),
    /// A tree tick returned an error.
    Tick(String),
}

impl std::fmt::Display for TestKitError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TickLimitExceeded { max_ticks } => {
                write!(formatter, "condition not met within {max_ticks} ticks")
            }
            Self::NodeNotFound { path } => write!(formatter, "node '{path}' not found"),
            Self::StateNotReached {
                path,
                expected,
                last_state,
                max_ticks,
            } => write!(
                formatter,
                "node '{path}' did not reach {expected:?} within {max_ticks} ticks (last state: {last_state:?})"
            ),
            Self::StateMismatch {
                path,
                expected,
                actual,
            } => write!(
                formatter,
                "node '{path}' is in state {actual:?}, expected {expected:?}"
            ),
            Self::BlackboardMismatch {
                key,
                expected,
                actual,
            } => write!(
                formatter,
                "blackboard key '{key}' is {actual}, expected {expected}"
            ),
            Self::Blackboard(message) => write!(formatter, "blackboard read failed: {message}"),
            Self::Tick(message) => write!(formatter, "tree tick failed: {message}"),
        }
    }
}

impl std::error::Error for TestKitError {}

impl From<Error> for TestKitError {
    fn from(error: Error) -> Self {
        Self::Tick(error.to_string())
    }
}

/// Builder for [`TestTree`]; injects the manual clock/executor and event recorder.
pub struct TestTreeBuilder {
    id: Option<String>,
    clock: ManualClock,
    executor: ManualExecutor,
    observers: Vec<Box<dyn Observer>>,
    events: Arc<Mutex<Vec<ObserverEvent>>>,
}

impl Default for TestTreeBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl TestTreeBuilder {
    pub fn new() -> Self {
        Self {
            id: None,
            clock: ManualClock::new(),
            executor: ManualExecutor::new(),
            observers: Vec::new(),
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Sets the tree ID via [`TreeBuilder::named`].
    pub fn named(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Forwards an additional observer to the built tree.
    pub fn with_observer(mut self, observer: Box<dyn Observer>) -> Self {
        self.observers.push(observer);
        self
    }

    /// Handle to the manual clock used by the built tree.
    pub fn clock(&self) -> ManualClock {
        self.clock.clone()
    }

    /// Handle to the manual executor used by the built tree.
    pub fn executor(&self) -> ManualExecutor {
        self.executor.clone()
    }

    /// Builds the tree with the manual clock/executor and event recorder attached.
    pub fn build(self, root: NodeBuilder) -> Result<TestTree, Error> {
        let events = Arc::clone(&self.events);
        let recorder = ObserverFn::new().on_event(move |event| {
            events
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .push(event.clone());
        });

        let mut builder = TreeBuilder::new()
            .with_clock(Box::new(self.clock.clone()))
            .with_executor(Box::new(self.executor.clone()))
            .with_observer(Box::new(recorder));
        if let Some(id) = self.id {
            builder = builder.named(id);
        }
        for observer in self.observers {
            builder = builder.with_observer(observer);
        }
        let tree = builder.build(root)?;
        Ok(TestTree {
            tree,
            clock: self.clock,
            executor: self.executor,
            events: self.events,
        })
    }
}

/// Deterministic test wrapper around a [`Tree`].
///
/// Dereferences to [`Tree`], so all tree inspection and blackboard APIs remain available.
pub struct TestTree {
    tree: Tree,
    clock: ManualClock,
    executor: ManualExecutor,
    events: Arc<Mutex<Vec<ObserverEvent>>>,
}

impl TestTree {
    /// Builds a tree with a manual clock, manual executor, and event recorder.
    pub fn new(root: NodeBuilder) -> Result<Self, Error> {
        Self::builder().build(root)
    }

    /// Builds a named tree with a manual clock, manual executor, and event recorder.
    pub fn named(id: impl Into<String>, root: NodeBuilder) -> Result<Self, Error> {
        Self::builder().named(id).build(root)
    }

    /// Returns a builder for customizing tree ID and observers before building.
    pub fn builder() -> TestTreeBuilder {
        TestTreeBuilder::new()
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    pub fn tree_mut(&mut self) -> &mut Tree {
        &mut self.tree
    }

    pub fn clock(&self) -> &ManualClock {
        &self.clock
    }

    pub fn executor(&self) -> &ManualExecutor {
        &self.executor
    }

    /// Advances the manual clock.
    pub fn advance_clock(&self, duration: Duration) {
        self.clock.advance(duration);
    }

    /// Runs all queued manual executor tasks and returns how many ran.
    pub fn run_executor(&self) -> usize {
        self.executor.run_all()
    }

    /// Ticks the tree once.
    pub fn tick(&mut self) -> Result<NodeState, Error> {
        self.tree.tick_once()
    }

    /// Ticks the tree `ticks` times and returns the root state after each tick.
    pub fn tick_n(&mut self, ticks: usize) -> Result<Vec<NodeState>, Error> {
        let mut states = Vec::with_capacity(ticks);
        for _ in 0..ticks {
            states.push(self.tree.tick_once()?);
        }
        Ok(states)
    }

    /// Ticks until `predicate` is true, checking the current tree before the first tick too.
    pub fn tick_until<P>(
        &mut self,
        max_ticks: usize,
        mut predicate: P,
    ) -> Result<usize, TestKitError>
    where
        P: FnMut(&Tree) -> bool,
    {
        if predicate(&self.tree) {
            return Ok(0);
        }
        for tick in 1..=max_ticks {
            self.tree.tick_once()?;
            if predicate(&self.tree) {
                return Ok(tick);
            }
        }
        Err(TestKitError::TickLimitExceeded { max_ticks })
    }

    /// Ticks until the node at `path` (full path) reaches `expected`.
    pub fn tick_until_state(
        &mut self,
        path: &str,
        expected: NodeState,
        max_ticks: usize,
    ) -> Result<usize, TestKitError> {
        let Some(node) = self.tree.node_id(path) else {
            return Err(TestKitError::NodeNotFound {
                path: path.to_string(),
            });
        };
        if self.tree.state(node) == expected {
            return Ok(0);
        }
        for tick in 1..=max_ticks {
            self.tree.tick_once()?;
            if self.tree.state(node) == expected {
                return Ok(tick);
            }
        }
        Err(TestKitError::StateNotReached {
            path: path.to_string(),
            expected,
            last_state: Some(self.tree.state(node)),
            max_ticks,
        })
    }

    /// Current state of a node by full path.
    pub fn state_at(&self, path: &str) -> Option<NodeState> {
        self.tree.node_id(path).map(|node| self.tree.state(node))
    }

    /// Asserts that the node at `path` is in `expected`.
    pub fn assert_state(&self, path: &str, expected: NodeState) -> Result<(), TestKitError> {
        let Some(node) = self.tree.node_id(path) else {
            return Err(TestKitError::NodeNotFound {
                path: path.to_string(),
            });
        };
        let actual = self.tree.state(node);
        if actual == expected {
            Ok(())
        } else {
            Err(TestKitError::StateMismatch {
                path: path.to_string(),
                expected,
                actual: Some(actual),
            })
        }
    }

    /// Asserts that blackboard key `key` exists and equals `expected`.
    pub fn assert_blackboard<T>(&self, key: &str, expected: T) -> Result<(), TestKitError>
    where
        T: Clone + Send + Sync + PartialEq + Debug + 'static,
    {
        let actual = self
            .tree
            .blackboard()
            .get(&Key::<T>::new(key.to_string()))
            .map_err(|err| TestKitError::Blackboard(err.to_string()))?;
        match actual {
            Some(actual) if actual == expected => Ok(()),
            Some(actual) => Err(TestKitError::BlackboardMismatch {
                key: key.to_string(),
                expected: format!("{expected:?}"),
                actual: format!("{actual:?}"),
            }),
            None => Err(TestKitError::BlackboardMismatch {
                key: key.to_string(),
                expected: format!("{expected:?}"),
                actual: "<missing>".to_string(),
            }),
        }
    }

    /// All observer events recorded so far.
    pub fn events(&self) -> Vec<ObserverEvent> {
        self.events
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }

    /// All `NodeStateChanged` events recorded so far.
    pub fn state_changes(&self) -> Vec<NodeStateChange> {
        self.events
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .iter()
            .filter_map(|event| match event {
                ObserverEvent::NodeStateChanged(change) => Some(change.clone()),
                _ => None,
            })
            .collect()
    }

    /// Clears recorded observer events.
    pub fn clear_events(&self) {
        self.events
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clear();
    }
}

impl Deref for TestTree {
    type Target = Tree;

    fn deref(&self) -> &Self::Target {
        &self.tree
    }
}

impl DerefMut for TestTree {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.tree
    }
}

/// Scripted action returning `Running` for `ticks` calls, then `final_status`; the pattern repeats.
pub fn running_then(ticks: u64, final_status: Status) -> NodeBuilder {
    let mut elapsed = 0u64;
    action_fn(
        "running_then".to_string(),
        move |_ctx: &mut dyn NodeContext| -> Result<Status, NodeError> {
            if elapsed < ticks {
                elapsed += 1;
                Ok(Status::Running)
            } else {
                elapsed = 0;
                Ok(final_status)
            }
        },
    )
}

/// Convenience wrapper for [`running_then`] with `Status::Success`.
pub fn succeed_after(ticks: u64) -> NodeBuilder {
    running_then(ticks, Status::Success)
}

/// Convenience wrapper for [`running_then`] with `Status::Failure`.
pub fn fail_after(ticks: u64) -> NodeBuilder {
    running_then(ticks, Status::Failure)
}

/// Scripted action that returns each status in order, repeating the last status once exhausted.
pub fn status_sequence(statuses: impl IntoIterator<Item = Status>) -> NodeBuilder {
    let statuses: Vec<Status> = statuses.into_iter().collect();
    let mut index = 0usize;
    action_fn(
        "status_sequence".to_string(),
        move |_ctx: &mut dyn NodeContext| -> Result<Status, NodeError> {
            let Some(status) = statuses.get(index).copied() else {
                return Err(NodeError::new(
                    "status_sequence requires at least one status",
                ));
            };
            if index + 1 < statuses.len() {
                index += 1;
            }
            Ok(status)
        },
    )
}
