//! `NodeManifest`, `FromPortValues`, and `Factory::register_builtins` for the v1 core built-in nodes.

use std::collections::HashSet;
use std::sync::Arc;

use crate::api::{
    Error, Factory, FromPortValues, Node, NodeKind, NodeManifest, NodeManifestInfo, PortDirection,
    PortManifest, PortValueDef, RegistryError, configure_input, required_port_value,
    validate_ports,
};
use crate::builtin::{
    AlwaysFailure, AlwaysSuccess, Delay, Fallback, Finally, ForceFailure, ForceSuccess, IfThenElse,
    Inverter, KeepRunningUntilFailure, LoopBool, LoopDouble, LoopInt, LoopString, ManualSelector,
    Parallel, ParallelAll, ReactiveFallback, ReactiveSequence, Repeat, RetryUntilSuccessful,
    RunOnce, Sequence, SequenceWithMemory, SetBlackboard, SkipUnlessUpdated, Sleep, SubTree,
    Switch2, Switch3, Switch4, Switch5, Switch6, Timeout, TryCatch, UnsetBlackboard,
    WaitValueUpdate, WasEntryUpdated, WhileDoElse,
};

fn portless_from_ports<T>(_: &[PortValueDef]) -> Result<T, Error>
where
    T: NodeManifest + Default,
{
    Ok(T::default())
}

macro_rules! portless_node {
    ($ty:ty, $name:literal, $kind:expr, $desc:literal) => {
        impl NodeManifest for $ty {
            const MANIFEST: NodeManifestInfo =
                NodeManifestInfo::new($name, $kind, &[]).description($desc);
        }

        impl FromPortValues for $ty {
            fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
                validate_ports(Self::MANIFEST, ports)?;
                portless_from_ports(ports)
            }
        }
    };
}

portless_node!(
    Sequence,
    "Sequence",
    NodeKind::Control,
    "Executes children sequentially until one fails"
);
portless_node!(
    Fallback,
    "Fallback",
    NodeKind::Control,
    "Executes children sequentially until one succeeds"
);
portless_node!(
    ReactiveSequence,
    "ReactiveSequence",
    NodeKind::Control,
    "Reactive sequence: re-ticks earlier children on every tick"
);
portless_node!(
    ReactiveFallback,
    "ReactiveFallback",
    NodeKind::Control,
    "Reactive fallback: re-ticks earlier children on every tick"
);
portless_node!(
    IfThenElse,
    "IfThenElse",
    NodeKind::Control,
    "Executes then/else branch based on condition child"
);
portless_node!(
    WhileDoElse,
    "WhileDoElse",
    NodeKind::Control,
    "Re-evaluates condition each tick to select do/else branch"
);
portless_node!(
    Inverter,
    "Inverter",
    NodeKind::Decorator,
    "Inverts Success into Failure and vice versa"
);
portless_node!(
    ForceSuccess,
    "ForceSuccess",
    NodeKind::Decorator,
    "Maps any completed child result to Success"
);
portless_node!(
    ForceFailure,
    "ForceFailure",
    NodeKind::Decorator,
    "Maps any completed child result to Failure"
);
portless_node!(
    AlwaysSuccess,
    "AlwaysSuccess",
    NodeKind::Action,
    "Always returns Success"
);
portless_node!(
    AlwaysFailure,
    "AlwaysFailure",
    NodeKind::Action,
    "Always returns Failure"
);

impl NodeManifest for Parallel {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "Parallel",
        NodeKind::Control,
        &[
            PortManifest::convertible::<i32>("success_count", PortDirection::Input)
                .default_value("-1")
                .description("number of children that need to succeed to trigger a SUCCESS"),
            PortManifest::convertible::<i32>("failure_count", PortDirection::Input)
                .default_value("1")
                .description("number of children that need to fail to trigger a FAILURE"),
        ],
    )
    .description("Executes all children each tick until a threshold is reached");
}

