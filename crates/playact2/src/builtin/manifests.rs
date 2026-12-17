//! v1 核心内置节点的 `NodeManifest`、`FromPortValues` 与 `Factory::register_builtins`。

use crate::api::{
    Error, Factory, FromPortValues, NodeKind, NodeManifest, NodeManifestInfo, PortDirection,
    PortManifest, PortValueDef, RegistryError, optional_port_value, required_port_value,
    validate_ports,
};
use crate::builtin::{
    AlwaysFailure, AlwaysSuccess, Fallback, ForceFailure, ForceSuccess, IfThenElse, Inverter,
    Parallel, ReactiveFallback, ReactiveSequence, Repeat, RetryUntilSuccessful, Sequence, Sleep,
    SubTree, WhileDoElse,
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
        let success =
            optional_port_value::<i32>(Self::MANIFEST, ports, "success_count")?.unwrap_or(-1);
        let failure =
            optional_port_value::<i32>(Self::MANIFEST, ports, "failure_count")?.unwrap_or(1);
        Ok(Self::new(success, failure))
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
        let num_cycles = required_port_value::<i32>(Self::MANIFEST, ports, "num_cycles")?;
        Ok(Self::new(num_cycles))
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
        let num_attempts = required_port_value::<i32>(Self::MANIFEST, ports, "num_attempts")?;
        Ok(Self::new(num_attempts))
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
        let msec = required_port_value::<u64>(Self::MANIFEST, ports, "msec")?;
        Ok(Self::new(msec))
    }
}

impl Factory {
    /// 注册全部 v1 核心内置节点（重名默认报错，符合注册表契约）。
    pub fn register_builtins(&mut self) -> Result<(), RegistryError> {
        self.register_ports::<Sequence>()?;
        self.register_ports::<Fallback>()?;
        self.register_ports::<ReactiveSequence>()?;
        self.register_ports::<ReactiveFallback>()?;
        self.register_ports::<Parallel>()?;
        self.register_ports::<IfThenElse>()?;
        self.register_ports::<WhileDoElse>()?;
        self.register_ports::<Inverter>()?;
        self.register_ports::<ForceSuccess>()?;
        self.register_ports::<ForceFailure>()?;
        self.register_ports::<RetryUntilSuccessful>()?;
        self.register_ports::<Repeat>()?;
        self.register_ports::<SubTree>()?;
        self.register_ports::<AlwaysSuccess>()?;
        self.register_ports::<AlwaysFailure>()?;
        self.register_ports::<Sleep>()?;
        Ok(())
    }
}
