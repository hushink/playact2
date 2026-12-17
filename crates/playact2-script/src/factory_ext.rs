//! `Factory` 扩展：批量注册脚本节点与配置带枚举表的条件编译器。

use std::sync::Arc;

use playact2::{
    Factory, FromPortValues, LoaderError, Node, NodeManifest, NodeManifestInfo, RegistryError,
};

use crate::{
    PreconditionNode, ScriptConditionCompiler, ScriptConditionCompilerWithEnums,
    ScriptConditionNode, ScriptEnums, ScriptFunctions, ScriptNode, TestNode,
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

    /// 同 [`ScriptFactoryExt::register_script_nodes`]，并可同时绑定共享自定义函数表。
    fn register_script_nodes_with_functions(
        &mut self,
        enums: Option<Arc<ScriptEnums>>,
        functions: Option<Arc<ScriptFunctions>>,
    ) -> Result<(), RegistryError>;

    /// 设置前后置条件脚本编译器；提供 `enums` 时使用带枚举表的编译器。
    fn set_script_condition_compiler(&mut self, enums: Option<Arc<ScriptEnums>>);

    /// 设置前后置条件脚本编译器，并可同时绑定共享自定义函数表
    /// （无枚举表但提供函数时使用空枚举表的 `ScriptConditionCompilerWithEnums`）。
    fn set_script_condition_compiler_with_functions(
        &mut self,
        enums: Option<Arc<ScriptEnums>>,
        functions: Option<Arc<ScriptFunctions>>,
    );

    /// 从 BT.CPP 兼容 JSON（`TestNodeConfigs` + `SubstitutionRules`）加载节点替换规则：
    /// 目标名在 `TestNodeConfigs` 中时替换为对应配置的 `TestNode`，否则替换为已注册节点类型。
    fn load_test_node_substitutions(&mut self, json: &str) -> Result<(), LoaderError>;

    /// 同 [`ScriptFactoryExt::load_test_node_substitutions`]，并让替换生成的 `TestNode` 共享枚举表。
    fn load_test_node_substitutions_with_enums(
        &mut self,
        json: &str,
        enums: Arc<ScriptEnums>,
    ) -> Result<(), LoaderError>;

    /// 同 [`ScriptFactoryExt::load_test_node_substitutions`]，并让替换生成的 `TestNode`
    /// 共享枚举表与/或自定义函数表。
    fn load_test_node_substitutions_with_functions(
        &mut self,
        json: &str,
        enums: Option<Arc<ScriptEnums>>,
        functions: Option<Arc<ScriptFunctions>>,
    ) -> Result<(), LoaderError>;
}

trait ScriptNodeOptions: Sized {
    fn with_script_enums_option(self, enums: Option<Arc<ScriptEnums>>) -> Self;
    fn with_script_functions_option(self, functions: Option<Arc<ScriptFunctions>>) -> Self;
}

macro_rules! impl_script_node_options {
    ($($ty:ty),* $(,)?) => {
        $(
            impl ScriptNodeOptions for $ty {
                fn with_script_enums_option(self, enums: Option<Arc<ScriptEnums>>) -> Self {
                    match enums {
                        Some(enums) => self.with_enums(enums),
                        None => self,
                    }
                }

                fn with_script_functions_option(
                    self,
                    functions: Option<Arc<ScriptFunctions>>,
                ) -> Self {
                    match functions {
                        Some(functions) => self.with_functions(functions),
                        None => self,
                    }
                }
            }
        )*
    };
}

impl_script_node_options!(ScriptNode, ScriptConditionNode, PreconditionNode, TestNode);

fn register_script_node<N>(
    factory: &mut Factory,
    manifest: NodeManifestInfo,
    enums: Option<Arc<ScriptEnums>>,
    functions: Option<Arc<ScriptFunctions>>,
) -> Result<(), RegistryError>
where
    N: Node + FromPortValues + ScriptNodeOptions + 'static,
{
    factory.register_ports_builder(manifest, move |ports| {
        let node = N::from_port_values(ports)?;
        let node = node
            .with_script_enums_option(enums.clone())
            .with_script_functions_option(functions.clone());
        Ok(Box::new(node) as Box<dyn Node>)
    })
}

impl ScriptFactoryExt for Factory {
    fn register_script_nodes(
        &mut self,
        enums: Option<Arc<ScriptEnums>>,
    ) -> Result<(), RegistryError> {
        self.register_script_nodes_with_functions(enums, None)
    }

    fn register_script_nodes_with_functions(
        &mut self,
        enums: Option<Arc<ScriptEnums>>,
        functions: Option<Arc<ScriptFunctions>>,
    ) -> Result<(), RegistryError> {
        register_script_node::<ScriptNode>(
            self,
            ScriptNode::MANIFEST,
            enums.clone(),
            functions.clone(),
        )?;
        register_script_node::<ScriptConditionNode>(
            self,
            ScriptConditionNode::MANIFEST,
            enums.clone(),
            functions.clone(),
        )?;
        register_script_node::<PreconditionNode>(
            self,
            PreconditionNode::MANIFEST,
            enums.clone(),
            functions.clone(),
        )?;
        register_script_node::<TestNode>(self, TestNode::MANIFEST, enums, functions)
    }

    fn set_script_condition_compiler(&mut self, enums: Option<Arc<ScriptEnums>>) {
        self.set_script_condition_compiler_with_functions(enums, None);
    }

    fn set_script_condition_compiler_with_functions(
        &mut self,
        enums: Option<Arc<ScriptEnums>>,
        functions: Option<Arc<ScriptFunctions>>,
    ) {
        if enums.is_none() && functions.is_none() {
            self.set_condition_compiler(Arc::new(ScriptConditionCompiler));
            return;
        }
        let enums = enums.unwrap_or_else(|| Arc::new(ScriptEnums::new()));
        let mut compiler = ScriptConditionCompilerWithEnums::new(enums);
        if let Some(functions) = functions {
            compiler = compiler.with_functions(functions);
        }
        self.set_condition_compiler(Arc::new(compiler));
    }

    fn load_test_node_substitutions(&mut self, json: &str) -> Result<(), LoaderError> {
        crate::substitution::install_test_node_substitutions(self, json, None, None)
    }

    fn load_test_node_substitutions_with_enums(
        &mut self,
        json: &str,
        enums: Arc<ScriptEnums>,
    ) -> Result<(), LoaderError> {
        crate::substitution::install_test_node_substitutions(self, json, Some(enums), None)
    }

    fn load_test_node_substitutions_with_functions(
        &mut self,
        json: &str,
        enums: Option<Arc<ScriptEnums>>,
        functions: Option<Arc<ScriptFunctions>>,
    ) -> Result<(), LoaderError> {
        crate::substitution::install_test_node_substitutions(self, json, enums, functions)
    }
}