impl FromPortValues for Parallel {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let mut node = Self::new(-1, 1);
        configure_input(
            &mut node.success_threshold,
            Self::MANIFEST,
            ports,
            "success_count",
        )?;
        configure_input(
            &mut node.failure_threshold,
            Self::MANIFEST,
            ports,
            "failure_count",
        )?;
        Ok(node)
    }
}

impl NodeManifest for Repeat {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "Repeat",
        NodeKind::Decorator,
        &[
            PortManifest::convertible::<i32>("num_cycles", PortDirection::Input).description(
                "Repeat a successful child up to N times. Use -1 to create an infinite loop.",
            ),
        ],
    )
    .description("Repeats the child until it succeeds N times");
}

impl FromPortValues for Repeat {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let mut node = Self::new(0);
        configure_input(&mut node.num_cycles, Self::MANIFEST, ports, "num_cycles")?;
        Ok(node)
    }
}

impl NodeManifest for RetryUntilSuccessful {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "RetryUntilSuccessful",
        NodeKind::Decorator,
        &[
            PortManifest::convertible::<i32>("num_attempts", PortDirection::Input).description(
                "Execute again a failing child up to N times. Use -1 to create an infinite loop.",
            ),
        ],
    )
    .description("Retries the child until it succeeds or attempts are exhausted");
}

impl FromPortValues for RetryUntilSuccessful {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let mut node = Self::new(0);
        configure_input(
            &mut node.max_attempts,
            Self::MANIFEST,
            ports,
            "num_attempts",
        )?;
        Ok(node)
    }
}

impl NodeManifest for SubTree {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "SubTree",
        NodeKind::Decorator,
        &[
            PortManifest::convertible::<String>("ID", PortDirection::Input)
                .description("ID of the subtree to execute"),
        ],
    )
    .description("Executes a named subtree boundary around its child");
}

impl FromPortValues for SubTree {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let id = required_port_value::<String>(Self::MANIFEST, ports, "ID")?;
        Ok(Self::new(id))
    }
}

impl NodeManifest for Sleep {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "Sleep",
        NodeKind::Action,
        &[
            PortManifest::convertible::<u64>("msec", PortDirection::Input)
                .description("Sleep duration in milliseconds"),
        ],
    )
    .description("Returns RUNNING until the given duration has elapsed");
}

impl FromPortValues for Sleep {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let mut node = Self::new(0);
        configure_input(&mut node.msec, Self::MANIFEST, ports, "msec")?;
        Ok(node)
    }
}

impl Factory {
    /// Registers all core built-in nodes (the v1 node set plus advanced nodes: Timeout/Delay/RunOnce/
    /// KeepRunningUntilFailure/TryCatch; duplicate names fail by default).
    pub fn register_builtins(&mut self) -> Result<(), RegistryError> {
        let before: HashSet<String> = self
            .registered_names()
            .into_iter()
            .map(str::to_string)
            .collect();
        self.register_builtins_inner()?;
        let registered: Vec<String> = self
            .registered_names()
            .into_iter()
            .map(str::to_string)
            .collect();
        for name in registered {
            if !before.contains(&name) {
                self.builtin_names.insert(name);
            }
        }
        Ok(())
    }

