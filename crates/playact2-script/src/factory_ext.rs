//! `Factory` extensions: batch registration of script nodes and configuration of enum-aware condition compilers.

use std::sync::Arc;

use playact2::{
    Factory, FromPortValues, LoaderError, Node, NodeManifest, NodeManifestInfo, RegistryError,
};

use crate::{
    PreconditionNode, ScriptConditionCompiler, ScriptConditionCompilerWithEnums,
    ScriptConditionNode, ScriptEnums, ScriptFunctions, ScriptNode, TestNode,
};

/// Convenient registration extensions for script nodes and condition compilation.
pub trait ScriptFactoryExt {
    /// Registers `Script`, `ScriptCondition`, `Precondition`, and `TestNode` nodes;
    /// if `enums` is provided, all nodes share the same enum table via `.with_enums`.
    ///
    /// Uses the default `Factory::register_ports_builder` options (duplicate names error).
    fn register_script_nodes(
        &mut self,
        enums: Option<Arc<ScriptEnums>>,
    ) -> Result<(), RegistryError>;

    /// Same as [`ScriptFactoryExt::register_script_nodes`], and can also bind a shared custom function table.
    fn register_script_nodes_with_functions(
        &mut self,
        enums: Option<Arc<ScriptEnums>>,
        functions: Option<Arc<ScriptFunctions>>,
    ) -> Result<(), RegistryError>;

    /// Sets the pre/post-condition script compiler; when `enums` is provided, uses the enum-aware compiler.
    fn set_script_condition_compiler(&mut self, enums: Option<Arc<ScriptEnums>>);

    /// Sets the pre/post-condition script compiler, and can also bind a shared custom function table
    /// (when there is no enum table but functions are provided, uses `ScriptConditionCompilerWithEnums` with an empty enum table).
    fn set_script_condition_compiler_with_functions(
        &mut self,
        enums: Option<Arc<ScriptEnums>>,
        functions: Option<Arc<ScriptFunctions>>,
    );

    /// Loads node substitution rules from BT.CPP-compatible JSON (`TestNodeConfigs` + `SubstitutionRules`):
    /// when a target name is in `TestNodeConfigs`, replaces it with a correspondingly configured `TestNode`; otherwise replaces it with the registered node type.
    fn load_test_node_substitutions(&mut self, json: &str) -> Result<(), LoaderError>;

    /// Same as [`ScriptFactoryExt::load_test_node_substitutions`], and lets `TestNode` nodes created by substitution share the enum table.
    fn load_test_node_substitutions_with_enums(
        &mut self,
        json: &str,
        enums: Arc<ScriptEnums>,
    ) -> Result<(), LoaderError>;

    /// Same as [`ScriptFactoryExt::load_test_node_substitutions`], and lets `TestNode` nodes created by substitution
    /// share the enum table and/or custom function table.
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
        if let Some(enums) = &enums {
            self.set_enum_table(Arc::clone(enums));
        }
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
        self.set_enum_table(Arc::clone(&enums));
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
        self.set_enum_table(Arc::clone(&enums));
        crate::substitution::install_test_node_substitutions(self, json, Some(enums), None)
    }

    fn load_test_node_substitutions_with_functions(
        &mut self,
        json: &str,
        enums: Option<Arc<ScriptEnums>>,
        functions: Option<Arc<ScriptFunctions>>,
    ) -> Result<(), LoaderError> {
        if let Some(enums) = &enums {
            self.set_enum_table(Arc::clone(enums));
        }
        crate::substitution::install_test_node_substitutions(self, json, enums, functions)
    }
}
