//! `Factory` 扩展：批量注册脚本节点与配置带枚举表的条件编译器。

use std::sync::Arc;

use playact2::{
    Factory, FromPortValues, LoaderError, Node, NodeManifest, NodeManifestInfo, RegistryError,
};

use crate::{
    PreconditionNode, ScriptConditionCompiler, ScriptConditionCompilerWithEnums,
    ScriptConditionNode, ScriptEnums, ScriptNode, TestNode,
};

/// 便捷的脚本节点/条件编译注册扩展。
pub trait ScriptFactoryExt {
    /// 注册 `Script`、`ScriptCondition`、`Precondition` 与 `TestNode` 节点；
    /// 若提供 `enums`，所有节点通过 `.with_enums` 共享同一枚举表。
    ///
    /// 使用 `Factory::register_ports_builder` 默认选项（重名报错）。
    fn register_script_nodes(
        &mut self,
        enums: Option<Arc<ScriptEnums>>,
    ) -> Result<(), RegistryError>;

    /// 设置前后置条件脚本编译器；提供 `enums` 时使用带枚举表的编译器。
    fn set_script_condition_compiler(&mut self, enums: Option<Arc<ScriptEnums>>);

    /// 从 BT.CPP 兼容 JSON（`TestNodeConfigs` + `SubstitutionRules`）加载节点替换规则：
    /// 目标名在 `TestNodeConfigs` 中时替换为对应配置的 `TestNode`，否则替换为已注册节点类型。
    fn load_test_node_substitutions(&mut self, json: &str) -> Result<(), LoaderError>;

    /// 同 [`ScriptFactoryExt::load_test_node_substitutions`]，并让替换生成的 `TestNode` 共享枚举表。
    fn load_test_node_substitutions_with_enums(
        &mut self,
        json: &str,
        enums: Arc<ScriptEnums>,
    ) -> Result<(), LoaderError>;
}

fn register_with_enums<N, F>(
    factory: &mut Factory,
    manifest: NodeManifestInfo,
    enums: Option<Arc<ScriptEnums>>,
    bind: F,
) -> Result<(), RegistryError>
where
    N: Node + FromPortValues + 'static,
    F: Fn(N, Arc<ScriptEnums>) -> N + Send + Sync + 'static,
{
    factory.register_ports_builder(manifest, move |ports| {
        let node = N::from_port_values(ports)?;
        let node = match &enums {
            Some(enums) => bind(node, Arc::clone(enums)),
            None => node,
        };
        Ok(Box::new(node) as Box<dyn Node>)
    })
}

impl ScriptFactoryExt for Factory {
    fn register_script_nodes(
        &mut self,
        enums: Option<Arc<ScriptEnums>>,
    ) -> Result<(), RegistryError> {
        register_with_enums::<ScriptNode, _>(
            self,
            ScriptNode::MANIFEST,
            enums.clone(),
            |node, enums| node.with_enums(enums),
        )?;
        register_with_enums::<ScriptConditionNode, _>(
            self,
            ScriptConditionNode::MANIFEST,
            enums.clone(),
            |node, enums| node.with_enums(enums),
        )?;
        register_with_enums::<PreconditionNode, _>(
            self,
            PreconditionNode::MANIFEST,
            enums.clone(),
            |node, enums| node.with_enums(enums),
        )?;
        register_with_enums::<TestNode, _>(self, TestNode::MANIFEST, enums, |node, enums| {
            node.with_enums(enums)
        })
    }

    fn set_script_condition_compiler(&mut self, enums: Option<Arc<ScriptEnums>>) {
        match enums {
            Some(enums) => {
                self.set_condition_compiler(Arc::new(ScriptConditionCompilerWithEnums::new(enums)));
            }
            None => self.set_condition_compiler(Arc::new(ScriptConditionCompiler)),
        }
    }

    fn load_test_node_substitutions(&mut self, json: &str) -> Result<(), LoaderError> {
        crate::substitution::install_test_node_substitutions(self, json, None)
    }

    fn load_test_node_substitutions_with_enums(
        &mut self,
        json: &str,
        enums: Arc<ScriptEnums>,
    ) -> Result<(), LoaderError> {
        crate::substitution::install_test_node_substitutions(self, json, Some(enums))
    }
}