    fn register_builtins_inner(&mut self) -> Result<(), RegistryError> {
        self.register_ports::<Sequence>()?;
        self.register_ports::<Fallback>()?;
        // Upstream AsyncSequence/AsyncFallback: same as Sequence/Fallback, except that after a child completes synchronously,
        // if siblings remain, they return Running first to yield one tick.
        self.register_ports_builder(
            NodeManifestInfo {
                name: "AsyncSequence",
                ..Sequence::MANIFEST
            },
            |ports| {
                Ok(Box::new(Sequence::from_port_values(ports)?.with_async(true)) as Box<dyn Node>)
            },
        )?;
        self.register_ports_builder(
            NodeManifestInfo {
                name: "AsyncFallback",
                ..Fallback::MANIFEST
            },
            |ports| {
                Ok(Box::new(Fallback::from_port_values(ports)?.with_async(true)) as Box<dyn Node>)
            },
        )?;
        self.register_ports::<ReactiveSequence>()?;
        self.register_ports::<ReactiveFallback>()?;
        self.register_ports::<Parallel>()?;
        self.register_ports::<IfThenElse>()?;
        self.register_ports::<WhileDoElse>()?;
        self.register_ports::<Inverter>()?;
        self.register_ports::<ForceSuccess>()?;
        self.register_ports::<ForceFailure>()?;
        self.register_ports::<RetryUntilSuccessful>()?;
        // Legacy upstream typo alias for backward-compatible XML/config loading.
        self.register_ports_as::<RetryUntilSuccessful>("RetryUntilSuccesful")?;
        self.register_ports::<Repeat>()?;
        self.register_ports::<SubTree>()?;
        self.register_ports::<AlwaysSuccess>()?;
        self.register_ports::<AlwaysFailure>()?;
        self.register_ports::<Sleep>()?;
        self.register_ports::<Timeout>()?;
        self.register_ports::<Delay>()?;
        self.register_ports::<RunOnce>()?;
        self.register_ports::<KeepRunningUntilFailure>()?;
        self.register_ports::<TryCatch>()?;
        self.register_ports::<ParallelAll>()?;
        self.register_ports::<SequenceWithMemory>()?;
        // Upstream-compatible alias.
        self.register_ports_as::<SequenceWithMemory>("SequenceStar")?;
        self.register_ports::<ManualSelector>()?;
        macro_rules! register_switch {
            ($ty:ty) => {{
                let enum_table = Arc::clone(&self.enum_table);
                self.register_ports_builder(<$ty>::MANIFEST, move |ports| {
                    let mut node = <$ty>::from_port_values(ports)?;
                    let enums = enum_table
                        .read()
                        .unwrap_or_else(|err| err.into_inner())
                        .clone();
                    if let Some(enums) = enums {
                        node = node.with_enums(enums);
                    }
                    Ok(Box::new(node) as Box<dyn Node>)
                })?;
            }};
        }
        register_switch!(Switch2);
        register_switch!(Switch3);
        register_switch!(Switch4);
        register_switch!(Switch5);
        register_switch!(Switch6);
        self.register_ports::<SetBlackboard>()?;
        self.register_ports::<UnsetBlackboard>()?;
        self.register_ports::<WasEntryUpdated>()?;
        self.register_ports::<SkipUnlessUpdated>()?;
        self.register_ports::<WaitValueUpdate>()?;
        self.register_ports::<Finally>()?;
        self.register_ports::<LoopInt>()?;
        self.register_ports::<LoopBool>()?;
        self.register_ports::<LoopDouble>()?;
        self.register_ports::<LoopString>()?;
        Ok(())
    }
}

portless_node!(
    KeepRunningUntilFailure,
    "KeepRunningUntilFailure",
    NodeKind::Decorator,
    "Keeps ticking the child until it returns Failure"
);

impl NodeManifest for RunOnce {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "RunOnce",
        NodeKind::Decorator,
        &[PortManifest::convertible::<bool>("then_skip", PortDirection::Input)
            .default_value("true")
            .description(
                "If true, skip after the first execution, otherwise return the same status returned once by the child.",
            )],
    )
    .description("Executes the child only once");
}

impl FromPortValues for RunOnce {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let mut node = Self::new(true);
        configure_input(&mut node.then_skip, Self::MANIFEST, ports, "then_skip")?;
        Ok(node)
    }
}

impl NodeManifest for Timeout {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "Timeout",
        NodeKind::Decorator,
        &[
            PortManifest::convertible::<u64>("msec", PortDirection::Input).description(
                "After a certain amount of time, halt() the child if it is still running.",
            ),
        ],
    )
    .description("Halts the child and returns Failure after a timeout");
}

impl FromPortValues for Timeout {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let mut node = Self::new(0);
        configure_input(&mut node.msec, Self::MANIFEST, ports, "msec")?;
        Ok(node)
    }
}

impl NodeManifest for Delay {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "Delay",
        NodeKind::Decorator,
        &[
            PortManifest::convertible::<u64>("delay_msec", PortDirection::Input)
                .description("Tick the child after a few milliseconds"),
        ],
    )
    .description("Delays ticking the child for the given duration");
}

impl FromPortValues for Delay {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let mut node = Self::new(0);
        configure_input(&mut node.msec, Self::MANIFEST, ports, "delay_msec")?;
        Ok(node)
    }
}

impl NodeManifest for TryCatch {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "TryCatch",
        NodeKind::Control,
        &[
            PortManifest::convertible::<bool>("catch_on_halt", PortDirection::Input)
                .default_value("false")
                .description(
                    "If true, execute the catch child when the node is halted during the try-block",
                ),
        ],
    )
    .description("Runs children as a Sequence, invoking the last child as catch on failure");
}

impl FromPortValues for TryCatch {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let mut node = Self::new(false);
        configure_input(
            &mut node.catch_on_halt,
            Self::MANIFEST,
            ports,
            "catch_on_halt",
        )?;
        Ok(node)
    }
}

impl NodeManifest for ParallelAll {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "ParallelAll",
        NodeKind::Control,
        &[
            PortManifest::convertible::<i32>("max_failures", PortDirection::Input)
                .default_value("1")
                .description(
                    "If the number of children returning FAILURE exceeds this value, \
                     ParallelAll returns FAILURE",
                ),
        ],
    )
    .description("Executes all children and waits for them to complete");
}

impl FromPortValues for ParallelAll {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let mut node = Self::new(1);
        configure_input(
            &mut node.max_failures,
            Self::MANIFEST,
            ports,
            "max_failures",
        )?;
        Ok(node)
    }
}

portless_node!(
    SequenceWithMemory,
    "SequenceWithMemory",
    NodeKind::Control,
    "Executes children sequentially while remembering the last running child"
);

impl NodeManifest for ManualSelector {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "ManualSelector",
        NodeKind::Control,
        &[
            PortManifest::convertible::<bool>("repeat_last_selection", PortDirection::Input)
                .default_value("false")
                .description("If true, reuse the previous selection instead of reading selection again"),
            PortManifest::convertible::<String>("selection", PortDirection::Input)
                .required(false)
                .description(
                    "Child index or SUCCESS/FAILURE/RUNNING/SKIPPED; use {key} to read the blackboard",
                ),
        ],
    )
    .description("Selects a child to execute or returns a status directly");
}

impl FromPortValues for ManualSelector {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        Self::from_ports(ports, Self::MANIFEST)
    }
}

const fn optional_string_port(name: &'static str, description: &'static str) -> PortManifest {
    PortManifest::convertible::<String>(name, PortDirection::Input)
        .required(false)
        .description(description)
}

macro_rules! switch_manifest {
    ($ty:ident, [$($case_port:literal),+ $(,)?]) => {
        impl NodeManifest for $ty {
            const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
                stringify!($ty),
                NodeKind::Control,
                &[
                    optional_string_port(
                        "variable",
                        "Variable that will be compared to the case values",
                    ),
                    $(optional_string_port($case_port, "Value of the case")),+
                ],
            )
            .description("Executes the child matching the variable, or the last child as default");
        }

        impl FromPortValues for $ty {
            fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
                Self::from_ports(ports, Self::MANIFEST)
            }
        }
    };
}

switch_manifest!(Switch2, ["case_1", "case_2"]);
switch_manifest!(Switch3, ["case_1", "case_2", "case_3"]);
switch_manifest!(Switch4, ["case_1", "case_2", "case_3", "case_4"]);
switch_manifest!(Switch5, ["case_1", "case_2", "case_3", "case_4", "case_5"]);
switch_manifest!(
    Switch6,
    ["case_1", "case_2", "case_3", "case_4", "case_5", "case_6"]
);

impl NodeManifest for SetBlackboard {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "SetBlackboard",
        NodeKind::Action,
        &[
            PortManifest::convertible::<String>("value", PortDirection::Input)
                .description("Value to be written into the output_key; may be a {key} pointer"),
            PortManifest::convertible::<String>("output_key", PortDirection::InOut)
                .description("Name of the blackboard entry where the value should be written"),
        ],
    )
    .description("Writes a value (or copies another entry) into a blackboard entry");
}

impl FromPortValues for SetBlackboard {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        Self::from_ports(ports, Self::MANIFEST)
    }
}

impl NodeManifest for UnsetBlackboard {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "UnsetBlackboard",
        NodeKind::Action,
        &[
            PortManifest::convertible::<String>("key", PortDirection::Input)
                .description("Key of the entry to remove"),
        ],
    )
    .description("Removes a blackboard entry");
}

impl FromPortValues for UnsetBlackboard {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        Self::from_ports(ports, Self::MANIFEST)
    }
}

impl NodeManifest for WasEntryUpdated {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "WasEntryUpdated",
        NodeKind::Action,
        &[
            PortManifest::convertible::<String>("entry", PortDirection::Input)
                .description("Blackboard entry to check for updates"),
        ],
    )
    .description("Succeeds when the blackboard entry was updated since the last tick");
}

impl FromPortValues for WasEntryUpdated {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        Self::from_ports(ports, Self::MANIFEST)
    }
}

impl NodeManifest for SkipUnlessUpdated {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "SkipUnlessUpdated",
        NodeKind::Decorator,
        &[
            PortManifest::convertible::<String>("entry", PortDirection::Input)
                .description("Blackboard entry to check for updates"),
        ],
    )
    .description("Skips the child unless the blackboard entry was updated");
}

impl FromPortValues for SkipUnlessUpdated {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        Self::from_ports(ports, Self::MANIFEST)
    }
}

impl NodeManifest for WaitValueUpdate {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "WaitValueUpdate",
        NodeKind::Decorator,
        &[
            PortManifest::convertible::<String>("entry", PortDirection::Input)
                .description("Blackboard entry to check for updates"),
        ],
    )
    .description("Returns Running until the blackboard entry is updated, then ticks the child");
}

impl FromPortValues for WaitValueUpdate {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        Self::from_ports(ports, Self::MANIFEST)
    }
}

impl NodeManifest for Finally {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "Finally",
        NodeKind::Control,
        &[
            PortManifest::convertible::<u64>("halt_timeout_msec", PortDirection::Input)
                .default_value("0")
                .description(
                    "How long halt() keeps ticking cleanup before halting it unfinished (ms); 10 or less ticks cleanup once",
                ),
        ],
    )
    .description("Executes the first child and always runs the second child as cleanup");
}

impl FromPortValues for Finally {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let mut node = Self::new();
        configure_input(
            &mut node.halt_timeout_msec,
            Self::MANIFEST,
            ports,
            "halt_timeout_msec",
        )?;
        Ok(node)
    }
}

macro_rules! loop_manifest {
    ($ty:ident, $value_ty:ty, $desc:literal) => {
        impl NodeManifest for $ty {
            const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
                stringify!($ty),
                NodeKind::Decorator,
                &[
                    PortManifest::convertible::<String>("queue", PortDirection::InOut).description(
                        "Semicolon-separated items or a {blackboard_key} pointer to Vec<T>, \
                         SharedQueue<T>, or String",
                    ),
                    PortManifest::convertible::<String>("if_empty", PortDirection::Input)
                        .default_value("SUCCESS")
                        .description(
                            "Status returned when the queue is empty: SUCCESS, FAILURE or SKIPPED",
                        ),
                    PortManifest::convertible::<$value_ty>("value", PortDirection::Output)
                        .description("Current element of the queue"),
                ],
            )
            .description($desc);
        }

        impl FromPortValues for $ty {
            fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
                Self::from_ports(ports, Self::MANIFEST)
            }
        }
    };
}

loop_manifest!(
    LoopInt,
    i32,
    "Iterates over a queue of integers, ticking the child for each element"
);
loop_manifest!(
    LoopBool,
    bool,
    "Iterates over a queue of booleans, ticking the child for each element"
);
loop_manifest!(
    LoopDouble,
    f64,
    "Iterates over a queue of doubles, ticking the child for each element"
);
loop_manifest!(
    LoopString,
    String,
    "Iterates over a queue of strings, ticking the child for each element"
);
